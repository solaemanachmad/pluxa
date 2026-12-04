"""Disposable loopback relay for the real Windows agent, Win32 window and ConPTY."""
import asyncio
import base64
import ctypes
import ctypes.wintypes as win
import json
import os
from pathlib import Path
import re
import secrets
import subprocess
import sys
import tempfile
import tkinter as tk
import uuid

from websockets.asyncio.server import serve


def window_fixture(title):
    root = tk.Tk()
    root.title(title)
    root.geometry("340x130+50+50")
    tk.Label(root, text="Pluxa Windows test fixture").pack(pady=30)
    root.focus_force()
    root.mainloop()


kernel = ctypes.WinDLL("kernel32", use_last_error=True)
kernel.OpenProcess.argtypes = [win.DWORD, win.BOOL, win.DWORD]
kernel.OpenProcess.restype = win.HANDLE
kernel.WaitForSingleObject.argtypes = [win.HANDLE, win.DWORD]
kernel.WaitForSingleObject.restype = win.DWORD
kernel.CloseHandle.argtypes = [win.HANDLE]


async def smoke(agent_exe, revoked=False):
    title = "PluxaWindowsFixture-" + secrets.token_hex(6)
    fixture = subprocess.Popen([sys.executable, __file__, "--fixture", title],
                               creationflags=subprocess.CREATE_NO_WINDOW)
    agent = None
    done = asyncio.get_running_loop().create_future()
    token = "disposable-windows-fixture-token"
    with tempfile.TemporaryDirectory() as tmp:

        async def relay(socket):
            try:
                request = json.loads(await asyncio.wait_for(socket.recv(), 5))
                assert request["type"] == "register" and request["token"] == token
                assert "pty-conpty-v1" in request["info"]["modules"]
                await socket.send(json.dumps({"type":"registered","ok":True,"message":"QA relay"}))

                async def tool(name, args):
                    call_id = uuid.uuid4().hex
                    await socket.send(json.dumps({"type":"invoke","call_id":call_id,
                                                  "tool":name,"args":args}))
                    output = json.loads(await asyncio.wait_for(socket.recv(), 15))
                    assert output["type"] == "output" and output["call_id"] == call_id
                    return output

                window = None
                for _ in range(24):
                    response = await tool("desktop_windows", {})
                    assert response["ok"]
                    window = next((item for item in response["data"]["windows"]
                                   if item["title"] == title), None)
                    if window:
                        break
                    await asyncio.sleep(0.25)
                assert window, "Win32 did not enumerate the visible test window"
                assert window["process_id"] == fixture.pid
                assert not (await tool("desktop_focus", {"window_id":window["window_id"],
                    "process_id":fixture.pid + 1}))["ok"]
                focus = await tool("desktop_focus", {"window_id":window["window_id"],
                                                     "process_id":fixture.pid})
                if focus["ok"]:
                    assert focus["data"]["focused"]
                    print("Win32 visible-window enumeration and foreground focus passed.")
                else:
                    assert "Windows did not allow" in focus["data"]["error"]
                    print("Win32 window enumeration passed; Windows denied foreground focus.")

                session = ""

                async def pty(action, **data):
                    response = await tool("pty_session", {"id":session,"action":action,**data})
                    assert response["ok"], response["data"]
                    return response["data"]

                async def start_background():
                    nonlocal session
                    session = str(uuid.uuid4())
                    assert (await pty("open", rows=24, cols=80))["state"] == "running"
                    cursor = 0
                    for _ in range(30):
                        frame = await pty("read", cursor=cursor)
                        cursor = frame["next"]
                        if bytes([27]) + b"[6n" in base64.b64decode(frame["data_base64"]):
                            await pty("write", text=chr(27) + "[1;1R")
                            break
                        await asyncio.sleep(0.1)
                    await pty("resize", rows=31, cols=97)
                    command = """powershell -NoProfile -Command "$p = Start-Process powershell.exe -ArgumentList '-NoProfile','-Command','Start-Sleep -Seconds 60' -WindowStyle Hidden -PassThru; Write-Output ('PLUXA_BG=' + $p.Id + '_DONE')""" + chr(34) + chr(13)
                    assert (await pty("write", text=command))["accepted"] == len(command)
                    cursor = 0
                    output = b""
                    for _ in range(60):
                        frame = await pty("read", cursor=cursor)
                        output += base64.b64decode(frame["data_base64"])
                        cursor = frame["next"]
                        marker = re.search(rb"PLUXA_BG=(\d+)_DONE", output)
                        if marker:
                            handle = kernel.OpenProcess(0x00100000, False, int(marker[1]))
                            assert handle, (marker[1], ctypes.get_last_error())
                            return handle
                        await asyncio.sleep(0.2)
                    raise RuntimeError("ConPTY did not return the fixture marker")

                handle = await start_background()
                try:
                    assert kernel.WaitForSingleObject(handle, 0) == 258
                    assert (await pty("close"))["state"] == "closed"
                    assert kernel.WaitForSingleObject(handle, 3000) == 0
                finally:
                    kernel.CloseHandle(handle)
                print("ConPTY input, output, resize and Job Object background process cleanup passed.")

                handle = await start_background()
                try:
                    await socket.send(json.dumps({"type":"agent_stop","revoked":revoked}))
                    assert await asyncio.to_thread(kernel.WaitForSingleObject, handle, 5000) == 0
                finally:
                    kernel.CloseHandle(handle)
                print(f"Agent {'revocation' if revoked else 'replacement'} terminated an active ConPTY process tree.")
                if not done.done():
                    done.set_result(True)
            except Exception as error:
                if not done.done():
                    done.set_exception(error)

        try:
            async with serve(relay, "127.0.0.1", 0) as server:
                port = server.sockets[0].getsockname()[1]
                agent = subprocess.Popen([agent_exe, "--ephemeral", "--mode", "full", "--workspace",
                    tmp, "--hub", f"ws://127.0.0.1:{port}/ws/agent", "--token", token,
                    "--name", "pluxa-windows-native-qa"], env=dict(os.environ, PLUXA_ENABLE_PTY="1"),
                    stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                    creationflags=subprocess.CREATE_NO_WINDOW)
                await asyncio.wait_for(done, 45)
        finally:
            for child in (agent, fixture):
                if child is not None and child.poll() is None:
                    child.terminate()
                    child.wait(timeout=8)


if __name__ == "__main__":
    if sys.argv[1] == "--fixture":
        window_fixture(sys.argv[2])
    else:
        asyncio.run(smoke(str(Path(sys.argv[1]).resolve()), "--revoke" in sys.argv[2:]))
