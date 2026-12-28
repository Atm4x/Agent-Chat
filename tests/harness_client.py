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
import urllib.error
import uuid

import http_acceptance as mcp
from pathlib import Path as ClientPath
import sys as client_sys

client_sys.path.insert(0, str(ClientPath(__file__).resolve().parents[1] / "tools"))
from agent_chat_worker import assignment_id, connect_runtime, poll_worker_inbox, handoff_connect_args, ConnectOutcomeUnknown, status_confirms_no_binding, steering_inbox, status_delivery


TOOLS = {
    "status": "managed_status",
    "inbox": "managed_read_inbox",
    "wait_leader": "managed_wait_leader",
    "report_signature_check": "managed_report_signature_check",
    "history": "managed_read_history",
    "send": "managed_send_message",
    "activity": "managed_report_activity",
    "read_file": "managed_read_file",
    "exec": "managed_exec",
    "wait": "managed_wait",
    "patch": "managed_apply_patch",
    "request_owner": "managed_request_owner_authorization",
    "result": "managed_get_operation",
    "disconnect":"managed_disconnect",
    "project_context":"managed_get_project_context",
    "propose": "managed_propose_allocation",
}


def emit(value):
    print(json.dumps(value, ensure_ascii=True), flush=True)


def valid_endpoint(raw):
    url = urllib.parse.urlsplit(raw)
    return (url.scheme, url.hostname, url.path) == ("http", "127.0.0.1", "/mcp") and (
        url.port is not None and not url.username and not url.password and not url.query and not url.fragment)


def scrub(value):
    if isinstance(value, dict):
        return {k: scrub(v) for k, v in value.items()
                if k not in {"agent_credential", "invitation", "runtime_token", "controller_token", "setup_invitation"}}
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
    if file.name == "ready.json":
        public=handoff
        if public.get("bootstrap_protocol") != "accept_role_v2":
            raise ValueError("This fixture does not export a typed role")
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
            if handoff["role"]!="worker" or handoff["url"]!=public["url"] or not handoff_connect_args(handoff):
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

    args=handoff_connect_args({k:v for k,v in handoff.items() if k!="route"})
    initial, auth, aid = connect_runtime(client.call,**args)
    if initial.get("state")=="declined":
        emit({"recovery_declined":handoff["route"],**scrub(initial)})
        return
    leader=handoff["role"]=="leader"
    leader_pending=(client.session,initial["recovery_request_id"]) if leader and auth is None else None
    connect_unknown=False
    hints=dict(args,agent_ref=initial["agent_ref"],slot_id=initial.get("slot",args.get("slot_id")))
    managed_verifier = None
    delivered={m["id"]:m for m in initial.get("messages",[])}
    emit({("ready" if auth is not None else "recovery_pending"):handoff["route"],**scrub(initial)})
    def receive_sidecar(response, method):
        nonlocal aid,managed_verifier,delivered
        if method=="managed_status" and not response.get("isError"):
            old=aid
            aid,payload=status_delivery(response,aid)
            if old!=aid:
                managed_verifier=None
                delivered={}
            page=payload.get("steering_inbox")
        else:
            payload=invoke(response)
            page=steering_inbox(response,aid)
        if page:
            delivered.update({m["id"]:m for m in page["messages"]})
            payload["steering_inbox"]=page
        return scrub(payload)

    for line in sys.stdin:
        try:
            cmd = json.loads(line)
            op = cmd.pop("op")
            if op == "quit":
                return
            if op == "reenter" and not cmd:
                if connect_unknown:
                    emit({"error":"Unknown connect outcome; reconcile with owner before retrying"})
                    continue
                if leader_pending is not None:
                    session,request=leader_pending
                    if client.session!=session:
                        emit({"error":"Leader approval transport changed"});continue
                    fresh,auth,aid=connect_runtime(client.call,**args)
                    if fresh.get("recovery_request_id")!=request:
                        raise ValueError("Leader approval changed")
                    if fresh.get("state")=="declined":
                        emit(scrub(fresh));return
                    if auth is not None: leader_pending=None
                elif leader:
                    emit({"error":"Designated Leader requires separate owner-approved recovery"});continue
                else:
                    try:
                        status=client.call("managed_status")
                    except urllib.error.HTTPError as ex:
                        if ex.code!=404:
                            raise
                        client=mcp.Client()
                    else:
                        if not client.session or not status_confirms_no_binding(status):
                            emit(receive_sidecar(status,"managed_status"));continue
                    auth=aid=None
                    managed_verifier=None
                    delivered={}
                    try:
                        fresh,auth,aid=connect_runtime(client.call,**hints)
                    except ConnectOutcomeUnknown:
                        connect_unknown=True
                        raise
                    hints.update(agent_ref=fresh["agent_ref"],slot_id=fresh["slot"])
                managed_verifier=None
                delivered={m["id"]:m for m in fresh.get("messages",[])}
                emit(scrub(fresh))
                continue
            if auth is None:
                emit({"error":"Leader recovery pending; retry same transport after approval"})
                continue
            if op == "assert_wrong_assignment":
                candidate = cmd.get("assignment_id", str(uuid.uuid4()))
                if candidate == aid:
                    raise ValueError("Expected a distinct assignment")
                result = client.call("managed_read_history", assignment_id=candidate, limit=1)
                emit({"cross_assignment_rejected": result.get("isError", False)})
                continue
            if op == "verify_owner":
                from verify_owner_messages import VerifiedManagedOwner
                if not {"message_id","text"}.issubset(cmd) or set(cmd)-{"message_id","text","trusted_fingerprint"} or not aid:
                    raise ValueError("An exact delivered fixture message is required")
                if managed_verifier is None:
                    ready = json.loads(file.with_name("ready.json").read_text(encoding="utf-8"))
                    if ready.get("models_started"):
                        raise ValueError("This utility only accepts the isolated local bootstrap")
                    synthetic = ready.get("fixture_identity")
                    pin = ready["fixture_owner_fingerprint"] if synthetic else cmd.get("trusted_fingerprint")
                    if not pin:
                        raise ValueError("Obtain the public owner fingerprint from the owner via the controlling Dot, not this MCP")
                    route = receive_sidecar(client.call("managed_status"),"managed_status")
                    managed_verifier = VerifiedManagedOwner(
                        pinned_fingerprint=pin,
                        device_id=route["device_id"], app_instance_id=route["app_instance_id"],
                        run_id=auth["run_id"], assignment_id=aid,
                        chat_id=route["assignment"]["chat_id"], recipient_role=route["role"],
                    )
                item=delivered[cmd["message_id"]]
                scope=dict(message_id=cmd["message_id"],expected_revision=item["revision"] or 0)
                begin=receive_sidecar(client.call("managed_report_signature_check",**scope,signature_state="checking"),"managed_report_signature_check")
                bundle=begin["proof"]["proof"]
                verified = managed_verifier.verify_message(cmd["message_id"],cmd["text"].encode(),bundle,attachments=item["attachments"],question_answer=item.get("question_answer"),image=item.get("image"),reservation_scope=item.get("owner_reservation_scope"),expected_revision=item["revision"])
                verdict=receive_sidecar(client.call("managed_report_signature_check",**scope,signature_state="verified"),"managed_report_signature_check")
                assert verdict["acknowledged"]
                emit({"verified":True, "current_owner_message":bundle["current_owner_message"],
                      "message_id":verified["message_id"], "revision":verified["revision"],
                      **({"steering_inbox":verdict.get("steering_inbox",begin.get("steering_inbox"))} if verdict.get("steering_inbox") or begin.get("steering_inbox") else {}),
                      "fixture_owner":bool(managed_verifier.fingerprint==json.loads(file.with_name("ready.json").read_text(encoding="utf-8")).get("fixture_owner_fingerprint"))})
                continue
            if set(cmd) & {"runtime_token", "invitation", "controller_token", "run_id", "assignment_id"}:
                raise ValueError("Do not supply credentials in commands")
            if op in {"patch", "read_file", "exec", "send", "propose", "request_owner"}:
                cmd.setdefault("request_id", str(uuid.uuid4()))
            if op == "inbox":
                aid, payload = poll_worker_inbox(client.call, auth, aid, **cmd)
                delivered.update({m["id"]:m for m in payload.get("messages",[])})
                payload = scrub(payload)
            else:
                payload = receive_sidecar(client.call(TOOLS[op], **cmd),TOOLS[op])
                if op=="report_signature_check":
                    payload.pop("proof",None)
                if payload.get("assignment_released") is True:
                    aid=None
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
