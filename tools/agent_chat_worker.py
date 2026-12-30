"""Single-flight, transport-independent Agent Chat Worker inbox bootstrap.

Pass an already initialized, authorized MCP client's call(tool, **arguments).
Keep private transport session state in the trusted host or process memory.
New transport connections create fresh identities unless the trusted host proves the previous transport privately. This module does not open files, log credentials, make unsafe
connection retries, change host permissions, or start/stop a host.
"""


class RouteContractError(ValueError):
    """Stop and reconcile the route; do not spin or silently create a fresh identity."""


class ConnectOutcomeUnknown(RouteContractError):
    """The connection may already have committed. Reconcile instead of replaying."""


class ConnectTargetBlocked(RouteContractError):
    """The server explicitly refused the exact seat before committing a binding."""


def exact_connect_refusal(result):
    if not isinstance(result,dict) or result.get("isError") is not True:
        return None
    payload=result.get("structuredContent")
    error=payload.get("error") if isinstance(payload,dict) and set(payload)=={"error"} else None
    if not isinstance(error,dict) or set(error)!={"code","message"} or error.get("code")!="request_refused":
        return None
    message=error.get("message")
    if not isinstance(message,str):
        return None
    reasons=("Slot is reserved or occupied", "Slot belongs to the Leader", "Slot has an outstanding launch",
             "Slot has a live Worker", "Previous session change or stop is unresolved",
             "Previous operation is still pending or running", "Previous assignment has an unanswered question",
             "Previous assignment has unfinished owner messages",
             "Previous assignment is unfinished and an operation outcome is unknown")
    if message=="Selected slot changed; no other slot was selected":
        return message
    if any(message==f"Cannot connect to slot {seat:02}: {reason}. No other slot was selected."
           for seat in range(1,34) for reason in reasons):
        return message
    return None


def result_content(result, name):
    if not isinstance(result, dict):
        raise RouteContractError(f"{name} returned a malformed tool result")
    payload = result.get("structuredContent")
    if result.get("isError") or not isinstance(payload, dict):
        raise RouteContractError(f"{name} did not return a usable route response")
    return payload


def status_confirms_no_binding(result):
    """Recognize only the server's structured status refusal for a retired route."""
    if not isinstance(result,dict) or result.get("isError") is not True:
        return False
    payload=result.get("structuredContent")
    if not isinstance(payload,dict) or set(payload)!={"error"}:
        return False
    error=payload["error"]
    return (isinstance(error,dict) and set(error)=={"code","message"}
            and error["code"]=="request_refused"
            and error["message"] in (
                "Invalid, expired or closed managed runtime session",
                "This MCP session is not connected; call managed_connect",
            ))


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


def connect_runtime(call, *, accept_role="worker", slot_id=None, wait_ms=0, model=None,
                    agent_name=None, agent_ref=None, restore=False, continuity=False):
    if accept_role not in {"worker","leader"} or type(restore) is not bool or restore != (accept_role=="leader"):
        raise RouteContractError("Only designated Leader uses the separate owner-approved route")
    if restore and agent_ref is None and slot_id is None:
        raise RouteContractError("Leader recovery requires exact target")
    args = {"wait_ms": wait_ms}
    if restore:
        args["restore"]=True
    if slot_id is not None:
        if type(slot_id) is not int or not 1 <= slot_id <= 33:
            raise RouteContractError("Invalid slot_id")
        args["slot_id"] = slot_id
    for name, value in (("model",model),("agent_name",agent_name),("agent_ref",agent_ref)):
        if value is not None:
            if not isinstance(value,str) or not value:
                raise RouteContractError(f"Invalid {name}")
            args[name]=value
    try:
        # A transport failure can arrive after the server commits connect.
        result = call("managed_connect", **args)
    except Exception:
        raise ConnectOutcomeUnknown("Connect outcome unknown; do not replay, reconcile with owner") from None
    if not restore and (reason:=exact_connect_refusal(result)) is not None:
        raise ConnectTargetBlocked(reason)
    packet = result_content(result, "managed_connect")
    if "agent_credential" in packet:
        raise RouteContractError("Obsolete identity-secret connect response; update the Agent Chat server")
    state=packet.get("state")
    request=packet.get("recovery_request_id")
    if restore and state in {"pending_owner","declined"}:
        if (not isinstance(request,str) or not request or packet.get("run_id")
                or packet.get("assignment") or packet.get("assignment_id") or packet.get("messages")
                or (agent_ref is not None and packet.get("agent_ref") not in (None,agent_ref))):
            raise RouteContractError("Malformed Leader recovery decision")
        return dict(packet),None,None
    if restore and (state!="connected" or not isinstance(request,str) or not request):
        raise RouteContractError("Leader recovery did not confirm exact approval")
    if not restore and (state not in (None,"connected") or request is not None):
        raise RouteContractError("Obsolete Worker connect response; update the Agent Chat server")
    run_id=packet.get("run_id")
    returned_ref=packet.get("agent_ref")
    recovered=packet.get("recovery",{}).get("transport_authenticated") is True if isinstance(packet.get("recovery"),dict) else False
    if recovered!=continuity:
        raise RouteContractError("Connection did not confirm the requested private transport continuity")
    if (not isinstance(returned_ref,str) or not returned_ref or not isinstance(run_id,str) or not run_id
            or (restore and agent_ref is not None and returned_ref != agent_ref)
            or (not restore and agent_ref is not None and ((returned_ref == agent_ref)!=continuity))):
        raise RouteContractError("Connection did not return the correct identity")
    if agent_name is not None and packet.get("agent_name") != agent_name:
        raise RouteContractError("Connection did not record the supplied agent_name")
    if (packet.get("role") != accept_role
        or type(packet.get("slot")) is not int or not 1 <= packet["slot"] <= 33):
        raise RouteContractError("Connection did not confirm the requested authorized role")
    if not restore and slot_id is not None and packet["slot"] != slot_id:
        raise ConnectOutcomeUnknown("Returned slot differs from exact requested slot; do not use or replay this binding")
    aid = assignment_id(packet)
    if packet.get("assignment_id") != aid or (aid is None and packet.get("messages")):
        raise RouteContractError("First inbox route is inconsistent")
    if restore and aid is None:
        raise RouteContractError("A Leader must have its dedicated assignment")
    packet = dict(packet)
    packet["artifact_blocks"]=_inbox_artifact_blocks(result,packet)
    return packet, {"run_id": run_id}, aid


def handoff_connect_args(handoff):
    if (not isinstance(handoff,dict) or not {"url","role"} <= handoff.keys()
            or handoff.keys()-{"url","role","model","slot_id","agent_ref","agent_name","restore"}
            or not isinstance(handoff["url"],str) or not handoff["url"]
            or handoff["role"] not in {"worker","leader"}
            or (handoff["role"]=="worker" and "restore" in handoff)):
        raise RouteContractError("Invalid local bootstrap")
    args={k:handoff[k] for k in ("model","slot_id","agent_ref","agent_name","restore") if k in handoff}
    return dict(args,accept_role=handoff["role"])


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

    result = call("managed_read_inbox", wait_ms=wait_ms)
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
    event=page.get("server_event")
    if isinstance(event,dict) and event.get("kind")=="assignment_changed":
        if (actual is not None or page.get("messages") != []
                or page.get("artifact_blocks") or page.get("assignment") is not None
                or action != "continue_inbox_while_host_permits"):
            raise RouteContractError("Malformed assignment transition")
        return None,page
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


def steering_inbox(result, aid):
    """Project a sidecar only for the already admitted assignment."""
    data = result.get("structuredContent")
    page = data.get("steering_inbox") if isinstance(data, dict) else None
    if not isinstance(page, dict) or not aid or page.get("assignment_id") != aid:
        return None
    msgs = page.get("messages")
    if not isinstance(msgs, list) or not msgs or any(
        not isinstance(m, dict) or type(m.get("id")) is not int
        or type(m.get("revision")) is not int for m in msgs
    ):
        return None
    return {"assignment_id":aid,"messages":msgs,
            "artifact_blocks":_inbox_artifact_blocks(result,page)}


def status_delivery(result, aid, verifier=None):
    page = dict(result_content(result, "managed_status"))
    observed = assignment_id(page) if "assignment" in page else None
    # A formerly idle route may be admitted by a status delivery; do not
    # silently switch an already bound route to a different assignment.
    sidecar = steering_inbox(result, aid or observed)
    page.pop("steering_inbox", None)
    if sidecar is not None and observed == sidecar["assignment_id"]:
        if aid is None:
            aid = observed
            if verifier is not None:
                verifier.delivered({**sidecar, "assignment":page["assignment"]}, aid)
        elif verifier is not None:
            verifier.delivered_sidecar(sidecar, aid)
        page["steering_inbox"] = sidecar
    return aid,page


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
    "call_mcp_tool": ("managed_call_mcp_tool", set(), {"server","tool","arguments", "request_id", "environment_id", "yield_time_ms","patch_from"}),
    "tool_search": ("managed_tool_search", {"query"}, {"server", "request_id", "environment_id", "yield_time_ms", "offset", "limit"}),
    "exec": ("managed_exec", set(), {"code","yield_time_ms", "max_output_tokens", "request_id","patch_from"}),
    "cancel": ("managed_cancel_operation", {"operation_id"}, set()),
    "resize": ("managed_resize_terminal", {"session_id", "cols", "rows"}, set()),
    "get_plan": ("managed_get_plan", set(), set()),
    "update_plan": ("managed_update_plan", {"plan"}, {"request_id", "expected_revision", "explanation", "work_context", "verification_note", "plan_action", "target_chat_id"}),
    "wait": ("managed_wait", {"cell_id"}, {"yield_time_ms", "max_tokens", "terminate", "cursor"}),
    "exec_command": ("managed_exec_command", set(), {"cmd","patch_from","request_id", "workdir", "shell", "login", "tty", "cols", "rows", "pipe_input", "yield_time_ms", "timeout_ms", "wait_until", "max_output_tokens", "output_cursor", "output_window_bytes"}),
    "write_stdin": ("managed_write_stdin", {"session_id", "chars"}, {"yield_time_ms", "max_output_tokens", "output_cursor", "output_window_bytes"}),
    "apply_patch": ("managed_apply_patch", {"patch"}, {"request_id", "yield_time_ms"}),
    "dap": ("managed_dap", {"action"}, {"project","timeout_ms","wait_ms","yield_time_ms","request_id"}),
    "lsp": ("managed_lsp", {"server","queries"}, {"project","timeout_ms","yield_time_ms","request_id"}),
    "search_files": ("managed_search_files", {"query"}, {"path", "scope", "limit", "request_id", "pattern_mode", "mode", "case_sensitive", "include", "exclude", "before", "after", "include_ignored", "cursor"}),
    "read_file": ("managed_read_file", set(), {"path","files","request_id", "offset", "limit"}),
    "list_dir": ("managed_list_dir", set(), {"request_id", "path", "offset", "limit"}),
    "view_image": ("managed_view_image", set(), {"path","message_id","request_id"}),
}
SPECS = {
    **CODING_SPECS,
    "request_owner": ("managed_request_owner_authorization", set(), {"request_id", "message_id"}),
    "preview_ui": ("managed_preview_ui", {"jsx"}, {"width", "height"}),
    "set_chat_title": ("managed_set_chat_title", {"title"}, {"request_id"}),
    "history": ("managed_read_history", set(), {"chat_id", "target_chat_id", "before_id", "limit", "scope", "message_id", "include_visuals", "include_document"}),
    "report": ("managed_report_activity", {"detail"}, set()),
    "send": ("managed_send_message", {"jsx"}, {"request_id", "chat_id", "target_chat_id", "kind", "reply_to", "finish_through_message_id", "document", "artifact_ids"}),
    "start_work": ("managed_start_work", set(), {"chat_id", "target_chat_id"}),
    "reconnect": ("managed_reconnect", set(), {"slot_id", "model", "agent_name", "wait_ms"}),
    "context": ("managed_get_project_context", set(), set()),
    "list_operations": ("managed_list_operations", set(), {"tool_name", "status", "since_unix", "until_unix", "assignment_filter", "project_root", "before_id", "limit"}),
    "get_operation": ("managed_get_operation", set(), {"operation_id","request_id","output_cursor","output_window_bytes","yield_time_ms","max_output_tokens","wait_until","trace_id","output_find","output_find_mode","output_find_context"}),
    "read_artifact": ("managed_read_artifact", {"artifact_id"}, {"mode", "byte_offset", "max_bytes"}),
    "publish_artifact": ("managed_publish_artifact", {"filename"}, {"path", "text", "content_base64"}),
    "disconnect": ("managed_disconnect", {"disconnect_reason"}, set()),
}
NEW_REQUEST = {op for op, (_, _, optional) in SPECS.items() if "request_id" in optional and op!="get_operation"}
SECRET_FIELDS = {"runtime_token", "agent_credential", "invitation", "change_invitation", "controller_token",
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
        self.previous_session = None
        self.sequence = 0
        self.protocol = PROTOCOL
        self.ready = False
        # Public target metadata only; not a credential or authority grant.
        self.connect_hints = {}
        self.connect_unknown = False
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
        if self.previous_session and method=="tools/call" and params.get("name")=="managed_connect":
            headers["X-Agent-Chat-Previous-MCP-Session"]=self.previous_session
        wire = json.dumps(packet, ensure_ascii=False).encode("utf-8")
        req = urllib.request.Request(self.endpoint, data=wire, headers=headers, method="POST")
        trace_id = None
        if self.trace_remaining and method == "tools/call":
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
            with self.opener.open(req, timeout=(8 if method=="tools/call" and params.get("name")=="managed_send_message" else 72)) as response:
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
            # Do not silently change transports or replay a connection.
            raise LocalTransportError("connection_lost_explicit_reentry_required")
        # A caller's local route metadata is for proof binding only. The
        # server derives all authority from its validated session binding.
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
        self.checking = {}
        self.route = {}

    def delivered(self, page, aid):
        self.messages = {m["id"]: m for m in page.get("messages", []) if aid is not None}
        self.checking = {k:v for k,v in self.checking.items() if k[0]==aid and k[1] in self.messages and k[2]==self.messages[k[1]].get("revision")}
        if isinstance(page.get("assignment"),dict):
            self.route["chat_id"] = page["assignment"].get("chat_id")
        self.delivered_assignment = aid

    def delivered_sidecar(self, page, aid):
        if aid is None or aid != getattr(self,"delivered_assignment",None):
            return
        # A partial page, especially during checking, intentionally omits
        # known messages. Merge exact delivered revisions rather than replacing.
        for item in page.get("messages",[]):
            old=self.messages.get(item["id"])
            if old is not None and old.get("revision")!=item.get("revision"):
                self.checking.pop((aid,item["id"],old.get("revision")),None)
            self.messages[item["id"]]=item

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
        delivered={}
        blocks={}
        def with_delivery(report):
            if delivered:
                report={**report,"steering_inbox":{"assignment_id":aid,
                    "messages":[delivered[k] for k in sorted(delivered)],
                    # These are already projected blocks from separate HTTP
                    # responses, not a single raw MCP content array.
                    "artifact_blocks":[{k:v for k,v in block.items() if k!="content_index"}
                        for (mid,revision,_),block in blocks.items()
                        if delivered.get(mid,{}).get("revision")==revision]}}
            return report
        def publish(state):
            method = "managed_report_signature_check"
            response=link.call(method,message_id=message_id,
                expected_revision=item["revision"] or 0,signature_state=state)
            report=result_content(response,method)
            sidecar=steering_inbox(response,aid)
            if sidecar is not None:
                self.delivered_sidecar(sidecar,aid)
                for m in sidecar["messages"]:
                    delivered[m["id"]]=m
                for block in sidecar["artifact_blocks"]:
                    blocks[(block["message_id"],block["revision"],block["artifact_id"])]=block
            if report.get("reported") is not True:
                raise ValueError("Signature check status was not recorded")
            return report
        key=(aid,message_id,item.get("revision"))
        if key not in self.checking or self.checking[key] is None:
            self.checking[key] = publish("checking").get("proof")  # Before preparation.
        if item.get("signature_present") is False:
            publish("unsigned")
            self.checking.pop(key,None)
            return with_delivery(refused)
        if item.get("owner_receipt_available") is not True:
            report, outcome = refused, "unavailable"
        else:
            try:
                path = self.prepare()
                report, outcome = self._verify_prepared(path, auth, aid, message_id, item, self.checking[key])
            except (ValueError,TypeError,KeyError,OSError,TimeoutError,LocalTransportError):
                report, outcome = refused, "unavailable"
        if outcome=="unavailable" and not finalize_unavailable:
            return with_delivery({"origin_verified":False,"checking":True,"reason":"verification_preparation_pending",
                    **({"dependency":report["dependency"]} if "dependency" in report else {})})
        receipt=publish(outcome)
        if outcome=="verified" and receipt.get("acknowledged") is not True:
            raise ValueError("Verified acceptance not recorded")
        self.checking.pop(key,None)
        if outcome=="verified":
            self.frontiers[aid] = dict(message_id=message_id, revision=item["revision"])
            superseded=receipt.get("recovery_superseded_messages",[])
            if not isinstance(superseded,list) or any(type(mid) is not int or mid<=0 or mid>=message_id for mid in superseded):
                raise ValueError("Malformed recovery disposition")
            if superseded:
                for mid in superseded:
                    self.messages.pop(mid,None)
                    delivered.pop(mid,None)
                self.checking={k:v for k,v in self.checking.items() if not (k[0]==aid and k[1] in superseded)}
                report={**report,"recovery_superseded_messages":superseded}
        return with_delivery(report)

    def _verify_prepared(self, path, auth, aid, message_id, item, scoped):
        import subprocess
        refused = {"origin_verified": False}
        if not isinstance(scoped,dict) or scoped.get("kind")!="owner":
            return {**refused,"dependency":"owner_proof"}, "unavailable"
        proof = scoped.get("proof")
        scope=item.get("owner_reservation_scope") or {}
        if not isinstance(scope,dict) or any(k in self.route and self.route[k]!=v for k,v in scope.items()):
            return {**refused,"dependency":"reservation_scope"}, "unavailable"
        route = {**scope,**self.route,"run_id":auth["run_id"],"assignment_id":aid}
        if not all(route.get(k) for k in ("device_id","app_instance_id","chat_id","recipient_role")):
            return {**refused,"dependency":"exact_route"}, "unavailable"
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
            return {**refused,"dependency":"host_verifier_result"}, "unavailable"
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
            if op=="reenter" and not command:
                # Probe the same retained session even after a timeout; a lost
                # receipt is not evidence that the route was retired.
                new_transport=False
                try:
                    status=link.rpc("tools/call",{"name":"managed_status","arguments":{}})
                    reconnect=bool(link.session) and status_confirms_no_binding(status)
                    if not reconnect:
                        aid,page=status_delivery(status,aid,verifier)
                    link.ready=True
                except LocalTransportError as exc:
                    if exc.status != 404 or not link.session:
                        raise
                    reconnect=new_transport=True
                if reconnect:
                    if link.connect_unknown:
                        raise RouteContractError("Unknown connect outcome; reconcile before another connection")
                    # Preserve the previous opaque transport capability in host
                    # memory only. A refusal must never fall back to a fresh identity.
                    continuity=auth is not None and link.connect_hints.get("accept_role","worker")=="worker"
                    previous=link.session if continuity else None
                    expected_run=auth.get("run_id") if continuity else None
                    if verifier is not None:
                        verifier.frontiers.clear()
                        verifier.checking.clear()
                        verifier.messages.clear()
                        verifier.route={}
                        verifier.delivered_assignment=None
                    if new_transport:
                        link.initialize()
                    try:
                        link.previous_session=previous
                        page,new_auth,new_aid=connect_runtime(link.call,continuity=continuity,**link.connect_hints)
                        if continuity and new_auth.get("run_id")!=expected_run:
                            raise ConnectOutcomeUnknown("Authenticated reconnect changed the exact run; stop and reconcile")
                        auth,aid=new_auth,new_aid
                    except ConnectTargetBlocked:
                        # Known refusal: no new binding was committed. Do not retry automatically.
                        raise
                    except (ConnectOutcomeUnknown,RouteContractError):
                        link.connect_unknown=True
                        raise
                    finally:
                        link.previous_session=None
                    link.connect_hints.update(agent_ref=page["agent_ref"],slot_id=page["slot"])
                    if verifier is not None:
                        verifier.route={k:page.get(k) for k in ("device_id","app_instance_id")}
                        verifier.route["recipient_role"]=page.get("role")
                        verifier.delivered(page,aid)
            elif auth is None:
                raise RouteContractError("No current Worker connection")
            elif op=="inbox" and set(command)<={"wait_ms"}:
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
            elif (op=="report_signature_check" and set(command)=={"message_id","expected_revision","signature_state"}
                  and command["signature_state"] in {"checking","unsigned","failed","unavailable"} and aid is not None):
                # Signed acceptance uses the private verifier. Never forward a proof over this command channel.
                response=link.call("managed_report_signature_check",**command)
                report=result_content(response,"managed_report_signature_check")
                page={k:report[k] for k in ("reported","acknowledged") if k in report}
                sidecar=steering_inbox(response,aid)
                if sidecar is not None:
                    if verifier is not None:
                        verifier.delivered_sidecar(sidecar,aid)
                    page["steering_inbox"]=sidecar
            elif op=="status" and not command:
                aid,page=status_delivery(link.call("managed_status"),aid,verifier)
            elif isinstance(op,str) and op in SPECS:
                method,required,optional = SPECS[op]
                if not required<=command.keys() or not command.keys()<=required|optional:
                    raise ValueError("Unexpected command parameters")
                if op=="publish_artifact" and len({"path","text","content_base64"} & command.keys())!=1:
                    raise ValueError("Supply exactly one artifact source")
                if op=="get_operation" and (("operation_id" in command)==("request_id" in command)):
                    raise ValueError("Supply operation_id or request_id")
                if op in {"exec","exec_command","call_mcp_tool"}:
                    original={"exec":{"code"},"exec_command":{"cmd"},"call_mcp_tool":{"server","tool"}}[op]
                    source={"exec":{"code"},"exec_command":{"cmd","workdir","shell","login","tty","pipe_input","cols","rows","timeout_ms"},"call_mcp_tool":{"server","tool","environment_id","arguments"}}[op]
                    if "patch_from" in command:
                        if source & command.keys() or not isinstance(command.get("request_id"),str) or not command["request_id"].strip():
                            raise ValueError("patch_from replaces original arguments and requires a fresh explicit request_id")
                    elif not original <= command.keys():
                        raise ValueError("Supply original arguments or patch_from")
                if op in NEW_REQUEST and not (op=="view_image" and "message_id" in command):
                    command.setdefault("request_id",str(uuid.uuid4()))
                if aid is None and op not in {"disconnect","report"}:
                    raise RouteContractError("Not assigned. Poll the application inbox first.")
                try:
                    response = link.call(method, **command)
                except (LocalTransportError, OSError, TimeoutError):
                    if op!="send":
                        raise
                    # A lost receipt is not a disconnect, failed append, or new steering clearance.
                    emit({"outcome":"unknown","request_id":command["request_id"],
                          "next_action":"poll_inbox_before_retrying_same_request"})
                    continue
                sidecar = steering_inbox(response, aid)
                if sidecar is not None and verifier is not None:
                    verifier.delivered_sidecar(sidecar, aid)
                if response.get("isError"):
                    error = (response.get("structuredContent") or {}).get("error") or {}
                    if sidecar is not None or error.get("code") == "steering_required":
                        out = {"op":op,"error":error}
                        if sidecar is not None:
                            out["steering_inbox"] = public_fields(sidecar)
                        emit(out)
                        continue
                page = dict(result_content(response, method))
                page.pop("steering_inbox", None)
                attached_indices = {item["content_index"] for item in
                                    (sidecar or {}).get("artifact_blocks", [])}
                if op == "read_artifact":
                    for i, part in enumerate(response.get("content", [])):
                        if i in attached_indices:
                            continue
                        if (isinstance(part, dict) and part.get("type") == "image"
                                and isinstance(part.get("mimeType"), str)
                                and isinstance(part.get("data"), str)):
                            page["image"] = {k: part[k] for k in ("type", "mimeType", "data")}
                            break
                if op in {"view_image", "write_stdin", "preview_ui"}:
                    for i,part in enumerate(response.get("content", [])):
                        if i in attached_indices:
                            continue
                        if part.get("type") == "image":
                            page["image"] = part
                if page.get("assignment_released") is True:
                    aid = None
                if sidecar is not None:
                    page["steering_inbox"] = sidecar
            else:
                raise ValueError("Unknown or malformed JSON command")
            emit({"op":op,"result":public_fields(page)})
            if (page.get("next_action")=="stop_local_wait"
                    or page.get("local_session")=="disconnected"):
                return
        except (ValueError,TypeError,KeyError,RecursionError) as ex:
            # User framing/schema must not tear down the agent or echo input.
            if isinstance(ex,ConnectTargetBlocked):
                emit({"error":{"code":"connect_target_blocked","message":str(ex)}})
            elif isinstance(ex,RouteContractError):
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
        args=handoff_connect_args(handoff)
        if args["accept_role"]!="worker":
            raise ValueError("This worker CLI only accepts Worker handoffs")
        link = LocalMcp(handoff["url"],trace_status=opts.trace_status)
        link.initialize()
        credentials, auth, aid = connect_runtime(link.call,**args)
        link.connect_hints=dict(args,agent_ref=credentials["agent_ref"],slot_id=credentials["slot"])
        ready = {"event":"ready",**public_fields(credentials)}
        if verifier is not None:
            verifier.route = {k:credentials.get(k) for k in ("device_id","app_instance_id")}
            verifier.route["recipient_role"] = credentials.get("role")
            if aid is not None:
                verifier.delivered(credentials,aid)
        del credentials, handoff
    except ConnectTargetBlocked as ex:
        emit({"error":{"code":"connect_target_blocked","message":str(ex)}})
        return 2
    except ConnectOutcomeUnknown:
        emit({"error":{"code":"connect_outcome_unknown","message":"Do not replay; reconcile this exact agent with the owner."}})
        return 3
    except LocalTransportError as ex:
        emit({"error":{"code":"mcp_preflight_failed","http_status":ex.status,
                       "message":"MCP initialization failed before authenticating the agent."}})
        return 2
    except (ValueError,OSError,TypeError,RecursionError):
        emit({"error":{"code":"bootstrap_refused","message":"Check the private local handoff or reconcile with Dot."}})
        return 2
    emit(ready)
    serve_commands(link,auth,aid,verifier)
    return 0


if __name__ == "__main__":
    sys.exit(cli())
