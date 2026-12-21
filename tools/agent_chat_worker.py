"""Single-flight, transport-independent Agent Chat Worker inbox bootstrap.

Pass an already initialized, authorized MCP client's call(tool, **arguments).
Keep invitation/runtime credentials in the trusted host or a private process
pipe/memory. This module does not open files, log credentials, retry a
one-time connect, change host permissions, or start/stop a host.
"""


class RouteContractError(ValueError):
    """Stop and reconcile the route; do not spin or consume another invitation."""


class ConnectOutcomeUnknown(RouteContractError):
    """The one-time invitation may already be consumed. Never replay it."""


def result_content(result, name):
    if not isinstance(result, dict):
        raise RouteContractError(f"{name} returned a malformed tool result")
    payload = result.get("structuredContent")
    if result.get("isError") or not isinstance(payload, dict):
        raise RouteContractError(f"{name} did not return a usable route response")
    return payload


def assignment_id(packet):
    if "assignment" not in packet:
        raise RouteContractError("Missing assignment object or explicit null")
    assignment = packet["assignment"]
    if assignment is None:
        return None
    aid = assignment.get("id") if isinstance(assignment, dict) else None
    if not isinstance(aid, str) or not aid:
        raise RouteContractError("Invalid nested assignment.id")
    return aid


def connect_runtime(call, run_id, invitation, *, accept_role="worker"):
    if accept_role not in {None, "worker", "leader"}:
        raise RouteContractError("Use the role from the private handoff")
    consent = {} if accept_role is None else {"accept_role": accept_role}
    try:
        # Even a transport failure can arrive after the server commits connect.
        result = call("managed_connect", run_id=run_id, invitation=invitation, **consent)
    except Exception:
        raise ConnectOutcomeUnknown("Connect outcome unknown; do not replay, reconcile with Dot") from None
    packet = result_content(result, "managed_connect")
    token = packet.get("runtime_token")
    if packet.get("run_id") != run_id or not isinstance(token, str) or not token:
        raise RouteContractError("Connection did not return its exact runtime binding")
    if accept_role is not None and (
        packet.get("role") != accept_role
        or type(packet.get("slot")) is not int or not 1 <= packet["slot"] <= 6
    ):
        raise RouteContractError("Connection did not confirm the requested role and reserved slot")
    aid = assignment_id(packet)
    if accept_role == "worker" and aid is not None:
        raise RouteContractError("A fresh Worker must start free; reconcile with Dot")
    if accept_role == "leader" and aid is None:
        raise RouteContractError("A Leader must have its dedicated assignment")
    return packet, {"run_id": run_id, "runtime_token": token}, aid


def _inbox_artifact_blocks(result, page):
    """Project only typed content explicitly associated with this exact inbox page.

    The transport pipe carries data, not a second user message or permission.
    Missing/unsupported/malformed content leaves the signed envelope and its
    scoped artifact IDs available for normal handling and an explicit read.
    """
    refs = page.get("artifact_content")
    blocks = result.get("content")
    messages = page.get("messages")
    if not isinstance(refs, list) or not isinstance(blocks, list) or not isinstance(messages, list):
        return []
    delivered = {}
    for message in messages:
        if not isinstance(message, dict) or type(message.get("id")) is not int:
            continue
        artifacts = message.get("artifacts")
        if not isinstance(artifacts, list):
            continue
        revision = message.get("revision")
        if revision is not None and type(revision) is not int:
            continue
        for artifact in artifacts:
            if isinstance(artifact, dict) and isinstance(artifact.get("id"), str):
                delivered[(message["id"], revision, artifact["id"])] = None

    candidates = []
    binding_count = {}
    index_count = {}
    for ref in refs:
        if not isinstance(ref, dict):
            continue
        mid, revision, aid = ref.get("message_id"), ref.get("revision"), ref.get("artifact_id")
        index, kind = ref.get("content_index"), ref.get("type")
        if (type(mid) is not int or (revision is not None and type(revision) is not int)
                or not isinstance(aid, str) or type(index) is not int or not 1 <= index < len(blocks)
                or kind not in ("text", "image", "audio", "resource_link")):
            continue
        binding = (mid, revision, aid)
        if binding not in delivered:
            continue
        binding_count[binding] = binding_count.get(binding, 0) + 1
        index_count[index] = index_count.get(index, 0) + 1
        block = blocks[index]
        if not isinstance(block, dict) or block.get("type") != kind:
            continue
        projected = {"type": kind}
        if kind == "text":
            if not isinstance(block.get("text"), str):
                continue
            projected["text"] = block["text"]
        elif kind in ("image", "audio"):
            mime = block.get("mimeType")
            if (not isinstance(mime, str) or not mime.startswith(kind + "/")
                    or not isinstance(block.get("data"), str) or not block["data"]
                    or (ref.get("mime_type") is not None and ref["mime_type"] != mime)):
                continue
            projected.update(mimeType=mime, data=block["data"])
        else:
            if block.get("uri") != f"agent-chat-artifact://{aid}" or not isinstance(block.get("name"), str):
                continue
            projected.update(uri=block["uri"], name=block["name"])
            for field in ("mimeType", "description", "title"):
                if isinstance(block.get(field), str):
                    projected[field] = block[field]
            if type(block.get("size")) is int and block["size"] >= 0:
                projected["size"] = block["size"]
        candidates.append((binding, index, {"message_id": mid, "revision": revision,
                           "artifact_id": aid, "content_index": index, "block": projected}))
    return [record for binding, index, record in candidates
            if binding_count[binding] == 1 and index_count[index] == 1]


def poll_worker_inbox(call, auth, aid, *, wait_ms=60_000):
    """Return (current assignment id or None, page), with no parallel polling."""
    if type(wait_ms) is not int or not 0 <= wait_ms <= 60_000:
        raise RouteContractError("Inbox wait_ms must be 0..60000")

    scope = {"assignment_id":aid} if aid is not None else {"bind_on_assignment":True}
    result = call("managed_read_inbox", **auth, **scope, wait_ms=wait_ms)
    page = result_content(result, "managed_read_inbox")
    action = page.get("next_action")
    if action == "stop_local_wait":
        event=page.get("server_event")
        if (not isinstance(event,dict) or event.get("kind")!="app_closing"
                or event.get("retry_same_instance") is not False):
            raise RouteContractError("Unrecognized shutdown event; reconcile with Dot")
        return aid,page
    if action not in {"managed_disconnect","continue_inbox_while_host_permits"}:
        raise RouteContractError("Unrecognized inbox response action; reconcile with Dot")
    if "assignment_id" not in page:
        raise RouteContractError("Inbox response has no assignment binding")
    actual=page["assignment_id"]
    if aid is None and actual is not None:
        if not isinstance(actual,str) or not actual or assignment_id(page)!=actual:
            raise RouteContractError("Inconsistent exact inbox assignment; reconcile with Dot")
    elif actual!=aid:
        raise RouteContractError("Inbox response does not match the requested assignment")
    typed = _inbox_artifact_blocks(result, page) if actual is not None else []
    if typed or "artifact_blocks" in page:
        page = {k: v for k, v in page.items() if k != "artifact_blocks"}
        if typed:
            page["artifact_blocks"] = typed
    return actual,page


# The CLI below is a local, synchronous stdlib transport, not a host launcher.
# Keep the JSON command channel and optional private one-shot credential pipe
# separate. In particular, never switch an entire terminal into masked input.
import argparse
import json
import os
import stat
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
import uuid

MAX_FRAME = 512 * 1024
MAX_REPLY = 8 * 1024 * 1024
PROTOCOL = "2025-11-25"

CODING_SPECS = {
    "list_mcp_servers": ("managed_list_mcp_servers", set(), {"request_id", "environment_id", "yield_time_ms", "offset", "limit"}),
    "list_mcp_tools": ("managed_list_mcp_tools", {"server"}, {"request_id", "environment_id", "yield_time_ms", "offset", "limit"}),
    "list_mcp_resources": ("managed_list_mcp_resources", {"server"}, {"request_id", "environment_id", "yield_time_ms", "offset", "limit"}),
    "list_mcp_resource_templates": ("managed_list_mcp_resource_templates", {"server"}, {"request_id", "environment_id", "yield_time_ms", "offset", "limit"}),
    "read_mcp_resource": ("managed_read_mcp_resource", {"server", "uri"}, {"request_id", "environment_id", "yield_time_ms"}),
    "call_mcp_tool": ("managed_call_mcp_tool", {"server", "tool", "owner_message_id"}, {"arguments", "request_id", "environment_id", "yield_time_ms"}),
    "tool_search": ("managed_tool_search", {"query"}, {"server", "request_id", "environment_id", "yield_time_ms", "offset", "limit"}),
    "exec": ("managed_exec", {"code"}, {"yield_time_ms", "max_output_tokens", "request_id"}),
    "cancel": ("managed_cancel_operation", {"operation_id"}, set()),
    "resize": ("managed_resize_terminal", {"session_id", "cols", "rows"}, set()),
    "get_plan": ("managed_get_plan", set(), set()),
    "update_plan": ("managed_update_plan", {"request_id", "expected_revision", "plan"}, {"explanation", "owner_message_id", "work_context", "verification_note"}),
    "wait": ("managed_wait", {"cell_id"}, {"yield_time_ms", "max_tokens", "terminate", "cursor"}),
    "exec_command": ("managed_exec_command", {"cmd", "owner_message_id"}, {"request_id", "workdir", "shell", "login", "tty", "cols", "rows", "pipe_input", "yield_time_ms", "timeout_ms", "wait_until", "max_output_tokens", "output_cursor", "output_window_bytes", "output_format"}),
    "write_stdin": ("managed_write_stdin", {"session_id", "chars"}, {"yield_time_ms", "max_output_tokens", "output_cursor", "output_window_bytes", "output_format"}),
    "apply_patch": ("managed_apply_patch", {"patch", "owner_message_id"}, {"request_id", "yield_time_ms"}),
    "search_files": ("managed_search_files", {"query"}, {"path", "scope", "limit", "request_id"}),
    "read_file": ("managed_read_file", set(), {"path","files","request_id", "offset", "limit"}),
    "list_dir": ("managed_list_dir", set(), {"request_id", "path", "offset", "limit"}),
    "view_image": ("managed_view_image", set(), {"path","message_id","request_id"}),
}
SPECS = {
    **CODING_SPECS,
    "ack": ("managed_ack_message", {"message_id"}, set()),
    "signature_check": ("managed_report_signature_check", {"message_id", "expected_revision", "signature_state"}, set()),
    "request_owner": ("managed_request_owner_authorization", {"message_id"}, {"request_id"}),
    "proof": ("managed_verify_owner_message", {"message_id"}, set()),
    "preview_ui": ("managed_preview_ui", {"jsx"}, {"width", "height"}),
    "history": ("managed_read_history", set(), {"before_id", "limit", "scope", "message_id", "include_visuals", "include_document"}),
    "report": ("managed_report_activity", {"detail"}, set()),
    "send": ("managed_send_message", set(), {"text", "jsx", "request_id", "kind", "reply_to_message_id", "document"}),
    "context": ("managed_get_project_context", set(), set()),
    "get_operation": ("managed_get_operation", {"operation_id"}, {"output_cursor","output_window_bytes","yield_time_ms","max_output_tokens"}),
    "attachment": ("managed_read_markdown_attachment", {"message_id"}, set()),
    "read_artifact": ("managed_read_artifact", {"artifact_id"}, {"mode", "byte_offset", "max_bytes"}),
    "disconnect": ("managed_disconnect", {"disconnect_reason"}, set()),
}
NEW_REQUEST = {op for op, (_, _, optional) in SPECS.items() if "request_id" in optional}
SECRET_FIELDS = {"runtime_token", "invitation", "change_invitation", "controller_token",
                 "setup_invitation", "session_token", "resume_token", "mcp_session_id"}


class LocalTransportError(Exception):
    def __init__(self, code, status=None):
        super().__init__(code)
        self.code = code
        self.status = status


def unique_object(pairs):
    value = {}
    for key, item in pairs:
        if key in value:
            raise ValueError("Duplicate JSON field")
        value[key] = item
    return value


def invalid_constant(_):
    raise ValueError("Non-finite JSON number")


def decode_json(frame):
    return json.loads(frame.decode("utf-8"), object_pairs_hook=unique_object,
                      parse_constant=invalid_constant)


def receive_frame(stream, maximum=MAX_FRAME):
    frame = stream.readline(maximum + 1)
    if not frame:
        return None
    if len(frame) > maximum:
        while frame and not frame.endswith(b"\n"):
            frame = stream.readline(maximum + 1)
        raise ValueError("JSON frame too large")
    if not frame.endswith(b"\n"):
        raise ValueError("Incomplete JSON line")
    item = decode_json(frame)
    if not isinstance(item, dict):
        raise ValueError("A JSON command must be an object")
    return item


def emit(item):
    # Use UTF-8 bytes even when the Windows host's active code page is legacy.
    buf = json.dumps(item, ensure_ascii=False, separators=(",", ":")).encode("utf-8")
    sys.stdout.buffer.write(buf+b"\n")
    sys.stdout.buffer.flush()


def public_fields(value):
    if isinstance(value, dict):
        return {key: public_fields(item) for key, item in value.items() if key not in SECRET_FIELDS}
    if isinstance(value, list):
        return [public_fields(item) for item in value]
    return value


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *args, **kwargs):
        return None


class LocalMcp:
    def __init__(self, endpoint, trace_status=False):
        parts = urllib.parse.urlsplit(endpoint)
        if (parts.scheme != "http" or parts.hostname != "127.0.0.1"
                or parts.path != "/mcp" or not parts.port
                or parts.netloc != f"127.0.0.1:{parts.port}" or parts.query or parts.fragment):
            raise ValueError("The CLI only supports the authorized local Agent Chat endpoint")
        self.endpoint = endpoint
        self.opener = urllib.request.build_opener(urllib.request.ProxyHandler({}), NoRedirect())
        self.session = None
        self.sequence = 0
        self.protocol = PROTOCOL
        self.ready = False
        self.trace_remaining = 128 if trace_status else 0

    def rpc(self, method, params, notification=False):
        self.sequence += 1
        packet = {"jsonrpc": "2.0", "method": method, "params": params}
        if not notification:
            packet["id"] = self.sequence
        headers = {"Content-Type": "application/json",
                   "Accept": "application/json, text/event-stream",
                   "MCP-Protocol-Version": self.protocol}
        if self.session:
            headers["Mcp-Session-Id"] = self.session
        wire = json.dumps(packet, ensure_ascii=False).encode("utf-8")
        req = urllib.request.Request(self.endpoint, data=wire, headers=headers, method="POST")
        trace_id = None
        if self.trace_remaining and method == "tools/call" and params.get("name") == "managed_status":
            self.trace_remaining -= 1
            trace_id = str(uuid.uuid4())
            req.add_header("X-Agent-Chat-Status-Trace",trace_id)
        started = time.monotonic_ns() if trace_id else None
        trace = {"event":"agent_chat_status_client","trace_id":trace_id,
                 "send_boundary":"before_urllib_open","send_unix_ms":time.time_ns()//1_000_000,
                 "headers_observed_us":None,"matching_result_decoded_us":None,
                 "http_status":None,"outcome":"abandoned"} if trace_id else None
        def elapsed():
            return (time.monotonic_ns()-started)//1000
        try:
            with self.opener.open(req, timeout=72) as response:
                if trace is not None:
                    trace["headers_observed_us"]=elapsed()
                    trace["http_status"]=response.status
                self.session = response.headers.get("Mcp-Session-Id") or self.session
                if notification:
                    return None
                packet = self.read_rpc(response)
            if packet.get("id") != self.sequence or "result" not in packet:
                if trace is not None:
                    trace["outcome"]="rpc_error"
                raise LocalTransportError("rpc_error")
            if trace is not None:
                trace["matching_result_decoded_us"]=elapsed()
                trace["outcome"]="tool_error" if isinstance(packet["result"],dict) and packet["result"].get("isError") else "ok"
            return packet["result"]
        except urllib.error.HTTPError as err:
            self.ready = False
            err.close()
            if trace is not None:
                trace["headers_observed_us"]=elapsed()
                trace["http_status"]=err.code
                trace["outcome"]="http_error"
            raise LocalTransportError("http_error", err.code) from None
        except (OSError, ValueError) as err:
            self.ready = False
            if trace is not None:
                trace["outcome"]="timeout" if isinstance(err,TimeoutError) or isinstance(getattr(err,"reason",None),TimeoutError) else "transport_or_frame_error"
            raise LocalTransportError("transport_or_frame_error") from None
        except KeyboardInterrupt:
            if trace is not None:
                trace["outcome"]="interrupted"
            raise
        finally:
            if trace is not None:
                trace["end_unix_ms"]=time.time_ns()//1_000_000
                trace["elapsed_us"]=elapsed()
                try:
                    print(json.dumps(trace,separators=(",",":")),file=sys.stderr,flush=True)
                except OSError:
                    pass

    def read_rpc(self, response):
        if "text/event-stream" not in response.headers.get("Content-Type", ""):
            raw=response.read(MAX_REPLY+1)
            if len(raw)>MAX_REPLY:
                raise ValueError("MCP response too large")
            return decode_json(raw)
        total = 0
        event = []
        while line := response.readline(MAX_REPLY+1):
            total += len(line)
            if total > MAX_REPLY:
                raise ValueError("MCP response too large")
            if line.startswith(b"data:"):
                event.append(line[5:].lstrip(b" ").rstrip(b"\r\n"))
            elif line in {b"\n", b"\r\n"} and event:
                data = b"\n".join(event)
                event.clear()
                if not data.strip():
                    continue  # rmcp emits an empty initial SSE keep-alive
                packet = decode_json(data)
                if isinstance(packet,dict) and packet.get("id") == self.sequence:
                    return packet
        raise ValueError("Missing matching MCP response")

    def initialize(self):
        self.session = None
        self.protocol = PROTOCOL
        result = self.rpc("initialize", {"protocolVersion":self.protocol,"capabilities":{},
                          "clientInfo":{"name":"Agent Chat local Worker","version":"1"}})
        protocol = result.get("protocolVersion")
        if not isinstance(protocol, str) or not protocol:
            raise LocalTransportError("mcp_protocol_missing")
        self.protocol = protocol
        self.rpc("notifications/initialized", {}, notification=True)
        self.ready = True

    def call(self, name, **arguments):
        if not self.ready:
            # Re-establish only the MCP HTTP session. This is not managed_connect
            # replay or permission to repeat a lost application RPC.
            self.initialize()
        return self.rpc("tools/call", {"name":name,"arguments":arguments})


def take_bootstrap(opts):
    if opts.private_stdin:
        if sys.stdin.isatty() or not stat.S_ISFIFO(os.fstat(sys.stdin.fileno()).st_mode):
            raise ValueError("Bootstrap requires private pipe, never a terminal or file")
        return receive_frame(sys.stdin.buffer, 16*1024)
    if os.name == "nt":
        import ctypes
        from ctypes import wintypes
        import msvcrt
        kernel = ctypes.WinDLL("kernel32", use_last_error=True)
        get_type = kernel.GetFileType
        get_type.argtypes = [wintypes.HANDLE]
        get_type.restype = wintypes.DWORD
        if get_type(opts.handoff_pipe) != 3:
            raise ValueError("Expected a private inherited Windows pipe")
        fd = msvcrt.open_osfhandle(opts.handoff_pipe, os.O_RDONLY | os.O_BINARY)
    else:
        fd = opts.handoff_pipe
        if fd < 3 or not stat.S_ISFIFO(os.fstat(fd).st_mode):
            raise ValueError("Expected an inherited pipe descriptor")
    with os.fdopen(fd,"rb") as pipe:
        return receive_frame(pipe,16*1024)


class OwnerVerifier:
    """Host-provisioned copy and public pin. Neither comes from MCP."""
    def __init__(self, path, digest, pin):
        from pathlib import Path
        self.path = Path(path)
        self.pin = pin
        self.digest = digest
        self.host_runner = Path(__file__).resolve().with_name('native_owner_verifier') / 'host-stdin.mjs'
        self.messages = {}
        self.frontiers = {}
        self.checking = set()

    def delivered(self, page, aid):
        self.messages = {m["id"]: m for m in page.get("messages", []) if aid is not None}
        self.checking.intersection_update((aid,mid,m.get("revision")) for mid,m in self.messages.items())
        self.delivered_assignment = aid

    def prepare(self):
        import hashlib
        path = self.path.resolve(strict=True)
        if hashlib.sha256(path.read_bytes()).hexdigest() != self.digest.lower():
            raise ValueError("Trusted verifier hash mismatch")
        return path

    def verify(self, link, auth, aid, message_id, finalize_unavailable=False):
        refused = {"origin_verified": False}
        if aid is None or aid != getattr(self, "delivered_assignment", None):
            return refused
        item = self.messages.get(message_id)
        if item is None:
            return refused
        def publish(state):
            method = "managed_report_signature_check"
            report = result_content(link.call(method, **auth, assignment_id=aid,
                message_id=message_id, expected_revision=item["revision"] or 0,
                signature_state=state), method)
            if report.get("reported") is not True:
                raise ValueError("Signature check status was not recorded")
        key=(aid,message_id,item.get("revision"))
        if key not in self.checking:
            publish("checking")  # First action after choosing this delivered message.
            self.checking.add(key)
        if item.get("signature_present") is False:
            publish("unsigned")
            self.checking.discard(key)
            return refused
        if item.get("owner_receipt_available") is not True:
            report, outcome = refused, "unavailable"
        else:
            try:
                path = self.prepare()
                report, outcome = self._verify_prepared(path, link, auth, aid, message_id, item)
            except (ValueError,TypeError,KeyError,OSError,TimeoutError,LocalTransportError):
                report, outcome = refused, "unavailable"
        if outcome=="unavailable" and not finalize_unavailable:
            return {"origin_verified":False,"checking":True,"reason":"verification_preparation_pending"}
        publish(outcome)
        self.checking.discard(key)
        if outcome=="verified":
            self.frontiers[aid] = dict(message_id=message_id, revision=item["revision"])
        return report

    def _verify_prepared(self, path, link, auth, aid, message_id, item):
        import subprocess
        refused = {"origin_verified": False}
        status = result_content(link.call("managed_status", **auth), "managed_status")
        if assignment_id(status) != aid:
            return refused, "unavailable"
        proof = result_content(link.call("managed_verify_owner_message", **auth,
                                        assignment_id=aid, message_id=message_id),
                               "managed_verify_owner_message")
        route = {"device_id":status["device_id"], "app_instance_id":status["app_instance_id"],
                 "run_id":auth["run_id"], "chat_id":status["assignment"]["chat_id"],
                 "assignment_id":aid, "recipient_role":"worker"}
        payload = {k:item[k] for k in ("text","attachments","question_answer","image")}
        envelope = dict(route=route, message_id=message_id, revision=item["revision"],
                        replay_after=self.frontiers.get(aid, dict(message_id=0,revision=0)),
                        payload=payload, proof=proof)
        try:
            result = subprocess.run(["node", str(self.host_runner), str(path), self.digest, self.pin],
                                cwd=path.parent, capture_output=True, timeout=10,
                                input=json.dumps(envelope, ensure_ascii=False).encode("utf-8"))
        except subprocess.TimeoutExpired:
            return refused, "unavailable"
        if result.returncode == 3:
            return refused, "failed"
        if result.returncode or len(result.stdout)>16384:
            return refused, "unavailable"
        report = decode_json(result.stdout)
        if (not isinstance(report,dict) or report.get("origin_verified") is not True
            or report.get("message_id") != message_id or report.get("revision") != item["revision"]):
            return refused, "unavailable"
        return report, "verified"


def serve_commands(link, auth, aid, verifier=None):
    while True:
        try:
            command = receive_frame(sys.stdin.buffer)
            if command is None:
                return
            op = command.pop("op",None)
            if op=="quit" and not command:
                emit({"event":"local_client_exited","host_stopped":False})
                return
            if op=="inbox" and set(command)<={"wait_ms"}:
                aid, page = poll_worker_inbox(link.call,auth,aid,**command)
                if verifier is not None:
                    verifier.delivered(page,aid)
            elif (op=="verify_owner" and {"message_id"}<=set(command)<={"message_id","finalize_unavailable"}
                  and type(command["message_id"]) is int and type(command.get("finalize_unavailable",False)) is bool):
                if verifier is None:
                    emit({"error":{"code":"verifier_not_provisioned"}})
                    continue
                try:
                    page = verifier.verify(link,auth,aid,command["message_id"],command.get("finalize_unavailable",False))
                except (ValueError,TypeError,KeyError,OSError,TimeoutError,LocalTransportError):
                    page = {"origin_verified":False}
            elif op=="status" and not command:
                page = result_content(link.call("managed_status",**auth),"managed_status")
                aid = assignment_id(page)
            elif isinstance(op,str) and op in SPECS:
                method,required,optional = SPECS[op]
                if not required<=command.keys() or not command.keys()<=required|optional:
                    raise ValueError("Unexpected command parameters")
                if op=="send" and (("text" in command)==("jsx" in command)):
                    raise ValueError("Supply exactly one reply body")
                if op in NEW_REQUEST and not (op=="view_image" and "message_id" in command):
                    command.setdefault("request_id",str(uuid.uuid4()))
                scope={"assignment_id":aid} if aid is not None else {}
                if aid is None and op!="disconnect":
                    raise RouteContractError("Not assigned. Poll the application inbox first.")
                response = link.call(method, **auth, **scope, **command)
                if op in CODING_SPECS and response.get("isError"):
                    error = (response.get("structuredContent") or {}).get("error") or {}
                    if error.get("code") == "steering_required":
                        emit({"error": {"code": "STEERING_REQUIRED", "message": "Read the current inbox before further operations."}})
                        continue
                page = result_content(response, method)
                if op == "read_artifact":
                    for part in response.get("content", []):
                        if (isinstance(part, dict) and part.get("type") == "image"
                                and isinstance(part.get("mimeType"), str)
                                and isinstance(part.get("data"), str)):
                            page["image"] = {k: part[k] for k in ("type", "mimeType", "data")}
                            break
                if op in {"view_image", "write_stdin", "preview_ui"}:
                    for part in response.get("content", []):
                        if part.get("type") == "image":
                            page["image"] = part
                if page.get("assignment_released") is True:
                    aid = None
            else:
                raise ValueError("Unknown or malformed JSON command")
            emit({"op":op,"result":public_fields(page)})
            if (page.get("next_action")=="stop_local_wait"
                    or page.get("local_session")=="disconnected"):
                return
        except (ValueError,TypeError,KeyError,RecursionError) as ex:
            # User framing/schema must not tear down the agent or echo input.
            if isinstance(ex,RouteContractError):
                emit({"error":{"code":"route_refused","message":str(ex)}})
            else:
                emit({"error":{"code":"bad_command","message":"Invalid JSON or command; next line is accepted."}})
        except LocalTransportError as ex:
            emit({"error":{"code":ex.code,"http_status":ex.status,
                           "message":"Check status before retrying; effects are not assumed."}})


def cli():
    parser = argparse.ArgumentParser(description="Agent Chat local Worker transport (trusted host only)")
    source = parser.add_mutually_exclusive_group(required=True)
    source.add_argument("--private-stdin",action="store_true",help="one private bootstrap line from a pipe")
    source.add_argument("--handoff-pipe",type=int,help="exclusive inherited credential pipe handle/descriptor")
    parser.add_argument("--trace-status",action="store_true",help="emit bounded credential-free managed_status timing records on stderr")
    parser.add_argument("--owner-verifier", nargs=3, metavar=("HOST_PATH","TRUSTED_SHA256","OWNER_PUBLIC_PIN"),
                        help="independently provisioned verifier JS bundle and public trust anchor")
    opts = parser.parse_args()
    try:
        verifier = OwnerVerifier(*opts.owner_verifier) if opts.owner_verifier else None
    except (ValueError,OSError):
        emit({"error":{"code":"verifier_provisioning_refused"}})
        return 2
    try:
        handoff = take_bootstrap(opts)
        if (handoff is None or set(handoff)!={"url","run_id","invitation"}
                or any(not isinstance(v,str) or not v for v in handoff.values())):
            raise ValueError("Invalid private bootstrap")
        link = LocalMcp(handoff["url"],trace_status=opts.trace_status)
        link.initialize()  # A preflight failure has not sent the one-time invite.
        credentials, auth, aid = connect_runtime(link.call,handoff["run_id"],handoff.pop("invitation"))
        ready = {"event":"ready","assignment":credentials["assignment"]}
        del credentials, handoff
    except ConnectOutcomeUnknown:
        emit({"error":{"code":"connect_outcome_unknown","message":"Do not replay; reconcile this exact invitation with Dot."}})
        return 3
    except LocalTransportError as ex:
        emit({"error":{"code":"mcp_preflight_failed","http_status":ex.status,
                       "message":"MCP initialization failed before sending the invitation."}})
        return 2
    except (ValueError,OSError,TypeError,RecursionError):
        emit({"error":{"code":"bootstrap_refused","message":"Check the private local handoff or reconcile with Dot."}})
        return 2
    emit(ready)
    serve_commands(link,auth,aid,verifier)
    return 0


if __name__ == "__main__":
    sys.exit(cli())
