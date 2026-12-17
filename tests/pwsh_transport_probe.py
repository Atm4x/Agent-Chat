"""Credential-free localhost/Windows PowerShell diagnostic.

Run under the PTY you want to check. The default tests the production guard;
the explicit Continue control may fail on an affected ConPTY host. The server
is an ephemeral HTTP fixture, not Agent Chat or an external endpoint.
"""
import argparse
import hashlib
import http.server
import os
import subprocess
import threading
import time

opts = argparse.ArgumentParser()
opts.add_argument("preference", nargs="?", choices=("Continue", "SilentlyContinue"), default="SilentlyContinue")
preference = opts.parse_args().preference
if os.name != "nt":
    opts.error("This preflight is for Windows PowerShell under ConPTY")
payload = b"agent-chat-neutral-transport-preflight\n" * 8192
digest = hashlib.sha256(payload).hexdigest()

class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, _format, *_args):
        pass
    def do_GET(self):
        if self.path == "/rejected":
            self.send_response(418)
            self.send_header("Content-Length", "0")
            self.end_headers()
            return
        assert self.path == "/neutral"
        self.send_response(200)
        self.send_header("Content-Type", "text/plain; charset=utf-8")
        self.send_header("Content-Length", str(len(payload)))
        self.end_headers()
        try:
            for i in range(0, len(payload), 4096):
                self.wfile.write(payload[i:i+4096])
                self.wfile.flush()
                time.sleep(0.004)
        except (BrokenPipeError, ConnectionResetError, ConnectionAbortedError):
            return

with http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler) as server:
    threading.Thread(target=server.serve_forever, daemon=True).start()
    port = server.server_address[1]
    command = f"""
$ProgressPreference = '{preference}'
$web = Invoke-WebRequest -Uri 'http://127.0.0.1:{port}/neutral' -TimeoutSec 7 -ErrorAction Stop
$bytes = [System.Text.Encoding]::UTF8.GetBytes($web.Content)
$sha = [Convert]::ToHexString([System.Security.Cryptography.SHA256]::HashData($bytes)).ToLowerInvariant()
if ($web.StatusCode -ne 200 -or $sha -ne '{digest}') {{ throw 'Neutral response was damaged' }}
[Console]::WriteLine(('preflight HTTP {{0}}, {{1}} bytes, complete SHA-256' -f $web.StatusCode,$bytes.Length))
try {{
    $null = Invoke-WebRequest -Uri 'http://127.0.0.1:{port}/rejected' -TimeoutSec 7 -ErrorAction Stop
    throw 'Expected an HTTP rejection'
}} catch {{
    if (-not $_.Exception.Response -or [int]$_.Exception.Response.StatusCode -ne 418) {{ throw }}
    [Console]::WriteLine(('preflight retained HTTP error status {{0}}' -f [int]$_.Exception.Response.StatusCode))
}}
"""
    try:
        process = subprocess.run(["pwsh", "-NoProfile", "-NonInteractive", "-Command", command], timeout=12)
        print(f"PowerShell child preference={preference} exit={process.returncode}", flush=True)
    finally:
        server.shutdown()
    raise SystemExit(process.returncode)
