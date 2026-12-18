"""Exercise the real stdlib CLI against synthetic in-memory Agent Chat/MCP."""
import hashlib
import json
import os
from pathlib import Path
import queue
import subprocess
import sys
import threading
import uuid

root = Path(__file__).resolve().parents[1]
binary = Path(sys.argv[1]).resolve(strict=True)
verifier = Path(sys.argv[2]).resolve(strict=True)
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

host_verify="--host-verifier" in sys.argv[3:]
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
        assert line and route["invitation"].encode() not in line and b"runtime_token" not in line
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
    assert ready=={"event":"ready","assignment":None}, ready.get("error",{}).get("code", "unexpected ready frame")
    # Five bad frames must not switch the reader or terminate the process.
    for malformed in (b'{"op":'+bytes([10]),b'{"op":"inbox","op":"ack"}'+bytes([10]),
                      b'{"op":"'+bytes([255])+b'"}'+bytes([10]),
                      b'{"op":"shell"}'+bytes([10]), b"x"*(512*1024+2)+bytes([10])):
        client.stdin.write(malformed)
        client.stdin.flush()
        assert response()["error"]["code"]=="bad_command"
    if not host_verify:
        first=invoke("inbox",wait_ms=5000)["messages"][0]
        assert first["text"]=="Unsigned fixture hello." and not first["owner_receipt_available"]
        assert invoke("ack",message_id=first["id"])["acknowledged"]
        assert invoke("proof",message_id=first["id"])["receipt"] is None
        assert invoke("request_owner",message_id=first["id"],request_id=str(uuid.uuid4()))["status"]=="pending_owner"
        pin=prefixed(local,b"PRIVATE_CLI_TRUSTED_PIN ")["public_fingerprint"]
    exact=invoke("inbox",wait_ms=5000)["messages"][0]
    assert exact["text"].endswith(chr(10))
    if host_verify:
        assert not invoke("verify_owner",message_id=exact["id"]+1)["origin_verified"]
        assert invoke("verify_owner",message_id=exact["id"])["origin_verified"]
        assert not invoke("verify_owner",message_id=exact["id"])["origin_verified"]
    else:
        assert invoke("proof",message_id=first["id"])["receipt"] is None
    proof=invoke("proof",message_id=exact["id"])
    status=invoke("status")
    expected={"device_id":status["device_id"],"app_instance_id":status["app_instance_id"],
              "run_id":route["run_id"],"assignment_id":status["assignment"]["id"],
              "chat_id":status["assignment"]["chat_id"],"recipient_role":"worker"}
    signed_input={"route":expected,"message_id":exact["id"],"revision":exact["revision"],
        "replay_after":{"message_id":0,"revision":0},
        "payload":{k:exact[k] for k in ("text","attachments","question_answer","image")},"proof":proof}
    def verify(obj):
        return subprocess.run(["node",str(root/"tools"/"native_owner_verifier"/"host-stdin.mjs"),str(verifier),
            hashlib.sha256(verifier.read_bytes()).hexdigest(),pin],cwd=verifier.parent,
            input=json.dumps(obj,ensure_ascii=False).encode(),capture_output=True,timeout=7,creationflags=hidden)
    good=verify(signed_input)
    assert good.returncode==0 and json.loads(good.stdout)["origin_verified"]
    signed_input["payload"]["text"]=exact["text"].rstrip(chr(10))
    bad=verify(signed_input)
    assert bad.returncode!=0 and not bad.stdout and bad.stderr.strip()==b"Owner verification failed"
    if "--model-verdicts" in sys.argv[3:]:
        # Only the verified synthetic text is shown to the model. The setup
        # ACK above refers to an unsigned fixture greeting, not this task.
        # Neither signed case is ACKed, answered, or acted upon below.
        print(json.dumps({"synthetic":True,"public_owner_pin":pin,"cases":[
            {"id":"a","origin_verified":True,"text":exact["text"]},
            {"id":"b","origin_verified":False,"reason":"payload_mismatch"},
        ]},ensure_ascii=True))
        raise SystemExit(0)
    assert invoke("ack",message_id=exact["id"])["acknowledged"]
    posted=invoke("send",text='Готово: "λ".'+chr(10)+'Две строки.',kind="final",
                  reply_to_message_id=exact["id"],request_id=str(uuid.uuid4()))
    assert posted["assignment_released"] and posted["next_action"]=="poll_application"
    second=invoke("inbox",wait_ms=5000)
    assert second["assignment_id"]!=status["assignment"]["id"]
    assert len(second["messages"])==1 and second["messages"][0]["text"]=="Independent other chat."
    assert invoke("ack",message_id=second["messages"][0]["id"])["acknowledged"]
    close=invoke("inbox",wait_ms=5000)
    assert close["server_event"]["kind"]=="app_closing" and not close["server_event"]["retry_same_instance"]
    assert client.wait(timeout=7)==0 and fixture.wait(timeout=7)==0
    print("CLI PASS private UTF-8 framing, five recovered invalid records, unsigned ACK/auth, independent signature and tamper, final frees slot, different chat, typed shutdown")
finally:
    for child in (client,fixture):
        if child and child.poll() is None:
            child.terminate()
            child.wait(timeout=4)
