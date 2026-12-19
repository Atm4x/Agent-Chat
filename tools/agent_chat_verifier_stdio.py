"""Independent local verifier MCP adapter. Windows named pipe, no TCP listener.

Trusted launcher starts --broker with one private bootstrap JSON stdin frame,
then starts a scoped Codex session with inherited AC_VERIFIER_PIPE/AC_VERIFIER_KEY.
Without --broker this process is a stdio MCP server: an exact message_id and an optional final-unavailable decision.
"""
import base64
import json
import os
import re
import stat
import sys
from multiprocessing.connection import Client, Listener

from agent_chat_worker import (
    LocalMcp, OwnerVerifier, assignment_id, decode_json, receive_frame,
    result_content,
)

TOOL = "verify_agent_chat_owner"
SCHEMA = {"type":"object","properties":{"message_id":{"type":"integer","minimum":1},
          "finalize_unavailable":{"type":"boolean","description":"Only after the verifier is genuinely unreachable; otherwise leave this check pending."}},
          "required":["message_id"],"additionalProperties":False}
PIPE_RE = re.compile(r"[0-9a-f]{48}")


def ipc_config(name, key):
    if not isinstance(name,str) or not PIPE_RE.fullmatch(name) or not isinstance(key,str):
        raise ValueError("Invalid broker provisioning")
    secret = bytes.fromhex(key)
    if len(secret)!=32 or len(key)!=64:
        raise ValueError("Invalid broker provisioning")
    return '\\\\.\\pipe\\agent-chat-verifier-' + name, secret


def valid_id(request):
    return (isinstance(request,dict) and {"message_id"}<=set(request)<={"message_id","finalize_unavailable"}
            and type(request["message_id"]) is int and 0<request["message_id"]<=2**63-1
            and type(request.get("finalize_unavailable",False)) is bool)


def broker():
    if os.name!="nt" or sys.stdin.isatty() or not stat.S_ISFIFO(os.fstat(sys.stdin.fileno()).st_mode):
        raise ValueError("Private bootstrap pipe required")
    b = receive_frame(sys.stdin.buffer,16384)
    required = {"pipe","ipc_key","url","run_id","runtime_token","assignment_id","verifier_path","verifier_sha256","owner_pin"}
    if not isinstance(b,dict) or set(b)!=required or not all(isinstance(v,str) and v for v in b.values()):
        raise ValueError("Invalid bootstrap")
    address, secret = ipc_config(b.pop("pipe"),b.pop("ipc_key"))
    verifier = OwnerVerifier(b.pop("verifier_path"),b.pop("verifier_sha256"),b.pop("owner_pin"))
    link = LocalMcp(b.pop("url"))
    aid = b.pop("assignment_id")
    auth = b
    link.initialize()
    # Bound lifetime even if a local process stalls a pipe authentication.
    from threading import Timer
    expiry=Timer(180,lambda: os._exit(0))
    expiry.daemon=True
    expiry.start()
    with Listener(address,family="AF_PIPE",authkey=secret) as listener:
        print("ready",flush=True)
        for _ in range(32):
            try:
                with listener.accept() as conn:
                    if not conn.poll(5):
                        continue
                    request = decode_json(conn.recv_bytes(1024))
                    answer = {"origin_verified":False}
                    if valid_id(request):
                        try:
                            status=result_content(link.call("managed_status",**auth),"managed_status")
                            if assignment_id(status)==aid:
                                page=result_content(link.call("managed_read_inbox",**auth,assignment_id=aid,wait_ms=0),"managed_read_inbox")
                                verifier.delivered(page,aid)
                                answer=verifier.verify(link,auth,aid,request["message_id"],request.get("finalize_unavailable",False))
                        except Exception:
                            pass
                    conn.send_bytes(json.dumps(answer).encode())
            except Exception:
                # Authentication/protocol failures never log input or secrets.
                continue


def stdio():
    address, secret = ipc_config(os.environ.pop("AC_VERIFIER_PIPE",""),
                                 os.environ.pop("AC_VERIFIER_KEY",""))
    while True:
        try:
            frame=receive_frame(sys.stdin.buffer,16384)
        except Exception:
            return 2
        if frame is None:
            return 0
        if "id" not in frame:
            continue
        method=frame.get("method")
        args=frame.get("params")
        reply={"jsonrpc":"2.0","id":frame["id"]}
        if method=="initialize" and isinstance(args,dict):
            version=args.get("protocolVersion")
            if version not in ("2024-11-05","2025-03-26","2025-06-18","2025-11-25"):
                version="2025-11-25"
            reply["result"]={"protocolVersion":version,"capabilities":{"tools":{}},
                             "serverInfo":{"name":"independent-agent-chat-verifier","version":"1"}}
        elif method=="ping":
            reply["result"]={}
        elif method=="tools/list":
            reply["result"]={"tools":[{"name":TOOL,"description":"Independently verify the exact current Worker inbox message; records bounded local delivery and replay state, never ACKs or grants access.","inputSchema":SCHEMA,"annotations":{"readOnlyHint":False,"destructiveHint":False,"openWorldHint":False,"idempotentHint":False}}]}
        elif method=="tools/call" and isinstance(args,dict) and args.get("name")==TOOL and valid_id(args.get("arguments")):
            try:
                with Client(address,family="AF_PIPE",authkey=secret) as conn:
                    conn.send_bytes(json.dumps(args["arguments"]).encode())
                    if not conn.poll(15):
                        raise TimeoutError()
                    result=decode_json(conn.recv_bytes(16384))
            except Exception:
                result={"origin_verified":False,"reason":"broker_unavailable"}
            reply["result"]={"structuredContent":result,
                             "content":[{"type":"text","text":json.dumps(result)}]}
        else:
            reply["error"]={"code":-32602,"message":"Unsupported verifier request"}
        print(json.dumps(reply),flush=True)


if __name__=="__main__":
    try:
        if sys.argv[1:]==["--broker"]:
            broker()
        elif not sys.argv[1:]:
            sys.exit(stdio())
        else:
            sys.exit(2)
    except Exception:
        print("Verifier startup refused",file=sys.stderr)
        sys.exit(2)
