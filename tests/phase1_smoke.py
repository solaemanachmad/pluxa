import base64, hashlib, json, os, re, signal, subprocess, tempfile, time
from concurrent.futures import ThreadPoolExecutor
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from threading import Thread
from urllib.error import HTTPError
from urllib.parse import urlencode, urlparse, parse_qs
from urllib.request import Request, build_opener, HTTPRedirectHandler

class NoRedirect(HTTPRedirectHandler):
    def redirect_request(self, *args, **kwargs):
        return None

base = 'http://127.0.0.1:18439'
opener = build_opener(NoRedirect())
def request(path, data=None, token=None, *, status=200, form=False, method=None):
    headers = {}
    if token:
        headers['Authorization'] = 'Bearer ' + token
    if isinstance(data, bytes):
        headers['Content-Type'] = 'application/octet-stream'
    elif data is not None:
        headers['Content-Type'] = 'application/x-www-form-urlencoded' if form else 'application/json'
        data = (urlencode(data) if form else json.dumps(data)).encode()
    try:
        response = opener.open(Request(base + path, data, headers, method=method), timeout=5)
    except HTTPError as error:
        response = error
    with response:
        payload = response.read()
        assert response.code == status, (path, response.code, payload)
        return (json.loads(payload) if response.headers.get_content_type() == 'application/json' else payload), response.headers

def call(name, arguments, token):
    result, _ = request('/mcp', {'jsonrpc':'2.0', 'id':1, 'method':'tools/call', 'params':{'name':name, 'arguments':arguments}}, token)
    return result['result']

def wait_for_status(predicate, attempts=80):
    for _ in range(attempts):
        try:
            if predicate():
                return
        except OSError:
            pass
        time.sleep(0.25)
    raise RuntimeError('Timed out waiting for Pluxa')

class ExtensionFixture(BaseHTTPRequestHandler):
    def do_POST(self):
        call = json.loads(self.rfile.read(int(self.headers['Content-Length'])))
        if call['method'] == 'tools/list':
            result = {'tools': [{'name': 'run_status', 'inputSchema': {'type': 'object'}}]}
        else:
            assert call['method'] == 'tools/call' and call['params']['name'] == 'run_status'
            result = {'content': [{'type': 'text', 'text': 'fixture result'}]}
        payload = json.dumps({'jsonrpc': '2.0', 'id': call['id'], 'result': result}).encode()
        self.send_response(200)
        self.send_header('Content-Type', 'application/json')
        self.send_header('Content-Length', str(len(payload)))
        self.end_headers()
        self.wfile.write(payload)

    def log_message(self, *_):
        pass


def verify_extension_access(admin, ordinary_user):
    with ThreadingHTTPServer(('127.0.0.1', 0), ExtensionFixture) as extension:
        worker = Thread(target=extension.serve_forever, daemon=True)
        worker.start()
        try:
            endpoint = f'http://127.0.0.1:{extension.server_port}/mcp'
            request('/api/extensions', {'slug':'research-lab', 'name':'Fixture', 'endpoint':endpoint}, admin)
            discovery = {'jsonrpc':'2.0', 'id':1, 'method':'tools/list'}
            private_tool = 'research-lab__run-status'
            assert private_tool in {tool['name'] for tool in request('/mcp', discovery, admin)[0]['result']['tools']}
            assert private_tool not in {tool['name'] for tool in request('/mcp', discovery, ordinary_user)[0]['result']['tools']}
            assert call(private_tool, {}, admin)['content'][0]['text'] == 'fixture result'
            assert call(private_tool, {}, ordinary_user)['isError']
        finally:
            extension.shutdown()
            worker.join()

with tempfile.TemporaryDirectory() as folder:
    workspace = Path(folder) / "workspace"
    workspace.mkdir()
    outside = Path(folder) / "outside.txt"
    outside.write_text("outside-workspace")
    (workspace / "outside-link").symlink_to(outside)
    os.link(outside, workspace / "outside-hardlink")
    log = Path(folder) / 'agent.log'
    env = dict(os.environ, PLUXA_BIND='127.0.0.1:18439', PLUXA_PUBLIC_URL=base,
               PLUXA_TOKEN='test-master-for-local-qa-only', PLUXA_SIGNUP='false', RESEND_API_KEY='')
    hub = subprocess.Popen(['target/debug/hub'], env=env)
    agent = None
    full_agent = None
    try:
        wait_for_status(lambda: request('/api/status')[0]['ok'])
        credentials = {'email':'phase1@example.test', 'password':'phase1-qa-password'}
        token = request('/api/auth/register', credentials, status=201)[0]['token']
        request('/api/auth/register', dict(credentials, email='second@example.test'), status=403)
        request('/mcp', {'jsonrpc':'2.0','id':1,'method':'tools/list'}, status=401)
        with log.open('w') as stream:
            agent = subprocess.Popen(['target/debug/agent', '--ephemeral', '--hub',
                'ws://127.0.0.1:18439/ws/agent', '--name', 'phase1-agent',
                '--workspace', str(workspace), '--mode', 'workspace'], stdout=stream, stderr=stream)
        wait_for_status(lambda: re.search(r'PLX-[A-F0-9]{12}', log.read_text()))
        code = re.search(r'PLX-[A-F0-9]{12}', log.read_text()).group()
        request('/api/pair/preview', {'code':code}, status=401)
        preview, _ = request('/api/pair/preview', {'code':code}, token)
        assert preview == {'ok': True, 'device_id': 'phase1-agent', 'os': 'linux', 'mode': 'workspace'}
        request('/api/pair/approve', {'code':code}, status=401)
        request('/api/pair/approve', {'code':code}, token)
        request('/api/pair/preview', {'code':code}, token, status=404)
        request('/api/pair/poll/' + code, status=404)
        wait_for_status(lambda: request('/api/status', token=token)[0]['online_devices'])
        args = {'device':'phase1-agent','path':'qa.txt'}
        assert not call('write', dict(args, content='phase1-ok'), token).get('isError')
        assert 'phase1-ok' in str(call('read', args, token))
        assert call('read', dict(args, path='outside-link'), token)['isError']
        assert call('write', dict(args, path='outside-link', content='blocked'), token)['isError']
        assert call('read', dict(args, path='outside-hardlink'), token)['isError']
        assert call('write', dict(args, path='outside-hardlink', content='blocked'), token)['isError']
        assert outside.read_text() == 'outside-workspace'
        reject = call('write', dict(args, content='corrupt', sha256='0'*64), token)
        assert reject['isError'] and (workspace / 'qa.txt').read_text() == 'phase1-ok'
        transfer = call('transfer', {'from':'phase1-agent','source':'qa.txt',
                        'to':'phase1-agent','target':'copied.txt'}, token)
        expected_hash = hashlib.sha256(b'phase1-ok').hexdigest()
        assert expected_hash in str(transfer) and (workspace / 'copied.txt').read_text() == 'phase1-ok'
        assert call('run', {'device':'phase1-agent','command':'true'}, token)['isError']
        request('/api/jobs', status=401)
        request('/api/jobs', {'device':'unowned-device', 'idempotency_key':'unowned'}, token, status=404)
        os.kill(agent.pid, signal.SIGSTOP)
        try:
            inspect = {'device':'phase1-agent', 'idempotency_key':'inspection-once'}
            device_job = request('/api/jobs', inspect, token, status=202)[0]['job']
            assert request('/api/jobs', inspect, token, status=202)[0]['job']['id'] == device_job['id']
            wait_for_status(lambda: any(job['id'] == device_job['id'] and job['status'] == 'running'
                for job in request('/api/jobs', token=token)[0]['jobs']))
            cancelled_job = request('/api/jobs', dict(inspect, idempotency_key='cancel-before-dispatch'),
                                    token, status=202)[0]['job']
            request(f"/api/jobs/{cancelled_job['id']}/cancel", {}, token)
        finally:
            os.kill(agent.pid, signal.SIGCONT)
        wait_for_status(lambda: any(job['id'] == device_job['id'] and job['status'] == 'completed'
            for job in request('/api/jobs', token=token)[0]['jobs']))
        assert device_job['id'] in str(call('jobs_status', {}, token))
        delayed = {'device':'phase1-agent', 'idempotency_key':'scheduled', 'priority':2,
                   'delay_seconds':30}
        planned = request('/api/jobs', delayed, token, status=202)[0]['job']
        assert planned['priority'] == 2 and planned['attempt'] == 0
        assert request('/api/jobs', delayed, token, status=202)[0]['job']['id'] == planned['id']
        request('/api/jobs', dict(delayed, priority=1), token, status=409)
        assert request(f"/api/jobs/{planned['id']}/cancel", {}, token)[0]['status'] == 'cancelled'

        os.kill(agent.pid, signal.SIGSTOP)
        try:
            active = request('/api/jobs', {'device':'phase1-agent', 'idempotency_key':'cancel-running'},
                             token, status=202)[0]['job']
            wait_for_status(lambda: any(job['id'] == active['id'] and job['status'] == 'running'
                for job in request('/api/jobs', token=token)[0]['jobs']))
            status = request(f"/api/jobs/{active['id']}/cancel", {}, token)[0]['status']
            assert status == 'cancelling'
        finally:
            os.kill(agent.pid, signal.SIGCONT)
        wait_for_status(lambda: any(job['id'] == active['id'] and job['status'] == 'cancelled'
            and job['result'] is None and job['attempt'] == 1
            for job in request('/api/jobs', token=token)[0]['jobs']))
        request('/api/terminal/phase1-agent/jobs', {'command':'true'}, status=401)
        request('/api/terminal/phase1-agent/jobs', {'command':'true'}, token, status=403)
        full_log = Path(folder) / 'full-agent.log'
        with full_log.open('w') as stream:
            full_agent = subprocess.Popen(['target/debug/agent', '--ephemeral', '--hub',
                'ws://127.0.0.1:18439/ws/agent', '--name', 'phase2-terminal-agent',
                '--workspace', str(workspace), '--mode', 'full'], stdout=stream, stderr=stream)
        wait_for_status(lambda: re.search(r'PLX-[A-F0-9]{12}', full_log.read_text()))
        full_code = re.search(r'PLX-[A-F0-9]{12}', full_log.read_text()).group()
        request('/api/pair/approve', {'code':full_code}, token)
        wait_for_status(lambda: any(device['device_id'] == 'phase2-terminal-agent'
            for device in request('/api/status', token=token)[0]['online_devices']))
        if os.environ.get('PLUXA_TEST_X11') == '1':
            restricted = call('screen', {'device':'phase1-agent'}, token)
            assert restricted['isError']
            windows = call('desktop_windows', {'device':'phase2-terminal-agent'}, token)
            desktop = json.loads(windows['content'][0]['text'])['windows']
            window = next(item for item in desktop if 'PluxaPhase2Fixture' in item['title'])
            focus = call('desktop_focus', {'device':'phase2-terminal-agent',
                                           'window_id':window['window_id']}, token)
            assert not focus.get('isError'), focus
            frame = call('screen', {'device':'phase2-terminal-agent',
                                    'window_id':window['window_id']}, token)
            image = next(item for item in frame['content'] if item['type'] == 'image')
            assert base64.b64decode(image['data']).startswith(b'\xff\xd8')
        terminal_path = '/api/terminal/phase2-terminal-agent/jobs'
        assert request(terminal_path, token=token)[0]['jobs'] == []
        terminal = request(terminal_path, {'command':"printf 'terminal-job-ok'"}, token)[0]
        assert terminal['status'] == 'succeeded'
        assert terminal['output']['stdout'] == 'terminal-job-ok'
        history = request(terminal_path, token=token)[0]['jobs']
        assert history[0]['id'] == terminal['id'] and history[0]['exit_code'] == 0
        assert 'terminal-job-ok' not in str(history)
        failed = request(terminal_path, {'command':'exit 7'}, token)[0]
        assert failed['status'] == 'failed' and failed['output']['exit_code'] == 7
        large = request(terminal_path, {'command':'head -c 300000 /dev/zero'}, token)[0]
        assert len(large['output']['stdout']) == 256 * 1024
        assert large['output']['stdout_truncated']
        with ThreadPoolExecutor(max_workers=1) as terminal_executor:
            slow = terminal_executor.submit(request, terminal_path, {'command':'sleep 2'}, token)
            wait_for_status(lambda: request(terminal_path, token=token)[0]['jobs'][0]['status'] == 'running')
            request(terminal_path, {'command':'true'}, token, status=409)
            assert slow.result()[0]['status'] == 'succeeded'
        redirect = 'http://127.0.0.1:18440/callback'
        client = request('/oauth/register', {'redirect_uris':[redirect]}, status=201)[0]['client_id']
        verifier = 'v' * 43
        challenge = base64.urlsafe_b64encode(hashlib.sha256(verifier.encode()).digest()).decode().rstrip('=')
        _, headers = request('/oauth/authorize', dict(credentials, client_id=client, redirect_uri=redirect,
            code_challenge=challenge, code_challenge_method='S256', state='smoke'), status=303, form=True)
        query = parse_qs(urlparse(headers['Location']).query)
        assert query['state'] == ['smoke']
        exchange = dict(grant_type='authorization_code', code=query['code'][0], redirect_uri=redirect,
                        client_id=client, code_verifier=verifier)
        request('/oauth/token', dict(exchange, code_verifier='x'*43), status=400, form=True)
        oauth = request('/oauth/token', exchange, form=True)[0]['access_token']
        request('/oauth/token', exchange, status=400, form=True)
        assert 'phase1-ok' in str(call('read', args, oauth))
        assert not request('/api/status', token=oauth)[0]['authenticated']
        request(terminal_path, token=oauth, status=401)
        request('/api/devices/revoke', {'device_id':'phase1-agent'}, token)
        assert call('read', args, token)['isError']
        chunk = b'A' * (1024 * 1024)
        remainder = b'phase2-resume'
        digest = hashlib.sha256(chunk + remainder).hexdigest()
        upload = request('/api/artifacts', {'name':'resumable.txt','size':len(chunk)+len(remainder),
                                             'sha256':digest, 'job_id':device_job['id']}, token, status=201)[0]['artifact']
        upload_path = f"/api/artifacts/{upload['id']}"
        request(f'{upload_path}/chunks/0', chunk, token, method='PUT')
        request(f'{upload_path}/chunks/0', chunk, token, method='PUT')
        request(f'{upload_path}/chunks/0', b'B' * len(chunk), token, method='PUT', status=409)
        request(f'{upload_path}/chunks/0', token=token, status=404)
        request(f'{upload_path}/finalize', {}, token, status=409)
        bad = request('/api/artifacts', {'name':'bad.txt','size':3,'sha256':'a'*64}, token,
                      status=201)[0]['artifact']
        bad_path = f"/api/artifacts/{bad['id']}"
        request(f'{bad_path}/chunks/0', b'bad', token, method='PUT')
        request(f'{bad_path}/finalize', {}, token, status=422)
        request(f'{bad_path}/chunks/0', token=token, status=404)
        interrupted = {'device':'phase2-terminal-agent', 'idempotency_key':'interrupted-once'}
        os.kill(full_agent.pid, signal.SIGSTOP)
        try:
            interrupted_job = request('/api/jobs', interrupted, token, status=202)[0]['job']
            wait_for_status(lambda: any(job['id'] == interrupted_job['id'] and job['status'] == 'running'
                for job in request('/api/jobs', token=token)[0]['jobs']))
            hub.terminate()
            hub.wait(timeout=10)
        finally:
            os.kill(full_agent.pid, signal.SIGCONT)
        hub = subprocess.Popen(['target/debug/hub'], env=dict(env, PLUXA_SIGNUP='true'))
        wait_for_status(lambda: request('/api/status')[0]['ok'])
        outsider = request('/api/auth/register', dict(credentials, email='outsider@example.test'), status=201)[0]['token']
        verify_extension_access(token, outsider)
        assert request('/api/artifacts', token=outsider)[0]['artifacts'] == []
        request('/api/artifacts', {'name':'foreign.txt','size':0,
                'sha256':hashlib.sha256(b'').hexdigest(), 'job_id':device_job['id']}, outsider, status=409)
        request(f'{upload_path}/chunks/{len(chunk)}', remainder, outsider, method='PUT', status=404)
        saved = request('/api/artifacts', token=token)[0]['artifacts']
        assert next(item for item in saved if item['id'] == upload['id'])['received'] == len(chunk)
        request(f'{upload_path}/chunks/{len(chunk)}', remainder, token, method='PUT')
        artifact = request(f'{upload_path}/finalize', {}, token)[0]['artifact']
        assert artifact['completed'] and artifact['job_id'] == device_job['id']
        assert upload['id'] in str(call('artifacts_list', {}, token))
        assert upload['id'] not in str(call('artifacts_list', {}, outsider))
        assert request(f'{upload_path}/chunks/0', token=token)[0] == chunk
        assert request(f'{upload_path}/chunks/{len(chunk)}', token=token)[0] == remainder
        request(f'{upload_path}/chunks/0', token=outsider, status=404)
        assert request('/api/jobs', token=outsider)[0]['jobs'] == []
        request(f"/api/jobs/{interrupted_job['id']}/cancel", {}, outsider, status=404)
        wait_for_status(lambda: any(job['id'] == interrupted_job['id'] and job['status'] == 'interrupted'
            for job in request('/api/jobs', token=token)[0]['jobs']), attempts=150)
        assert request('/api/jobs', interrupted, token, status=202)[0]['job']['id'] == interrupted_job['id']
        history = request(terminal_path, token=token)[0]['jobs']
        assert any(job['id'] == terminal['id'] and job['status'] == 'succeeded' for job in history)
        jobs = {job['id']: job for job in request('/api/jobs', token=token)[0]['jobs']}
        assert jobs[device_job['id']]['status'] == 'completed'
        assert jobs[device_job['id']]['progress'] == 100
        assert jobs[device_job['id']]['stage'] == 'completed'
        assert jobs[cancelled_job['id']]['status'] == 'cancelled'
        request('/api/jobs', {'device':'phase2-terminal-agent', 'idempotency_key':'bad-kind', 'kind':'unknown'}, token, status=400)
        request('/api/jobs', dict(interrupted, kind='deep'), token, status=409)
        deep_job = request('/api/jobs', {'device':'phase2-terminal-agent', 'idempotency_key':'deep-once', 'kind':'deep'}, token, status=202)[0]['job']
        wait_for_status(lambda: any(job['id'] == deep_job['id'] and job['status'] == 'completed'
            for job in request('/api/jobs', token=token)[0]['jobs']))
        deep_done = next(job for job in request('/api/jobs', token=token)[0]['jobs'] if job['id'] == deep_job['id'])
        assert deep_done['kind'] == 'deep' and deep_done['progress'] == 100 and deep_done['stage'] == 'completed'
        assert deep_done['result']['entries'] >= 2
        request(f'{upload_path}/retention', {'hours': 0}, token, status=400)
        retained = request(f'{upload_path}/retention', {'hours': 48}, token)[0]['artifact']
        assert retained['ttl'] == 48
        chunked_src = workspace / 'chunk-src.bin'
        chunked_dst = workspace / 'chunk-dst.bin'
        chunked_data = b'pluxa-chunk-' * 200
        chunked_src.write_bytes(chunked_data)
        staged = request('/api/artifacts/transfer', {
            'from': 'phase2-terminal-agent',
            'source': 'chunk-src.bin',
            'to': 'phase2-terminal-agent',
            'target': 'chunk-dst.bin',
            'chunk': 512,
            'ttl': 24,
        }, token, status=201)[0]['artifact']
        assert staged['state'] == 'completed' and staged['ttl'] == 24
        assert staged['sha256'] == hashlib.sha256(chunked_data).hexdigest()
        assert chunked_dst.read_bytes() == chunked_data
        with ThreadPoolExecutor(max_workers=1) as pool:
            inflight = pool.submit(request, '/api/artifacts/transfer', {
                'from': 'phase2-terminal-agent',
                'source': 'chunk-src.bin',
                'to': 'phase2-terminal-agent',
                'target': 'chunk-abort.bin',
                'chunk': 64,
            }, token, status=409)
            time.sleep(0.05)
            full_agent.terminate()
            full_agent.wait(timeout=10)
            aborted = inflight.result()[0]['artifact']
            assert aborted['state'] == 'interrupted'
        offline_home = Path(folder) / 'offline-home'
        offline_home.mkdir()
        offline_log = Path(folder) / 'offline-agent.log'
        offline_env = dict(os.environ, HOME=str(offline_home))
        offline_cmd = ['target/debug/agent', '--hub', 'ws://127.0.0.1:18439/ws/agent',
                       '--name', 'offline-revoke-agent', '--workspace', str(workspace), '--mode', 'workspace']
        with offline_log.open('w') as stream:
            offline_agent = subprocess.Popen(offline_cmd, env=offline_env, stdout=stream, stderr=stream)
        try:
            wait_for_status(lambda: re.search(r'PLX-[A-F0-9]{12}', offline_log.read_text()))
            offline_code = re.search(r'PLX-[A-F0-9]{12}', offline_log.read_text()).group()
            request('/api/pair/approve', {'code': offline_code}, token)
            wait_for_status(lambda: any(d['device_id'] == 'offline-revoke-agent'
                for d in request('/api/status', token=token)[0]['online_devices']))
            token_file = offline_home / '.pluxa' / 'offline-revoke-agent.token'
            wait_for_status(lambda: token_file.exists())
            offline_agent.terminate()
            offline_agent.wait(timeout=10)
            wait_for_status(lambda: all(d['device_id'] != 'offline-revoke-agent'
                for d in request('/api/status', token=token)[0]['online_devices']))
            request('/api/devices/revoke', {'device_id': 'offline-revoke-agent'}, token)
            with offline_log.open('w') as stream:
                offline_agent = subprocess.Popen(offline_cmd, env=offline_env, stdout=stream, stderr=stream)
            wait_for_status(lambda: 'Clearing rejected device token' in offline_log.read_text())
            wait_for_status(lambda: not token_file.exists())
        finally:
            if offline_agent and offline_agent.poll() is None:
                offline_agent.terminate()
                offline_agent.wait(timeout=10)
        print('PostgreSQL, pairing, Agent–Hub–MCP, OAuth PKCE, terminal jobs, device job recovery, resumable artifacts, and revocation passed')
    finally:
        for process in (full_agent, agent, hub):
            if process and process.poll() is None:
                process.terminate()
                process.wait(timeout=10)
