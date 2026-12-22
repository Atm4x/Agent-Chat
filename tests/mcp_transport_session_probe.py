#!/usr/bin/env python3
"""Loopback-only diagnostic for MCP bridge multiplexing. No Agent Chat DB.

Run: python -B tests/mcp_transport_session_probe.py --port 0
The only tool is session_probe(marker={dot_1,dot_2,a_1,a_2,b_1,b_2}).
Run three clients concurrently. A shared alias is a shared MCP session, not
proof that two runtimes, requests, credentials or conversations are identical.
"""
import argparse
import hashlib
import hmac
import json
import secrets
import sys
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer


MARKERS = ("dot_1", "dot_2", "a_1", "a_2", "b_1", "b_2")
PROTOCOLS = ("2025-11-25", "2025-06-18", "2025-03-26")
TOOL = {
    "name": "session_probe",
    "description": "Observe anonymous transport aliases only; does not request or grant any access.",
    "inputSchema": {"type": "object", "properties": {"marker": {"type": "string", "enum": MARKERS}},
                    "required": ["marker"], "additionalProperties": False},
    "annotations": {"readOnlyHint": True, "destructiveHint": False,
                    "idempotentHint": True, "openWorldHint": False},
}
STEERING_MARKERS = ("steer_dot", "steer_sol")
STEERING_TOOL = {
    **TOOL,
    "name": "steering_probe",
    "description": "Read-only SSE diagnostic; emits a synthetic marker before an unrelated final marker.",
    "inputSchema": {"type": "object", "properties": {"marker": {"type": "string", "enum": STEERING_MARKERS}},
                    "required": ["marker"], "additionalProperties": False},
}


class ProbeServer(ThreadingHTTPServer):
    def __init__(self, port, delay, streaming=False):
        super().__init__(("127.0.0.1", port), Handler)
        self.salt = secrets.token_bytes(32)
        self.delay = delay
        self.streaming = streaming
        self.sessions = set()
        self.count = 0
        self.lock = threading.Lock()

    def alias(self, header):
        return hmac.new(self.salt, header.encode("ascii"), hashlib.sha256).hexdigest()[:16]

    def handle_error(self, _request, _client_address):
        # No exceptions, request data, ports or headers are printed.
        return


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def setup(self):
        super().setup()
        self.connection.settimeout(8)
        self.connection_alias = secrets.token_hex(8)

    def log_message(self, _format, *_args):
        return

    def answer(self, status, value=None, session=None):
        body = b"" if value is None else json.dumps(value, separators=(",", ":")).encode()
        self.send_response(status)
        if body:
            self.send_header("Content-Type", "application/json")
        if session is not None:
            self.send_header("Mcp-Session-Id", session)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        if body:
            self.wfile.write(body)

    def valid_endpoint(self):
        hosts = {f"{host}:{self.server.server_port}" for host in ("127.0.0.1", "localhost")}
        return self.path == "/mcp" and self.headers.get("Host") in hosts and "Origin" not in self.headers

    def do_GET(self):
        self.answer(405 if self.valid_endpoint() else 403)

    def do_DELETE(self):
        if not self.valid_endpoint():
            return self.answer(403)
        alias = self.session_alias()
        with self.server.lock:
            self.server.sessions.discard(alias)
        self.answer(204)

    def session_alias(self):
        header = self.headers.get("Mcp-Session-Id")
        if header is None or len(header) != 48 or any(c not in "0123456789abcdef" for c in header):
            return None
        return self.server.alias(header)

    def stream_probe(self, ref, marker, meta):
        accepted = self.headers.get("Accept", "")
        if "text/event-stream" not in accepted:
            with self.server.lock:
                print(json.dumps({"marker":marker,"event":"no_sse_accept"}),flush=True)
            return self.answer(406)
        token = meta.get("progressToken") if isinstance(meta,dict) else None
        progress = type(token) in (str,int)
        notice = (
            {"method":"notifications/progress","params":{"progressToken":token,"progress":1,"total":2,
                                                           "message":f"EARLY_{marker}"}}
            if progress else
            {"method":"notifications/message","params":{"level":"notice","logger":"steering_probe",
                                                          "data":f"EARLY_{marker}"}}
        )
        self.send_response(200)
        self.send_header("Content-Type","text/event-stream")
        self.send_header("Cache-Control","no-cache")
        self.send_header("Connection","close")
        self.end_headers()
        self.close_connection = True
        def send(event, body):
            wire = json.dumps({"jsonrpc":"2.0",**body},separators=(",",":")).encode()
            self.wfile.write(b"event: message\ndata: "+wire+b"\n\n")
            self.wfile.flush()
            with self.server.lock:
                print(json.dumps({"marker":marker,"event":event,"unix_ms":time.time_ns()//1_000_000,
                                  "progress_token_present":progress}),flush=True)
        time.sleep(.2)
        send("notification_flushed",notice)
        time.sleep(2.6)
        send("result_flushed",{"id":ref,"result":{"content":[{"type":"text","text":f"FINAL_{marker}"}]}})

    def do_POST(self):
        if not self.valid_endpoint():
            return self.answer(403)
        try:
            length = int(self.headers.get("Content-Length", "0"))
            if not 0 < length <= 8192:
                self.close_connection = True
                return self.answer(413)
            message = json.loads(self.rfile.read(length))
            if not isinstance(message, dict) or message.get("jsonrpc") != "2.0":
                return self.answer(400)
        except (ValueError, UnicodeError, OSError):
            return self.answer(400)
        ref = message.get("id")
        method = message.get("method")
        params = message.get("params")
        params = params if isinstance(params, dict) else {}

        def result(payload, session=None):
            self.answer(200, {"jsonrpc": "2.0", "id": ref, "result": payload}, session)

        def error(code, text):
            self.answer(200, {"jsonrpc": "2.0", "id": ref, "error": {"code": code, "message": text}})

        if method == "server/discover":
            # This fixture measures the same handshake-era path as the current
            # Agent Chat RMCP listener, not a purported stateless session.
            return error(-32601, "Use legacy MCP initialize for this probe")
        if method == "initialize":
            version = params.get("protocolVersion")
            session = secrets.token_hex(24)
            with self.server.lock:
                if len(self.server.sessions) >= 16:
                    return self.answer(429)
                self.server.sessions.add(self.server.alias(session))
            capabilities = {"tools": {}, **({"logging":{}} if self.server.streaming else {})}
            return result({"protocolVersion": version if version in PROTOCOLS else PROTOCOLS[0],
                           "capabilities": capabilities,
                           "serverInfo": {"name": "ac-transport-probe", "version": "1"}}, session)
        session_alias = self.session_alias()
        with self.server.lock:
            valid = session_alias in self.server.sessions
        if not valid:
            return self.answer(404)
        if method == "notifications/initialized":
            return self.answer(202)
        if method == "ping":
            return result({})
        if method == "logging/setLevel" and self.server.streaming:
            return result({})
        if method == "tools/list":
            return result({"tools": [TOOL,STEERING_TOOL] if self.server.streaming else [TOOL]})
        streaming = self.server.streaming and params.get("name")==STEERING_TOOL["name"]
        if method != "tools/call" or not (params.get("name") == TOOL["name"] or streaming):
            return error(-32601, "Only the read-only transport probe is available")
        args = params.get("arguments")
        if not isinstance(args, dict) or set(args) != {"marker"} or args["marker"] not in (STEERING_MARKERS if streaming else MARKERS):
            return error(-32602, "Use one of the designated synthetic markers")
        with self.server.lock:
            if self.server.count >= 24:
                return self.answer(429)
            self.server.count += 1
        if streaming:
            return self.stream_probe(ref,args["marker"],params.get("_meta"))
        start = time.monotonic_ns() // 1_000_000
        time.sleep(self.server.delay)
        row = {
            "marker": args["marker"], "session_alias": session_alias, "tcp_alias": self.connection_alias,
            "start_ms": start, "end_ms": time.monotonic_ns() // 1_000_000,
        }
        with self.server.lock:
            print(json.dumps(row, separators=(",", ":")), flush=True)
        result({"content": [{"type": "text", "text": "Probe recorded"}]})


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", type=int, default=0)
    parser.add_argument("--delay-ms", type=int, choices=range(200, 2001), default=1600, metavar="200..2000")
    parser.add_argument("--steering-sse", action="store_true",help="also expose the read-only streaming diagnostic")
    args = parser.parse_args()
    with ProbeServer(args.port, args.delay_ms / 1000, args.steering_sse) as server:
        print(json.dumps({"endpoint": f"http://127.0.0.1:{server.server_port}/mcp"}), flush=True)
        try:
            server.serve_forever()
        except KeyboardInterrupt:
            return 0


if __name__ == "__main__":
    sys.exit(main())
