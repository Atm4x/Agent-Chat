"""Smoke native Agent Chat's loopback MCP. Use an isolated demo, never a real chat.

Run with AGENT_CHAT_URL=http://127.0.0.1:<port>/mcp. If --managed is used,
pipe a demo launch handoff JSON to stdin. Tokens are neither displayed nor saved.
"""
import json
import os
import sys
import urllib.parse
import uuid

import http_acceptance as mcp


def ok(result):
    assert not result.get("isError"), result.get("content", [{}])[0].get("text", "MCP error")
    return result["structuredContent"]


def main():
    url = urllib.parse.urlparse(mcp.BASE)
    assert url.scheme == "http" and url.hostname == "127.0.0.1" and url.path == "/mcp"
    fix = mcp.Client()
    names = {t["name"] for t in fix.rpc("tools/list", {})["tools"]}
    assert {"managed_ack_launch", "managed_connect", "managed_update_stop",
            "managed_read_inbox", "connect_agent", "read_inbox"}.issubset(names)
    assert "managed" in ok(fix.call("read_chat_skill", section="managed_pool"))["skill"].lower()
    alias = "legacy-smoke-" + uuid.uuid4().hex[:8]
    c = fix.connect(alias, "Local HTTP smoke")
    assert "session_token" in c
    rid = uuid.uuid4().hex
    mid = ok(fix.tool("send_message", text="Legacy native smoke fixture", request_id=rid))
    assert mid == ok(fix.tool("send_message", text="Legacy native smoke fixture", request_id=rid))
    assert ok(fix.tool("read_inbox"))["messages"] == []
    assert ok(fix.tool("disconnect_agent"))["disconnected"]
    assert fix.tool("read_inbox").get("isError")
    c2 = fix.connect(alias, "Local HTTP smoke", c["resume_token"])
    assert c2["session_token"] != c["session_token"]
    assert ok(fix.tool("disconnect_agent"))["disconnected"]
    print("PASS native legacy MCP: catalog, connect, send, retry, inbox, disconnect, resume", flush=True)

    if "--controller" in sys.argv:
        setup = json.load(sys.stdin)["setup_invitation"]
        paired = ok(fix.call("managed_pair_controller", setup_invitation=setup))
        private = {"controller_token": paired["controller_token"]}
        assert paired["leader_optional"] and len(paired["models"]) == 2
        assert fix.call("managed_pair_controller", setup_invitation=setup).get("isError")
        assert "Leader" in ok(fix.call("read_chat_skill", section="leader"))["skill"]
        feed = ok(fix.call("managed_control_events", **private, after_seq=0, wait_ms=0))
        assert any(e["role"] == "leader" and e["state"] == "confirmed" and e["is_current"] for e in feed["events"])
        assert any(e["kind"] == "launch" and e["state"] == "pending" and e["is_current"] for e in feed["events"])
        cursor = feed["next_after_seq"]
        quiet = ok(fix.call("managed_control_events", **private, after_seq=cursor, wait_ms=250))
        assert quiet == {"events": [], "next_after_seq": cursor, "timed_out": True}
        assert fix.call("managed_choose_leader", **private, request_id=str(uuid.uuid4()), model="gpt-6.3-astra").get("isError")
        print("PASS native control MCP: private pairing, current receipts, bounded poll/resume and one optional Leader", flush=True)
        return
    if "--managed" not in sys.argv:
        return
    invitation = json.load(sys.stdin)
    bridge = {"run_id": invitation["run_id"], "invitation": invitation["invitation"]}
    assert fix.call("managed_connect", **bridge).get("isError")
    accepted = ok(fix.call("managed_ack_launch", **bridge, accept=True))
    assert accepted == {"host_started": False, "phase": "accepted"}
    ready = ok(fix.call("managed_connect", **bridge))
    assert fix.call("managed_connect", **bridge).get("isError")
    runtime = {"run_id": ready["run_id"], "runtime_token": ready["runtime_token"]}
    state = ok(fix.call("managed_status", **runtime))
    assignment = state["assignment"]
    assert assignment and ready["assignment"]["id"] == assignment["id"]
    route = dict(runtime, assignment_id=assignment["id"])
    assert ok(fix.call("managed_read_inbox", **route))["messages"] == []
    assert fix.call("managed_control_events", **runtime, after_seq=0).get("isError")
    assert fix.call("managed_finish_task", **route, message_id=1).get("isError")
    assert fix.call("managed_read_project_file", **route, path="README.md", request_id="no-grant").get("isError")
    sent = ok(fix.call("managed_send_message", **route, text="Native loopback MCP smoke test; no model was started.", request_id="native-http"))
    same = ok(fix.call("managed_send_message", **route, text="Native loopback MCP smoke test; no model was started.", request_id="native-http"))
    assert sent == same
    assert fix.call("managed_send_message", **dict(runtime, assignment_id=str(uuid.uuid4())), text="Wrong assignment", request_id="stale").get("isError")
    assert fix.call("send_message", agent_id=assignment["chat_id"], session_token=ready["runtime_token"],
                    text="Wrong protocol", request_id="wrong-protocol").get("isError")
    print("PASS native managed MCP: owner handoff -> accepted -> connected -> isolated assignment, response dedup and scope", flush=True)


if __name__ == "__main__":
    main()

