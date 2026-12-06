"""Verify Kaggle account ownership against a disposable PostgreSQL CI database."""
import base64
import http.server
import json
import os
import secrets
import subprocess
import threading
import time
from urllib.error import HTTPError
from urllib.request import Request, urlopen

BASE = 'http://127.0.0.1:18447'
PATH = '/api/kaggle/connections'
NOTEBOOK = 'fixture-owner/private-notebook'
TOKEN = secrets.token_urlsafe(24)
SERVICE_TOKEN = secrets.token_urlsafe(32)


class Adapter(http.server.BaseHTTPRequestHandler):
    def do_POST(self):
        received = json.loads(self.rfile.read(int(self.headers['Content-Length'])))
        accepted = (
            self.path == '/connection/check'
            and self.headers.get('Authorization') == f'Bearer {SERVICE_TOKEN}'
            and received == {'notebook': NOTEBOOK, 'token': TOKEN}
        )
        self.send_response(200 if accepted else 422)
        self.end_headers()

    def log_message(self, *_):
        pass


def request(path, method='GET', data=None, token=None, status=200):
    headers = {'Content-Type': 'application/json'}
    if token:
        headers['Authorization'] = f'Bearer {token}'
    body = json.dumps(data).encode() if data is not None else None
    try:
        response = urlopen(Request(BASE + path, data=body, headers=headers, method=method), timeout=5)
    except HTTPError as error:
        response = error
    with response:
        result = response.read()
        assert response.status == status, (path, response.status, status)
        assert TOKEN.encode() not in result
        return json.loads(result)


def main():
    adapter = http.server.ThreadingHTTPServer(('127.0.0.1', 0), Adapter)
    threading.Thread(target=adapter.serve_forever, daemon=True).start()
    env = dict(os.environ,
               PLUXA_BIND='127.0.0.1:18447',
               PLUXA_PUBLIC_URL=BASE,
               PLUXA_TOKEN=secrets.token_urlsafe(32),
               PLUXA_SIGNUP='true',
               PLUXA_KAGGLE_CHECK_URL=f'http://127.0.0.1:{adapter.server_port}/connection/check',
               PLUXA_KAGGLE_CONNECTION_BEARER=SERVICE_TOKEN,
               PLUXA_KAGGLE_STORAGE_KEY=base64.b64encode(secrets.token_bytes(32)).decode())
    hub = subprocess.Popen([os.environ.get('PLUXA_TEST_HUB', 'target/debug/hub')], env=env)
    try:
        for _ in range(80):
            if hub.poll() is not None:
                raise RuntimeError('Hub exited during startup')
            try:
                request('/api/status')
                break
            except OSError:
                time.sleep(0.25)
        else:
            raise RuntimeError('Hub did not become ready')

        request(PATH, status=401)
        users = [request('/api/auth/register', 'POST', {
            'email': f'kaggle-{secrets.token_hex(6)}@fixture.test',
            'password': 'test-password-for-ci',
        }, status=201)['token'] for _ in range(2)]
        owner, other = users
        body = {'label': 'Personal Kaggle', 'notebook': NOTEBOOK, 'token': TOKEN}
        created = request(PATH, 'POST', body, owner, 201)
        request(PATH, 'POST', body, owner, 409)
        item_path = PATH + '/' + created['id']
        assert request(PATH, token=other)['connections'] == []
        request(item_path + '/check', 'POST', token=other, status=404)
        request(item_path, 'DELETE', token=other, status=404)
        assert request(item_path + '/check', 'POST', token=owner)['ok']
        assert request(PATH, token=owner)['connections'][0]['checked_at']
        request(item_path, 'DELETE', token=owner)
        assert request(PATH, token=owner)['connections'] == []
        print('Kaggle connection creation, verification, user isolation, and removal passed')
    finally:
        hub.terminate()
        hub.wait(timeout=10)
        adapter.shutdown()
        adapter.server_close()


if __name__ == '__main__':
    main()
