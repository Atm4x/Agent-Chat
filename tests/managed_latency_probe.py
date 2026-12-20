"""Isolated Windows/MCP transport benchmark; never use on a production endpoint.

Provide a native cargo *test* executable. A synthetic credential is exchanged
only via a private child pipe. Stdout carries timing data (no credentials).
"""
import argparse
import json
import os
import pathlib
import subprocess
import sys
import time

import http_acceptance as mcp
from pathlib import Path as ClientPath
import sys as client_sys

client_sys.path.insert(0, str(ClientPath(__file__).resolve().parents[1] / "tools"))
from agent_chat_worker import ConnectOutcomeUnknown, assignment_id, connect_runtime, poll_worker_inbox, result_content


def now_ms():
    return time.time_ns() // 1_000_000


def read_prefixed(process, prefix):
    for line in process.stdout:
        if line.startswith(prefix):
            return json.loads(line[len(prefix):])
    raise RuntimeError("The synthetic latency child returned no expected marker")


def run():
    args = argparse.ArgumentParser(description=__doc__)
    args.add_argument("test_binary", type=pathlib.Path)
    args.add_argument("--keep-open-ms", type=int, default=0,
                      help="Keep this collector alive after flushing the MCP result")
    args.add_argument("--mcp-wait-ms",type=int,default=60_000)
    args.add_argument("--bootstrap-route", choices=("connected", "assigned", "available", "lost"),
                      default="connected")
    opts = args.parse_args()
    if not 3000<=opts.mcp_wait_ms<=60_000:
        raise ValueError("Invalid MCP wait")
    if not 0 <= opts.keep_open_ms <= 310_000:
        raise ValueError("Invalid benchmark hold")
    child = subprocess.Popen([str(opts.test_binary.resolve(strict=True)),
        "mcp::managed::lifecycle_http_tests::private_managed_latency_fixture",
        "--exact", "--ignored", "--nocapture"],
        stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, encoding="utf-8",
        env=dict(os.environ, AGENT_CHAT_LATENCY_PRIVATE_PIPE="1",
                 AGENT_CHAT_LATENCY_PRIVATE_ROUTE=opts.bootstrap_route),
        creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
    try:
        # The child is locally launched by this probe and binds to an ephemeral
        # loopback listener. Do not copy its output or credential to stdout.
        route = read_prefixed(child, "PRIVATE_LATENCY_ROUTE ")
        mcp.BASE = route.pop("url")
        if not mcp.BASE.startswith("http://127.0.0.1:") or not mcp.BASE.endswith("/mcp"):
            raise ValueError("Expected the private test endpoint")
        client = mcp.Client()
        calls = []
        def call(name, **kwargs):
            calls.append(name)
            return client.call(name, **kwargs)
        if opts.bootstrap_route == "lost":
            def lose_connect_reply(name, **kwargs):
                packet = call(name, **kwargs)
                assert packet.get("structuredContent", {}).get("runtime_token"), "server did not commit"
                raise ConnectionResetError("synthetic transport loss after consume")
            try:
                connect_runtime(lose_connect_reply, route["run_id"], route["invitation"])
            except ConnectOutcomeUnknown:
                assert calls == ["managed_connect"], "one-time invitation was replayed"
            else:
                raise RuntimeError("The lost connect outcome was treated as successful")
            assert "LOST_CONNECT_COMMITTED" in child.stdout.read()
            child.wait(timeout=10)
            assert child.returncode == 0
            print("BOOTSTRAP_LOST PASS one actual consume, unknown at the client, no retry/poll", flush=True)
            return
        auth = {"run_id": route["run_id"]}
        if opts.bootstrap_route == "connected":
            auth["runtime_token"] = route["runtime_token"]
            aid = route["assignment_id"]
        else:
            _, auth, aid = connect_runtime(call, route["run_id"], route["invitation"])
            assert aid is None, "fresh Worker must start without a chat"
            if opts.bootstrap_route == "assigned":
                read_prefixed(child, "PRIVATE_BOUND_READY ")
                aid = assignment_id(result_content(call("managed_status", **auth),"managed_status"))
                assert aid
        aid, page = poll_worker_inbox(call, auth, aid, wait_ms=opts.mcp_wait_ms)
        if opts.bootstrap_route == "available" and aid and not page["messages"]:
            # This fixture attaches the Worker before publishing its message.
            # The first poll returns that exact route; the second waits on it
            # without an intermediate managed_status call.
            aid, page = poll_worker_inbox(call, auth, aid, wait_ms=opts.mcp_wait_ms)
        received = now_ms()
        expected = {
            "connected": ["managed_read_inbox"],
            "assigned": ["managed_connect", "managed_status", "managed_read_inbox"],
            "available": ["managed_connect", "managed_read_inbox", "managed_read_inbox"],
        }
        assert calls == expected[opts.bootstrap_route]
        assert aid and page["assignment_id"] == aid
        inbox = page["messages"]
        sent = read_prefixed(child, "LATENCY_SENT ")
        assert len(inbox) == 1 and inbox[0]["id"] == sent["message_id"]
        assert inbox[0]["text"] == "Synthetic latency probe."
        flushed = now_ms()
        print("LATENCY_RESULT " + json.dumps(dict(sent, mcp_response_ms=received,
            flushed_ms=flushed, hold_ms=opts.keep_open_ms, mcp_wait_ms=opts.mcp_wait_ms,
            bootstrap_route=opts.bootstrap_route, first_poll_calls=calls)), flush=True)
        ack = client.call("managed_ack_message", message_id=inbox[0]["id"], assignment_id=aid, **auth)
        assert ack["structuredContent"]["acknowledged"] is True
        child.wait(timeout=10)
        assert child.returncode == 0
        if opts.keep_open_ms:
            time.sleep(opts.keep_open_ms / 1000)
    finally:
        if child.poll() is None:
            child.kill()
            child.wait(timeout=3)


if __name__ == "__main__":
    try:
        run()
    except Exception as exc:
        # Avoid echoing raw HTTP errors or child stdout, which may contain auth.
        print("LATENCY_PROBE_FAILED " + type(exc).__name__, file=sys.stderr, flush=True)
        sys.exit(1)
