"""Local-only interactive MCP smoke client for the explicit debug harness.

Usage: python -u tests/harness_client.py target/harness-smoke/<uuid>/<route>.handoff.json
One JSON command per stdin line; first output is token-free route state.
Credentials remain in this process, never in stdout, chat, logs or command arguments.
"""
import json
import pathlib
import re
import sys
import time
import urllib.parse
import uuid

import http_acceptance as mcp
from pathlib import Path as ClientPath
import sys as client_sys

client_sys.path.insert(0, str(ClientPath(__file__).resolve().parents[1] / "tools"))
from agent_chat_worker import assignment_id, connect_runtime, poll_worker_inbox


TOOLS = {
    "status": "managed_status",
    "inbox": "managed_read_inbox",
    "wait_leader": "managed_wait_leader",
    "ack": "managed_ack_message",
    "history": "managed_read_conversation",
    "send": "managed_send_message",
    "attachment": "managed_read_markdown_attachment",
    "activity": "managed_report_activity",
    "read": "managed_read_project_file",
    "read_file": "managed_read_file",
    "exec": "managed_exec",
    "wait": "managed_wait",
    "patch": "managed_request_patch",
    "request_owner": "managed_request_owner_authorization",
    "result": "managed_project_operation_result",
    "finish": "managed_finish_task",
    "disconnect":"managed_disconnect",
    "project_context":"managed_get_project_context",
    "propose": "managed_propose_allocation",
}
SAFE_RECONNECT = {"wait_leader", "history", "attachment", "result"}


def emit(value):
    print(json.dumps(value, ensure_ascii=True), flush=True)


def valid_endpoint(raw):
    url = urllib.parse.urlsplit(raw)
    return (url.scheme, url.hostname, url.path) == ("http", "127.0.0.1", "/mcp") and (
        url.port is not None and not url.username and not url.password and not url.query and not url.fragment)


def scrub(value):
    if isinstance(value, dict):
        return {k: scrub(v) for k, v in value.items()
                if k not in {"invitation", "runtime_token", "controller_token", "setup_invitation"}}
    if isinstance(value, list):
        return [scrub(x) for x in value]
    return value


def invoke(result):
    if result.get("isError"):
        # Never log untrusted error payloads from other apps or credential guesses.
        return {"error": str(result.get("content", [{}])[0].get("text", "Request refused"))[:450]}
    return scrub(result.get("structuredContent", {}))


def main():
    if len(sys.argv) != 2:
        raise ValueError("Provide the approved debug harness route file")
    parent = (pathlib.Path.cwd() / "target" / "harness-smoke").resolve()
    file = pathlib.Path(sys.argv[1]).resolve(strict=True)
    if file.parent.parent != parent or file.name not in {
        "leader.handoff.json", "worker.handoff.json", "audit.handoff.json", "controller.private.json", "ready.json"
    }:
        raise ValueError("Only this checkout's explicit harness route files are accepted")
    handoff = json.loads(file.read_text(encoding="utf-8"))
    accept_role = None   # Older explicit demo profiles may have a pre-accepted route.
    if file.name == "ready.json":
        public=handoff
        if public.get("bootstrap_protocol") == "accept_role_v1":
            accept_role = "worker"
        locator=public.get("bootstrap_locator","")
        prefix=r"\\.\pipe\agent-chat-smoke-"
        if public.get("bootstrap_transport")!="windows_local_owner_pipe" or not re.fullmatch(re.escape(prefix)+r"[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}",locator):
            raise ValueError("This fixture does not export private IPC")
        with open(locator,"r+b",buffering=0) as pipe:
            line=bytearray()
            while len(line)<8192:
                byte=pipe.read(1)
                if not byte or byte==b"\n":
                    break
                line.extend(byte)
            handoff=json.loads(line)
            if set(handoff)!={"url","run_id","invitation"} or handoff["url"]!=public["url"]:
                raise ValueError("Private IPC did not identify this fixture")
            pipe.write(b"+")
            line[:] = b"\x00"*len(line)
        handoff["route"]="worker"
    if not valid_endpoint(handoff["url"]):
        raise ValueError("Expected the isolated loopback MCP endpoint")
    mcp.BASE = handoff["url"]
    client = mcp.Client()
    if file.name == "controller.private.json":
        private = {"controller_token": handoff["controller_token"]}
        emit({"ready": "controller-read-only"})
        for line in sys.stdin:
            try:
                cmd = json.loads(line)
                if cmd.pop("op", None) == "quit":
                    return
                emit(invoke(client.call("managed_read_leader_advice", **private,
                                        after_seq=int(cmd.get("after_seq", 0)))))
            except Exception:
                emit({"error": "Invalid/prohibited local controller command"})
        return

    credential, auth, aid = connect_runtime(
        client.call, handoff["run_id"], handoff["invitation"], accept_role=accept_role)
    managed_verifier = None
    emit({"ready": handoff["route"], **scrub(credential)})
    for line in sys.stdin:
        try:
            cmd = json.loads(line)
            op = cmd.pop("op")
            if op == "quit":
                return
            if op == "assert_wrong_assignment":
                candidate = cmd.get("assignment_id", str(uuid.uuid4()))
                if candidate == aid:
                    raise ValueError("Expected a distinct assignment")
                result = client.call("managed_read_conversation", **auth, assignment_id=candidate, limit=1)
                emit({"cross_assignment_rejected": result.get("isError", False)})
                continue
            if op == "verify_owner":
                from verify_owner_messages import VerifiedManagedOwner
                if not {"message_id","text"}.issubset(cmd) or set(cmd)-{"message_id","text","trusted_fingerprint"} or not aid:
                    raise ValueError("An exact enrolled fixture message is required")
                if managed_verifier is None:
                    ready = json.loads(file.with_name("ready.json").read_text(encoding="utf-8"))
                    if ready.get("models_started"):
                        raise ValueError("This utility only accepts the isolated local bootstrap")
                    synthetic = ready.get("fixture_identity")
                    pin = ready["fixture_owner_fingerprint"] if synthetic else cmd.get("trusted_fingerprint")
                    if not pin:
                        raise ValueError("Obtain the public owner fingerprint from the owner via the controlling Dot, not this MCP")
                    route = invoke(client.call("managed_status", **auth))
                    managed_verifier = VerifiedManagedOwner(
                        pinned_fingerprint=pin,
                        device_id=route["device_id"], app_instance_id=route["app_instance_id"],
                        run_id=auth["run_id"], assignment_id=aid,
                        chat_id=route["assignment"]["chat_id"], recipient_role=route["role"],
                    )
                bundle = invoke(client.call("managed_verify_owner_message", **auth,
                                            assignment_id=aid, message_id=cmd["message_id"]))
                verified = managed_verifier.verify_message(cmd["message_id"],cmd["text"].encode(),bundle)
                emit({"verified":True, "current_owner_message":bundle["current_owner_message"],
                      "message_id":verified["message_id"], "revision":verified["revision"],
                      "fixture_owner":bool(managed_verifier.fingerprint==json.loads(file.with_name("ready.json").read_text(encoding="utf-8")).get("fixture_owner_fingerprint"))})
                continue
            if set(cmd) & {"runtime_token", "invitation", "controller_token", "run_id", "assignment_id"}:
                raise ValueError("Do not supply credentials in commands")
            if op in {"patch", "read", "read_file", "exec", "send", "propose", "request_owner"}:
                cmd.setdefault("request_id", str(uuid.uuid4()))
            scope = dict(auth, **({"assignment_id":aid} if aid and op!="status" else {}))
            # A status read may get one backed-off transport attempt. Do not
            # retry an entire inbox handoff (it already does one status check).
            delays = [0, 0.35] if op == "status" else ([0, 0.35, 1, 2] if op in SAFE_RECONNECT else [0])
            for i, delay in enumerate(delays):
                try:
                    if delay:
                        time.sleep(delay)
                        client=mcp.Client()
                    if op == "inbox":
                        aid, payload = poll_worker_inbox(client.call, auth, aid, **cmd)
                        payload = scrub(payload)
                    else:
                        payload = invoke(client.call(TOOLS[op], **scope, **cmd))
                    break
                except (OSError, RuntimeError):
                    if i + 1 == len(delays):
                        raise
            if op == "status" and "error" not in payload:
                aid = assignment_id(payload)
            emit(payload)
            event=payload.get("server_event",{})
            if event.get("kind")=="app_closing" and event.get("retry_same_instance") is False:
                return
            if op=="disconnect" and payload.get("local_session")=="disconnected":
                return
        except Exception:
            emit({"error":"Rejected or transport interrupted; inspect scoped status, never blindly retry a side effect"})


if __name__ == "__main__":
    try:
        main()
    except Exception as error:
        # Startup failures must not leak the supplied URL contents, credential, or raw HTTP frames.
        emit({"error": "Local harness startup did not complete", "type": type(error).__name__})
        sys.exit(1)
