import base64, hashlib, json, os, re, subprocess, tempfile, time
from pathlib import Path
from urllib.error import HTTPError
from urllib.parse import urlencode, urlparse, parse_qs
from urllib.request import Request, build_opener, HTTPRedirectHandler

class NoRedirect(HTTPRedirectHandler):
    def redirect_request(self, *args, **kwargs):
        return None

base = 'http://127.0.0.1:18439'
opener = build_opener(NoRedirect())
def request(path, data=None, token=None, *, status=200, form=False):
    headers = {}
    if token:
        headers['Authorization'] = 'Bearer ' + token
    if data is not None:
        headers['Content-Type'] = 'application/x-www-form-urlencoded' if form else 'application/json'
        data = (urlencode(data) if form else json.dumps(data)).encode()
    try:
        response = opener.open(Request(base + path, data, headers), timeout=5)
    except HTTPError as error:
        response = error
    with response:
        payload = response.read()
        assert response.code == status, (path, response.code, payload)
        return (json.loads(payload) if response.headers.get_content_type() == 'application/json' else payload), response.headers

def call(name, arguments, token):
    result, _ = request('/mcp', {'jsonrpc':'2.0', 'id':1, 'method':'tools/call', 'params':{'name':name, 'arguments':arguments}}, token)
    return result['result']

def wait_for_status(predicate):
    for _ in range(80):
        try:
            if predicate():
                return
        except OSError:
            pass
        time.sleep(0.25)
    raise RuntimeError('Timed out waiting for Pluxa')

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
        request('/api/pair/approve', {'code':code}, status=401)
        request('/api/pair/approve', {'code':code}, token)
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
        assert call('run', {'device':'phase1-agent','command':'true'}, token)['isError']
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
        request('/api/devices/revoke', {'device_id':'phase1-agent'}, token)
        assert call('read', args, token)['isError']
        print('PostgreSQL, pairing, Agent–Hub–MCP, OAuth PKCE, and revocation passed')
    finally:
        for process in (agent, hub):
            if process:
                process.terminate()
                process.wait(timeout=10)
