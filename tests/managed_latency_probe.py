"""Isolated Windows/MCP transport benchmark; never use on a production endpoint.

Provide a native cargo *test* executable. A synthetic local route is exchanged
only via a private child pipe. Stdout carries timing data (no credentials).
"""
import argparse
import json
import os
import pathlib
import re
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
    binary=opts.test_binary.resolve(strict=True)
    root=pathlib.Path(__file__).resolve().parents[1]
    name=re.fullmatch(r"agent_chat-([0-9a-f]{16})(?:\.exe)?",binary.name)
    if not name or not binary.is_relative_to(root/"target") or (
            binary.parent.name!="deps" and binary.parts[-5:-1]!=("build","agent-chat",name[1],"out")):
        raise ValueError("Pass the Rust test harness, never the application EXE")
    child = subprocess.Popen([str(binary),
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
        client = mcp.Client(fixture_session=route.get("session"),fixture_protocol=route.get("protocol","2025-11-25"))
        calls = []
        def call(name, **kwargs):
            calls.append(name)
            return client.call(name, **kwargs)
        if opts.bootstrap_route == "lost":
            def lose_connect_reply(name, **kwargs):
                packet = call(name, **kwargs)
                assert packet.get("structuredContent", {}).get("run_id"), "server did not commit"
                raise ConnectionResetError("synthetic transport loss after authentication")
            try:
                connect_runtime(lose_connect_reply,accept_role=route["role"],model=route.get("model"),agent_name=route.get("agent_name"),slot_id=route.get("slot_id"))
            except ConnectOutcomeUnknown:
                assert calls == ["managed_connect"], "agent authentication was replayed"
            else:
                raise RuntimeError("The lost connect outcome was treated as successful")
            assert "LOST_CONNECT_COMMITTED" in child.stdout.read()
            child.wait(timeout=10)
            assert child.returncode == 0
            print("BOOTSTRAP_LOST PASS one actual consume, unknown at the client, no retry/poll", flush=True)
            return
        if opts.bootstrap_route == "connected":
            auth = {"run_id": route["run_id"]}
            aid = None
            aid,page=poll_worker_inbox(call,auth,aid,wait_ms=opts.mcp_wait_ms)
        else:
            connect_args=dict(accept_role=route["role"],model=route.get("model"),agent_name=route.get("agent_name"),slot_id=route.get("slot_id"),agent_ref=route.get("agent_ref"),wait_ms=opts.mcp_wait_ms)
            page, auth, aid = connect_runtime(call,**connect_args)
            if not page.get("messages"):
                aid,page=poll_worker_inbox(call,auth,aid,wait_ms=opts.mcp_wait_ms)
        received = now_ms()
        if opts.bootstrap_route == "connected":
            assert calls==["managed_read_inbox"]
        else:
            assert calls in (["managed_connect"],["managed_connect","managed_read_inbox"])
        assert aid and page["assignment_id"] == aid
        inbox = page["messages"]
        sent = read_prefixed(child, "LATENCY_SENT ")
        assert len(inbox) == 1 and inbox[0]["id"] == sent["message_id"]
        assert inbox[0]["text"] == "Synthetic latency probe."
        flushed = now_ms()
        print("LATENCY_RESULT " + json.dumps(dict(sent, mcp_response_ms=received,
            flushed_ms=flushed, hold_ms=opts.keep_open_ms, mcp_wait_ms=opts.mcp_wait_ms,
            bootstrap_route=opts.bootstrap_route, first_poll_calls=calls)), flush=True)
        exact=dict(message_id=inbox[0]["id"],expected_revision=inbox[0]["revision"] or 0)
        client.call("managed_report_signature_check",**exact,signature_state="checking")
        assert inbox[0]["signature_present"] is False
        verdict=client.call("managed_report_signature_check",**exact,signature_state="unsigned")
        assert verdict["structuredContent"]["acknowledged"] is True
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
