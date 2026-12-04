import hashlib, http.server, json, os, subprocess, threading, time
from urllib.error import HTTPError
from urllib.request import Request, urlopen

BASE = 'http://127.0.0.1:18441'
SHA = 'a' * 40
PAYLOAD = b'pluxa-smoke-artifact-zip-bytes'

class MockState:
    def __init__(self):
        self.lock = threading.Lock()
        self.dispatches = []
        self.runs = {}
        self.reconcile_polls = 0
        self.cancel_confirmed = False

STATE = MockState()

class MockGitHub(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def _json(self, code, data):
        body = json.dumps(data).encode()
        self.send_response(code)
        self.send_header('Content-Type', 'application/json')
        self.send_header('Content-Length', str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_POST(self):
        length = int(self.headers.get('Content-Length', 0))
        raw = self.rfile.read(length)
        if self.path == '/repos/acme/app/actions/workflows/pluxa-smoke.yml/dispatches':
            body = json.loads(raw)
            assert body['ref'] == 'main', body
            assert body['inputs']['pluxa_revision'] == SHA, body
            corr = body['inputs']['pluxa_correlation']
            with STATE.lock:
                STATE.dispatches.append(corr)
                run_id = 500 + len(STATE.dispatches)
                STATE.runs[str(run_id)] = {
                    'id': run_id,
                    'path': '.github/workflows/pluxa-smoke.yml',
                    'head_sha': body['inputs']['pluxa_revision'],
                    'display_title': f'Pluxa Smoke ({corr})',
                    'status': 'in_progress',
                    'conclusion': None,
                }
            self.send_response(204)
            self.end_headers()
        elif self.path.endswith('/cancel'):
            run_id = self.path.split('/')[-2]
            with STATE.lock:
                if run_id in STATE.runs:
                    STATE.runs[run_id]['status'] = 'completed'
                    STATE.runs[run_id]['conclusion'] = 'cancelled'
                    STATE.cancel_confirmed = True
            self.send_response(202)
            self.end_headers()
        else:
            self.send_response(404)
            self.end_headers()

    def do_GET(self):
        if self.path.startswith('/repos/acme/app/actions/workflows/pluxa-smoke.yml/runs'):
            with STATE.lock:
                STATE.reconcile_polls += 1
                # Delay visibility on first poll to exercise reconciling backoff
                visible = [] if STATE.reconcile_polls == 1 else list(STATE.runs.values())
            self._json(200, {'workflow_runs': visible})
        elif self.path == '/repos/acme/app/actions/runs/501/artifacts':
            self._json(200, {
                'artifacts': [{
                    'id': 77,
                    'name': 'pluxa-smoke-fixture',
                    'size_in_bytes': len(PAYLOAD),
                    'expired': False,
                    'archive_download_url': f'http://127.0.0.1:{self.server.server_port}/repos/acme/app/actions/artifacts/77/zip',
                }]
            })
        elif self.path == '/repos/acme/app/actions/artifacts/77/zip':
            self.send_response(200)
            self.send_header('Content-Type', 'application/octet-stream')
            self.send_header('Content-Length', str(len(PAYLOAD)))
            self.end_headers()
            self.wfile.write(PAYLOAD)
        elif self.path.startswith('/repos/acme/app/actions/runs/'):
            run_id = self.path.split('/')[-1]
            with STATE.lock:
                run = dict(STATE.runs.get(run_id, {}))
            if not run:
                self.send_response(404)
                self.end_headers()
                return
            self._json(200, run)
        else:
            self.send_response(404)
            self.end_headers()

def req(path, data=None, token=None, status=200):
    headers = {}
    if token:
        headers['Authorization'] = f'Bearer {token}'
    if data is not None:
        headers['Content-Type'] = 'application/json'
        data = json.dumps(data).encode()
    try:
        resp = urlopen(Request(BASE + path, data, headers), timeout=5)
    except HTTPError as err:
        resp = err
    with resp:
        raw = resp.read()
        assert resp.code == status, (path, resp.code, raw)
        return json.loads(raw) if 'application/json' in resp.headers.get('Content-Type', '') else raw

def wait_for(fn, attempts=80):
    for _ in range(attempts):
        try:
            if fn():
                return
        except OSError:
            pass
        time.sleep(0.25)
    raise RuntimeError('Timed out waiting')

server = http.server.ThreadingHTTPServer(('127.0.0.1', 0), MockGitHub)
threading.Thread(target=server.serve_forever, daemon=True).start()
gh_port = server.server_address[1]

env = dict(
    os.environ,
    PLUXA_BIND='127.0.0.1:18441',
    PLUXA_PUBLIC_URL=BASE,
    PLUXA_TOKEN='test-master-for-local-qa-only',
    PLUXA_SIGNUP='true',
    PLUXA_GITHUB_TOKEN='ghp_smoke_test',
    PLUXA_GITHUB_USERS='admin@runs.test',
    PLUXA_GITHUB_REPOS='acme/app',
    PLUXA_GITHUB_WORKFLOWS='pluxa-smoke.yml',
    PLUXA_GITHUB_REFS='main',
    PLUXA_GITHUB_API=f'http://127.0.0.1:{gh_port}',
)

hub = subprocess.Popen(['target/debug/hub'], env=env)
try:
    wait_for(lambda: req('/api/status')['ok'])
    admin = req('/api/auth/register', {'email': 'admin@runs.test', 'password': 'runs-password-1'}, status=201)['token']
    outsider = req('/api/auth/register', {'email': 'user@runs.test', 'password': 'runs-password-2'}, status=201)['token']

    # 1. Policy checks
    base_run = {'provider': 'github', 'target': 'acme/app', 'workflow': 'pluxa-smoke.yml', 'ref': 'main', 'revision': SHA, 'idempotency_key': 'run-1'}
    req('/api/runs', base_run, outsider, status=403)
    req('/api/runs', dict(base_run, target='evil/repo', idempotency_key='bad-repo'), admin, status=403)
    req('/api/runs', dict(base_run, workflow='ci.yml', idempotency_key='bad-wf'), admin, status=403)
    req('/api/runs', dict(base_run, ref=SHA, idempotency_key='bad-ref-sha'), admin, status=400)
    req('/api/runs', dict(base_run, ref='other', idempotency_key='bad-ref-allow'), admin, status=403)
    req('/api/runs', dict(base_run, revision='main', idempotency_key='bad-rev'), admin, status=400)

    # 2. Admission & idempotency
    run1 = req('/api/runs', base_run, admin, status=202)['run']
    assert req('/api/runs', base_run, admin, status=202)['run']['id'] == run1['id']
    req('/api/runs', dict(base_run, revision='b' * 40), admin, status=409)

    # 3. Wait for reconcile to resolve 501, then simulate Hub restart while running
    wait_for(lambda: req(f"/api/runs/{run1['id']}", token=admin)['run']['status'] == 'running')
    assert len(STATE.dispatches) == 1
    hub.terminate()
    hub.wait(timeout=10)

    with STATE.lock:
        STATE.runs['501']['status'] = 'completed'
        STATE.runs['501']['conclusion'] = 'success'

    hub = subprocess.Popen(['target/debug/hub'], env=env)
    wait_for(lambda: req('/api/status')['ok'])
    wait_for(lambda: req(f"/api/runs/{run1['id']}", token=admin)['run']['status'] == 'completed')
    assert len(STATE.dispatches) == 1

    # 4. Artifact listing, import, ownership check, and SHA-256 download
    detail = req(f"/api/runs/{run1['id']}", token=admin)
    assert len(detail['remote_artifacts']) == 1
    req(f"/api/runs/{run1['id']}", token=outsider, status=404)
    req(f"/api/runs/{run1['id']}/import", {'artifact_id': '77'}, outsider, status=403)
    imported = req(f"/api/runs/{run1['id']}/import", {'artifact_id': '77'}, admin, status=201)['artifact']
    assert imported['sha256'] == hashlib.sha256(PAYLOAD).hexdigest()
    assert imported['run_id'] == run1['id']
    assert req(f"/api/artifacts/{imported['id']}/chunks/0", token=admin) == PAYLOAD
    req(f"/api/artifacts/{imported['id']}/chunks/0", token=outsider, status=404)

    # 5. Cancellation confirmed by GitHub
    run2 = req('/api/runs', dict(base_run, idempotency_key='run-2'), admin, status=202)['run']
    wait_for(lambda: req(f"/api/runs/{run2['id']}", token=admin)['run']['status'] == 'running')
    req(f"/api/runs/{run2['id']}/cancel", {}, admin)
    wait_for(lambda: req(f"/api/runs/{run2['id']}", token=admin)['run']['status'] == 'cancelled')
    assert STATE.cancel_confirmed
    print('GitHub Actions admission policy, reconcile backoff, restart recovery, cancellation, and artifact import passed')
finally:
    hub.terminate()
    hub.wait(timeout=10)
    server.shutdown()
