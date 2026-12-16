"""Disposable direct UTF-8 HTTP regression; never uses an interactive terminal."""
import json
import os
import sqlite3
import subprocess
import tempfile
import time
import urllib.error
import urllib.request
from pathlib import Path

from http_acceptance import Client
import http_acceptance


class Utf8Client(Client):
    def request(self, data):
        headers = {'Content-Type': 'application/json', 'Accept': 'application/json, text/event-stream', 'MCP-Protocol-Version': self.protocol}
        if self.session:
            headers['Mcp-Session-Id'] = self.session
        return urllib.request.urlopen(urllib.request.Request(http_acceptance.BASE, data, headers), timeout=15)

    def rpc(self, method, params, notification=False):
        self.seq += 1
        obj = {'jsonrpc': '2.0', 'method': method, 'params': params}
        if not notification:
            obj['id'] = self.seq
        data = json.dumps(obj, ensure_ascii=False).encode('utf-8')
        with self.request(data) as response:
            self.session = response.headers.get('Mcp-Session-Id') or self.session
            if notification:
                return None
            if 'text/event-stream' in response.headers.get('Content-Type', ''):
                for line in response:
                    if line.startswith(b'data: ') and line[6:].strip():
                        result = json.loads(line[6:])
                        if result.get('id') == self.seq:
                            break
                else:
                    raise RuntimeError('No matching SSE result')
            else:
                result = json.load(response)
            if 'error' in result:
                raise RuntimeError(result['error'])
            return result['result']


def main():
    binary = Path(os.environ.get('AC74_BIN', 'target/debug/agent-chat')).resolve()
    with tempfile.TemporaryDirectory(prefix='ac74-http-') as tmp:
        db = Path(tmp) / 'chat.sqlite'
        env = dict(os.environ, AGENT_CHAT_DB=str(db), AGENT_CHAT_PORT='18774')
        http_acceptance.BASE = 'http://127.0.0.1:18774/mcp'
        with subprocess.Popen([str(binary), '--server-only'], env=env, cwd=tmp, stdout=subprocess.PIPE, stderr=subprocess.STDOUT) as app:
            try:
                for _ in range(100):
                    try:
                        client = Utf8Client()
                        break
                    except (OSError, urllib.error.URLError):
                        time.sleep(.05)
                else:
                    raise RuntimeError('Server did not start')
                client.connect('transport-v74', 'UTF-8 transport')
                original_session = client.session
                fragment = json.dumps({'jsonrpc':'2.0','id':800,'method':'tools/call','params':{'name':'send_message','arguments':dict(agent_id=client.credentials['agent_id'],session_token=client.credentials['session_token'],request_id='truncated',text='x'*3000)}}).encode()
                try:
                    with client.request(fragment[:508]) as response:
                        body = response.read()
                        assert b'error' in body.lower(), (response.status, body)
                        status = response.status
                except urllib.error.HTTPError as error:
                    status = error.code
                    assert 400 <= status < 500, status
                assert client.tool('agent_status')['structuredContent']['connected']
                assert client.session == original_session
                with sqlite3.connect(db) as connection:
                    assert connection.execute("SELECT count(*) FROM messages WHERE role='agent'").fetchone()[0] == 0
                print('PASS malformed 508-byte JSON:', status, '; same HTTP and agent session; no message inserted', flush=True)
                for size in (509, 8192, 65536):
                    pattern = 'Кириллица · 日本語 · 😀\n'
                    unit = pattern.encode('utf-8')
                    text = pattern*(size//len(unit)) + 'x'*(size%len(unit))
                    assert len(text.encode('utf-8')) == size
                    result = client.tool('send_message', request_id=f'utf8-{size}', text=text)
                    assert not result.get('isError'), result
                    again = client.tool('send_message', request_id=f'utf8-{size}', text=text)
                    assert again['structuredContent'] == result['structuredContent']
                    with sqlite3.connect(db) as connection:
                        assert connection.execute('SELECT count(*) FROM messages WHERE text=?', (text,)).fetchone()[0] == 1
                    print('PASS exact UTF-8 payload and idempotent retry:', size, 'bytes', flush=True)
                rejected = client.tool('send_message',request_id='oversize',text='x'*65537)
                assert rejected.get('isError'), rejected
                assert client.tool('agent_status')['structuredContent']['connected']
                assert client.session == original_session
                print('PASS 65537-byte rejection preserves session', flush=True)
            finally:
                app.terminate()
                try:
                    app.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    app.kill()
                    app.wait()


if __name__ == '__main__':
    main()
