"""Exercise the real stdlib CLI against synthetic in-memory Agent Chat/MCP."""
import hashlib
import json
import os
from pathlib import Path
import queue
import re
import subprocess
import sys
import threading
import uuid

root = Path(__file__).resolve().parents[1]
binary = Path(sys.argv[1]).resolve(strict=True)
verifier = Path(sys.argv[2]).resolve(strict=True)
name=re.fullmatch(r"agent_chat-([0-9a-f]{16})(?:\.exe)?",binary.name)
test_location=(binary.parent.name=="deps" or (name and
    binary.parts[-5:-1]==("build","agent-chat",name[1],"out")))
if name is None or not test_location:
    raise SystemExit("Pass the Rust test harness built by cargo test, never the application EXE")
if not binary.is_relative_to(root / "target") or not verifier.is_relative_to(root / "target"):
    raise SystemExit("Expected trusted binaries from this checkout's target directory")
hidden = getattr(subprocess, "CREATE_NO_WINDOW", 0)

def start(argv, **opts):
    return subprocess.Popen(argv, cwd=root, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                            creationflags=hidden, **opts)

def reader(handle):
    output=queue.Queue()
    def pump():
        for line in handle.stdout:
            output.put(line)
        output.put(None)
    threading.Thread(target=pump,daemon=True).start()
    return output

def prefixed(output,prefix):
    while line:=output.get(timeout=15):
        if line.startswith(prefix):
            return json.loads(line[len(prefix):])
    raise AssertionError("Private fixture did not produce expected marker")

host_verify=True
fixture=start([str(binary),"mcp::managed::lifecycle_http_tests::private_local_worker_cli_fixture",
               "--exact","--ignored","--nocapture"],env=dict(os.environ,AGENT_CHAT_PRIVATE_CLI_FIXTURE="1",AGENT_CHAT_FIXTURE_HOST_VERIFIER="1" if host_verify else "0"))
client=None
secret_write=None
try:
    local=reader(fixture)
    if host_verify:
        pin=prefixed(local,b"PRIVATE_CLI_TRUSTED_PIN ")["public_fingerprint"]
    route=prefixed(local,b"PRIVATE_CLI_ROUTE ")
    argv=[sys.executable,"-B",str(root/"tools"/"agent_chat_worker.py")]
    if host_verify:
        argv+=["--owner-verifier",str(verifier),hashlib.sha256(verifier.read_bytes()).hexdigest(),pin]
    if "--split-pipe" in sys.argv[3:]:
        read_fd,write_fd=os.pipe()
        try:
            if os.name=="nt":
                import msvcrt
                parent_handle=msvcrt.get_osfhandle(read_fd)
                os.set_handle_inheritable(parent_handle,True)
                startup=subprocess.STARTUPINFO(lpAttributeList={"handle_list":[parent_handle]})
                client=start(argv+["--handoff-pipe",str(parent_handle)],stdin=subprocess.PIPE,
                             startupinfo=startup,close_fds=True)
            else:
                client=start(argv+["--handoff-pipe",str(read_fd)],stdin=subprocess.PIPE,pass_fds=(read_fd,))
        finally:
            os.close(read_fd)
        secret_write=os.fdopen(write_fd,"wb")
    else:
        client=start(argv+["--private-stdin"],stdin=subprocess.PIPE)
    output=reader(client)
    def send(packet):
        client.stdin.write((json.dumps(packet,ensure_ascii=False)+chr(10)).encode())
        client.stdin.flush()
    def response():
        line=output.get(timeout=15)
        assert line and b"runtime_token" not in line and b"agent_credential" not in line
        return json.loads(line)
    def invoke(op,**fields):
        send(dict(op=op,**fields))
        packet=response()
        assert packet.get("op")==op and "result" in packet, (op,packet.get("error",{}).get("code"))
        return packet["result"]
    if secret_write:
        with secret_write:
            secret_write.write((json.dumps(route)+chr(10)).encode())
    else:
        send(route)
    ready=response()
    assert ready.get("event")=="ready", ready.get("error",{}).get("code", "unexpected ready frame")
    # Five bad frames must not switch the reader or terminate the process.
    for malformed in (b'{"op":'+bytes([10]),b'{"op":"inbox","op":"ack"}'+bytes([10]),
                      b'{"op":"'+bytes([255])+b'"}'+bytes([10]),
                      b'{"op":"shell"}'+bytes([10]), b"x"*(512*1024+2)+bytes([10])):
        client.stdin.write(malformed)
        client.stdin.flush()
        assert response()["error"]["code"]=="bad_command"
    page = ready if ready.get("messages") else invoke("inbox",wait_ms=5000)
    exact=page["messages"][0]
    assert exact["text"].endswith(chr(10))
    assert not invoke("verify_owner",message_id=exact["id"]+1000000)["origin_verified"]
    verdict=invoke("verify_owner",message_id=exact["id"])
    assert verdict["origin_verified"],(verdict.get("reason","no_verdict"),verdict.get("dependency"))
    received=verdict["steering_inbox"]["messages"]
    assert len(received)==1 and received[0]["text"]=="Signed sidecar followup."
    next_item=received[0]
    # No extra inbox call: host received this exact signed item from the verifier response.
    assert invoke("verify_owner",message_id=next_item["id"])["origin_verified"]
    assert not invoke("verify_owner",message_id=exact["id"])["origin_verified"]
    status=invoke("status")
    assert "steering_inbox" not in status
    posted=invoke("send",jsx="<Document><Text text="+json.dumps('Готово: "λ".'+chr(10)+'Две строки.',ensure_ascii=False)+"/></Document>",kind="final",
                  reply_to={"message_id":exact["id"],"revision":exact["revision"]},finish_through_message_id=next_item["id"],request_id=str(uuid.uuid4()))
    assert posted["assignment_released"] and posted["next_action"]=="poll_application"
    second=invoke("inbox",wait_ms=5000)
    assert second["assignment_id"]!=status["assignment"]["id"]
    assert len(second["messages"])==1 and second["messages"][0]["text"]=="Independent other chat."
    item=second["messages"][0]
    if item.get("signature_present") is False:
        params={"message_id":item["id"],"expected_revision":item["revision"] or 0}
        assert invoke("report_signature_check",**params,signature_state="checking")["reported"]
        assert invoke("report_signature_check",**params,signature_state="unsigned")["acknowledged"]
    else:
        assert invoke("verify_owner",message_id=item["id"])["origin_verified"]
    close=invoke("inbox",wait_ms=5000)
    assert close["server_event"]["kind"]=="app_closing" and not close["server_event"]["retry_same_instance"]
    assert client.wait(timeout=7)==0 and fixture.wait(timeout=7)==0
    print("CLI PASS private UTF-8 framing, five recovered invalid records, independent private signatures and piggybacked followup acceptance, final frees slot, different chat, typed shutdown")
finally:
    for child in (client,fixture):
        if child and child.poll() is None:
            child.terminate()
            child.wait(timeout=4)
