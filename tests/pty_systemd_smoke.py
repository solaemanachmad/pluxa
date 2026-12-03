"""Run on a disposable Linux host with a delegated, running systemd user manager."""
import base64
import json
import os
import re
import shlex
import subprocess
import tempfile
import time
import urllib.error
import urllib.request
from pathlib import Path

PORT = 18441
BASE = f"http://127.0.0.1:{PORT}"
device = "qa-supervised-pty"
env = dict(os.environ, PLUXA_BIND=f"127.0.0.1:{PORT}", PLUXA_PUBLIC_URL=BASE,
           PLUXA_TOKEN="isolated-pty-test-hub", PLUXA_SIGNUP="true", RESEND_API_KEY="")


def request(path, data=None, token=None, expected=200):
    headers = {}
    if token:
        headers["Authorization"] = f"Bearer {token}"
    if data is not None:
        headers["Content-Type"] = "application/json"
        data = json.dumps(data).encode()
    try:
        response = urllib.request.urlopen(urllib.request.Request(BASE + path, data, headers), timeout=15)
    except urllib.error.HTTPError as error:
        response = error
    with response:
        assert response.status == expected, (path, response.status, response.read().decode())
        return json.load(response)


def wait(predicate, seconds=20):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        try:
            result = predicate()
            if result:
                return result
        except urllib.error.URLError:
            pass
        time.sleep(0.25)
    raise RuntimeError("Supervised terminal test timed out")


def manager(*args):
    return subprocess.run(["systemctl", "--user", *args], capture_output=True, text=True,
                          timeout=8, check=True).stdout.strip()


assert manager("is-system-running") == "running"
hub_cmd = shlex.split(os.environ.get("PLUXA_QA_HUB", "target/debug/hub"))
agent_cmd = shlex.split(os.environ.get("PLUXA_QA_AGENT", "target/debug/agent"))
hub = subprocess.Popen(hub_cmd, env=env)
agent = None
unit = None
try:
    wait(lambda: request("/api/status")["ok"])
    token = request("/api/auth/register", {"email":"pty-owner@example.test",
                    "password":"pty-development-owner-only"}, expected=201)["token"]
    outsider = request("/api/auth/register", {"email":"pty-outsider@example.test",
                       "password":"pty-development-outsider-only"}, expected=201)["token"]

    with tempfile.TemporaryDirectory() as tmp:
        log = Path(tmp) / "agent.log"
        with log.open("w") as stream:
            agent = subprocess.Popen(agent_cmd + ["--ephemeral", "--hub",
                f"ws://127.0.0.1:{PORT}/ws/agent", "--name", device, "--mode", "full",
                "--workspace", tmp], env=dict(os.environ, PLUXA_ENABLE_PTY="1"),
                stdout=stream, stderr=stream)
        pair = wait(lambda: re.search(r"PLX-[A-F0-9]{12}", log.read_text())).group()
        request("/api/pair/approve", {"code":pair}, token)
        wait(lambda: any("pty-systemd-v1" in item["modules"]
                         for item in request("/api/status", token=token)["online_devices"]))

        sessions = f"/api/pty/{device}/sessions"
        args = {"rows":24,"cols":80}
        request(sessions, args, outsider, expected=404)
        session = request(sessions, args, token, expected=201)["id"]
        unit = f"pluxa-pty-{session.replace('-', '')}.service"
        path = f"{sessions}/{session}"
        request(path, {"action":"read","cursor":0}, outsider, expected=404)
        request(path, {"action":"resize","rows":31,"cols":97}, token)
        result = request(path, {"action":"write","text":"stty size; sleep 120 & printf 'PLUXA_BG=%s\\n' \"$!\"\n"}, token)
        assert result["accepted"] > 0

        cursor = 0
        output = b""
        def read_marker():
            global cursor, output
            frame = request(path, {"action":"read","cursor":cursor}, token)
            cursor = frame["next"]
            output += base64.b64decode(frame["data_base64"])
            return re.search(rb"PLUXA_BG=(\d+)", output)
        child = wait(read_marker)[1].decode()
        assert b"31 97" in output, output
        group = manager("show", "--property=ControlGroup", "--value", unit)
        assert child in Path("/sys/fs/cgroup" + group + "/cgroup.procs").read_text().splitlines()

        hub.terminate()
        hub.wait(timeout=10)
        hub = subprocess.Popen(hub_cmd, env=env)
        wait(lambda: request("/api/status")["ok"])
        assert session in request(sessions, token=token)["sessions"]
        wait(lambda: any(item["device_id"] == device for item in request("/api/status", token=token)["online_devices"]))
        reattached = request(path, {"action":"read","cursor":0}, token)
        assert b"PLUXA_BG=" + child.encode() in base64.b64decode(reattached["data_base64"])

        assert request(path, {"action":"close"}, token)["state"] == "closed"
        assert session not in request(sessions, token=token)["sessions"]
        group_procs = Path("/sys/fs/cgroup" + group + "/cgroup.procs")
        wait(lambda: not group_procs.exists() or not group_procs.read_text().strip())
        crash = request(sessions, args, token, expected=201)["id"]
        unit = f"pluxa-pty-{crash.replace('-', '')}.service"
        crash_path = f"{sessions}/{crash}"
        wait(lambda: manager("show", "--property=ActiveState", "--value", unit) == "active")
        command = 'sleep 120 & printf ' + chr(39) + 'CRASH_BG=%s' + chr(92) + 'n' + chr(39) + ' "$!"' + chr(10)
        request(crash_path, {"action":"write","text":command}, token)
        crash_output = b""
        def crash_child():
            global crash_output
            frame = request(crash_path, {"action":"read","cursor":len(crash_output)}, token)
            crash_output += base64.b64decode(frame["data_base64"])
            return re.search(rb"CRASH_BG=(\d+)", crash_output)
        descendant = wait(crash_child)[1].decode()
        crash_group = manager("show", "--property=ControlGroup", "--value", unit)
        crash_procs = Path("/sys/fs/cgroup" + crash_group + "/cgroup.procs")
        assert descendant in crash_procs.read_text().splitlines()
        agent.kill()
        agent.wait(timeout=10)
        wait(lambda: not crash_procs.exists() or not crash_procs.read_text().strip())

        renewed_log = Path(tmp) / "agent2.log"
        with renewed_log.open("w") as stream:
            agent = subprocess.Popen(agent_cmd + ["--ephemeral", "--hub",
                f"ws://127.0.0.1:{PORT}/ws/agent", "--name", device, "--mode", "full",
                "--workspace", tmp], env=dict(os.environ, PLUXA_ENABLE_PTY="1"),
                stdout=stream, stderr=stream)
        code = wait(lambda: re.search(r"PLX-[A-F0-9]{12}", renewed_log.read_text())).group()
        request("/api/pair/approve", {"code":code}, token)
        wait(lambda: any(item["device_id"] == device for item in request("/api/status", token=token)["online_devices"]))
        assert crash not in request(sessions, token=token)["sessions"]
        request(crash_path, {"action":"read","cursor":0}, token, expected=404)
        print("Supervised PTY input, output, resize, ownership, reattach after hub restart, agent crash cleanup, and stale-session reconciliation passed.")
finally:
    if unit:
        subprocess.run(["systemctl", "--user", "--no-block", "stop", unit],
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=5)
    for process in (agent, hub):
        if process is not None and process.poll() is None:
            process.terminate()
            process.wait(timeout=10)
