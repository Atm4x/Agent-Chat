# Agent Chat local Worker transport

Prefer direct MCP if the authorized host provides it. Otherwise use the
versioned, standard-library-only local client: **tools/agent_chat_worker.py**
(Python 3.10+). The controller provisions that trusted source independently
of MCP, just like the separate verifier JS bundle and its reviewed digest. Agent Chat does not install a client into Codex or launch models.

## Verify owner messages on the exact Worker route

An Agent Chat proof and a result marked signed by MCP are not their own trust
anchor. Obtain the owner's current public fingerprint and the verifier (or
its reviewed digest) directly from a trusted controller/host, independently
of this MCP server. A matching fingerprint advertised by Agent Chat is a
cross-check, not how you choose the pin.

* **Direct MCP on Dot:** use the verified native single-call ES256/RS256 route in
  [MANAGED_VERIFIER.md](MANAGED_VERIFIER.md#native-dot-worker). Codex
  is only the existing MCP bridge. This does not register a new server.
  If the runtime or algorithm is unsupported, use the independently trusted
  host pipe below when provisioned, or report the gap before acting.
* **Trusted local pipe:** a controller/host that already owns the private
  Worker bootstrap may provision the verifier and public pin following
  [MANAGED_VERIFIER.md](MANAGED_VERIFIER.md#trusted-local-worker-pipe).
  Issue `verify_owner` for the delivered message ID. The transport sends the
  exact payload and proof to the independently pinned verifier privately.
  A response with `checking:true` is retryable, not a rejection. Retry the
  same message after correcting the prerequisite; only set
  `finalize_unavailable:true` once the supported verifier path cannot be reached.
  This option is not a tool automatically provided by direct Codex MCP.

Act on a clear verified current instruction subject to the existing tool and
host policies. A rejected or unavailable proof cannot establish authorship.
For a real compatibility check, use a fresh exact Worker and a distinct test
chat on the real Agent Chat instance. The owner sends a harmless valid signed
item and an unsigned control; the real model verifies the first, treats the second as ordinary unsigned content, and reports via Agent Chat. Record only verdicts and the
route used. A synthetic pipe fixture or a standalone model checking its
output does not establish that the real Worker has the route.

## Reconnect, work turns and deliberate stop

A confirmed MCP transport loss leaves the active work session open in a waiting
state. Any local process can call `managed_reconnect(slot_id?, ...)` to reattach
to that slot; the previous transport is fenced, while the same work turn, chat
environment and operation receipts continue. No owner confirmation, continuity
header, identity proof or owner message is required. There is no forced idle timeout:
a later reconnect resumes the session, and an explicit new connect/reconnect to the
slot replaces the old transport when needed.

Work tools run even outside an active work turn. Such calls are recorded and return
an `outside_work_warning`; pass `outside_work_aware=true` to acknowledge and silence
it. Tools are limited only by the active chat environment (profile, workspace,
write policy, timeout), never by a signed owner task.

`managed_disconnect(disconnect_reason="stop_turn")` (or `host_ending` during work)
stops only that local work turn, closes its display as cancelled and fences the
transport. The response distinguishes running operations from the stopped logical
turn. In-flight operation receipts are not rewritten or replayed; unknown outcomes
still require reconciliation.

## Возобновление и остановка локального хода

При потере MCP-связи активный ход переходит в ожидание, но не завершается. Любой
локальный процесс может вызвать `managed_reconnect(slot_id?, ...)` и продолжить тот
же ход, чат и квитанции операций. Подтверждение владельца, continuity-заголовки,
доказательство личности и owner-сообщение не требуются. Ожидание ограничено примерно
10 минутами, после чего ход истекает и можно начать новый через
`managed_start_work(chat_id?)`.

Рабочие тулы доступны и вне активного хода: вызов записывается и возвращает
`outside_work_warning` (подавляется `outside_work_aware=true`). Ограничения — только
среда активного чата: профиль, workspace, write-policy, таймаут.

`managed_disconnect(disconnect_reason="stop_turn")` (также `host_ending` во время
работы) останавливает локальный ход, но не заявляет об остановке процесса хоста.
Квитанции и неизвестные результаты сохраняются; нельзя повторять неизвестные эффекты.

## Use direct MCP in local Codex

In Agent Chat on Windows, use **App settings → Codex MCP → Configure**.
Configure merges only the canonical `mcp_servers.agent_chat` entry in the
local Codex TOML profile; it does not start Codex or a model. The MCP route
is `http://127.0.0.1:8765/mcp`. The app distinguishes that configuration from
a real client handshake. A Worker must be independently enrolled and authenticated; access to the MCP endpoint is not identity.
This connector alone is not an environment permission or an independent
verifier. Do not tunnel or publish the loopback route. For actual Dot Worker
verification use the native path above; local Codex stdio discovery is not
evidence that a Dot subagent sees a second MCP server.

## Start one client per MCP transport

A new process calls **managed_connect()** with optional model (default unknown),
slot_id and agent_name. Omitting slot_id selects the first free slot; an explicit
slot_id attaches to that slot and fences any previous transport. Any local process
may occupy any slot; no identity proof, owner confirmation, enrollment or continuity
header is required. A reserved chat binds to the slot's active session.

After transport loss, any process calls **managed_reconnect(slot_id?, model?,
agent_name?, wait_ms?)** to reattach to a slot with an active work session. The
previous transport is fenced; the same active turn, chat environment, assignment and
operation receipts continue. If no resumable session exists, use `managed_connect`.
There is no forced inactivity timeout; a stale session is replaced by a new connection
to the same slot.

The isolated, stateful HTTP transport retains idle sessions for up to 60 minutes
rather than RMCP's five-minute default. Agent Chat does not restore model inference
or attest external host lifecycle.

An in-flight inbox can outlive the assignment that admitted it, for example
when a final reply releases that assignment. The server returns an empty
`assignment_changed` event, not a transport failure. Resume polling on the
same MCP connection; the next explicit inbox or a status response with an exact delivered sidecar may bind and deliver a new assignment.
The adapter exposes piggybacked `steering_inbox` under a successful result or
alongside the original error, including validated typed attachments. These
messages enter the same private verifier cache as ordinary inbox delivery.
They still require the independent proof check and exact verdict. A notice
without a sidecar still needs an inbox read.
Status, activity, and successful signature reports deliver pending inbox items immediately under the same sidecar. Status can admit a newly assigned delivery on a previously available session. The private verifier merges sidecars from checking and the terminal report, returns their public messages and typed attachment blocks without leaking proofs, and keeps checking the exact requested item. Repeated unacknowledged deliveries are normal; merge by message ID and revision. No separate inbox call is necessary when a sidecar contains the item.


- The trusted host launches this script with **--private-stdin** and a
  redirected anonymous **pipe**, not a file or an interactive terminal. Through
  the pipe it sends a single newline-terminated UTF-8 JSON object with **url**,
  **role** (worker), and optional **model**, **slot_id**, **agent_name**,
  **agent_ref**. No identity secret is provisioned. The transport session ID
  remains private in memory.
- If a PTY is necessary for the command lane, pass **--handoff-pipe N** with
  an exclusive inherited anonymous pipe for the private bootstrap. On Windows
  N is the inherited **HANDLE**; on POSIX it is the inherited **fd**.
  Use a host with explicit handle inheritance. This pipe is read once and
  closed. Stdin then carries ordinary newline-delimited UTF-8 commands, not
  masked input. Use at most one active inbox poll and collect PTY output at
  most every 5 seconds. Prefer piped one-shot/direct MCP where supported.
- The script accepts only the supplied loopback HTTP endpoint. No proxies
  or redirects. It forwards coding requests to Agent Chat for execution. A lost
  connection acknowledgment after **managed_connect** is unknown; reconcile with
  the exact agent. Other commands use the confirmed MCP session and never include
  run_id, runtime_token or assignment_id. If the transport is lost, the private
  pipe command `{"op":"reenter"}` probes status first, and the adapter can call
  `managed_reconnect` on a new validated transport to reattach to the slot's
  active work session. The previous transport is fenced; same run, assignment,
  chat and active turn continue. No owner Restore or continuity secret is required.
  A timeout or unknown receipt does not prove the old session is gone. Do not
  replay uncertain effects. Classic stateful Streamable HTTP is required here;
  a stateless transport without per-session binding fails closed.
- **ready** already contains the first exact inbox when available. Start
  processing that delivered page directly. If there is no message, issue a
  bounded **inbox** call. The exact assignment is checked against the response;
  stale or foreign assignments never inherit old chats or permissions.

Inbox replies retain `result.messages` and may add `result.artifact_content`
(the MCP index manifest). The private Worker reply also supplies
`result.artifact_blocks` for validated, available blocks: each record has
`message_id`, `revision`, `artifact_id`, and the corresponding `block`.
Use the typed blocks as tool evidence before work on the attachment, not as
a new user turn or acceptance; do not log the pipe or put its data in argv.
A client may not expose all media types. When needed, resolve a missing or
`resource_link` block with the existing scoped `read_artifact` command, not
an OS or network fetch of the `agent-chat-artifact://` reference. Inline eligibility includes
PNG/JPEG/WebP (fully decoded, up to 2048 px per axis), PCM WAV, and
recognized inert UTF-8 text. Other formats remain references; valid audio
content does not imply host audio understanding. Inline source limits are
256 KiB for media and 24 KiB for text, with at most 512 KiB extra encoded
content/manifest budget and a 4 MiB serialized inbox tool-result cap.

## Working folder and Host access

After the first real inbox message, use `managed_get_project_context` once. Typed tools
see the active chat's selected project or the dedicated `.chatagent/workspace`, never the
app's current folder or a user's entire account. Missing from this folder is not missing
from the PC. Use a separately approved native workspace only if the task permits that
route; otherwise ask once for the exact repo path or its binding.

For `managed_shell=false`, check `managed_shell_profile`. The owner can turn on Local
commands in this chat's folder menu > Access. The profile persists across tasks, slot
reconnects and app restarts in this chat only. It does not transfer to a changed working
folder or override project writes being forbidden. Tools need no signed instruction or
`owner_message_id`; the active chat profile and actual platform checks are the limits.
Shell execution is not a read-only tool. For repository work use the normal shell
workflow (rg, bounded UTF-8 Get-Content, Git history); use typed file tools when
appropriate. Revocation fences future effects and inputs but does not roll back a
running process.

## Coding and steering

For compound tasks use **exec** with an async JavaScript body and **wait** with the returned cell_id. Node.js 22.15 was tested. Use **list_mcp_servers**, **list_mcp_tools**, **tool_search**, **list_mcp_resources**, **list_mcp_resource_templates**, **read_mcp_resource** and **call_mcp_tool** for configured Codex MCP servers. See CODEX_TOOLS_SPEC.md for the full contracts.

File commands use the active chat's authorized workspace and take workspace-relative paths.
`apply_patch` takes only the patch (no `owner_message_id` or signature argument).
`exec_command` takes the command and optional execution arguments; the active chat's
**Local commands** profile, workspace, write policy and timeout are the only limits.
External MCP uses the same active chat environment. A slot can be connected or reconnected
by any local process; no owner message or identity proof is required for tools. The starting folder
is not an OS sandbox; selecting ConPTY does not change permissions. Start with
`"output_cursor":{"stdout":0,"stderr":0}`. Observe the returned operation_id using
`get_operation` with the last processed `next_output_cursor`; reserve `write_stdin` for sending input. Each sample returns bounded raw byte windows in `output_delta.stdout.data` and `output_delta.stderr.data`; the omitted cursor means byte zero. When confident Unicode decoding requires transcoding (including mixed UTF-16 and UTF-8), `text_projection.text` is a readable sidecar with original byte offsets. `encoding` and `data` always retain the original bytes; ambiguous or binary output remains base64. Follow `next_action` until done or truncated; stop on steering. Default `max_output_tokens=10000`
uses a byte estimate capped at 32 KiB of raw output per sample, not a tokenizer.
Cursor windows are independent lossless UTF-8/base64 streams. Poll retries
use the last committed cursor; there is no server-side consumption.
`has_more_output` can remain true after settlement. For a stream exceeding the
2 MiB archive prefix plus its rolling 256 KiB suffix, `start_offset` and
`dropped_bytes` identify skipped bytes. `capture_limited` and `limitation`
describe gaps or retention failures. Poll time, operation elapsed time, queue delay, actual process age and age of last output are separate fields. The optional stderr_preview decodes recognized bounded CLIXML but never replaces raw captured bytes.
Use `yield_time_ms:0` for a snapshot, not a spin loop. Omit the cursor only to read from byte zero. Do not retry
nonempty input. Shell operations default to separate pipes; set pipe_input
for stdin without changing that. Explicit tty:true starts a Windows ConPTY
only when supported and separately authorized; output becomes a combined VT
stream. Windows managed commands use private Job containment for default pipes
and ConPTY. Use resize or cancel only on the exact tracked operation. Separately,
get_plan and update_plan are conversation metadata, not automation.
Cargo JSON mode can return structured diagnostics while retaining raw streams.

Independent canonical workspaces run shell commands and patch effects
concurrently by default. Equal or ancestor/descendant roots share the default
serial effect lane; an existing explicitly configured `host_parallel` profile
can still allow shell-shell overlap in that workspace (not patch-shell overlap).
No per-chat opt-in is needed. `managed_shell_schedule_scope=overlapping_workspace`
and `managed_shell_independent_workspaces=true` report the policy; the `host`
versus `host_parallel` mode reports the existing same-workspace override.
Unknown/unscoped effects retain conservative global exclusion. Each Worker slot/run has its own existing 24 effect and 8–32 read permits, and 64 queued receipts, even if another slot uses the same workspace. The former unrelated global 2048 backlog is removed; the 64 per-slot bound remains.
Process isolation/OS resources are separate: Full commands can access paths
outside their starting root, shared caches, system state and devices. Do not
run conflicting commands against shared resources concurrently. The scheduler
does not infer effects from shell text or establish a sandbox. Per-process
execution timeout begins when the command runs; the independently bounded
queue deadline and exact lease/epoch/profile/stop checks remain.
A previously accepted queued operation does not expire merely from stale UI
presence; a closed transport or changed runtime profile/lease still prevents launch.

Check **steering** after every response. A wait can return early without
canceling admitted work. Where possible, keep a separate authenticated inbox
poll while awaiting a long operation (one inbox poll per Worker); accept through the terminal verdict only
after actual delivery and processing. If the owner changes course, replan and
never replay stale operations. The timeline only shows Agent Chat's own
receipts and output, not host-native Dot or Codex activity.

## JSON command frames

Send one JSON object including a final LF (CRLF is also accepted). Escape
embedded newlines and quotes normally. No credentials or manual assignment IDs
belong in command frames. Unknown, malformed, oversized, or invalid UTF-8
frames get a typed local error without exiting; follow the result of each
command before sending the next. The output is one UTF-8 JSON object per line.

Examples, no credentials:

    {"op":"inbox","wait_ms":60000}
    {"op":"report_signature_check","message_id":123,"expected_revision":1,"signature_state":"checking"}
    {"op":"report_signature_check","message_id":123,"expected_revision":1,"signature_state":"unsigned"}
    {"op":"request_owner","message_id":123,"request_id":"b2b75988-7259-4e55-b248-ef8cfcfd372e"}
    {"op":"verify_owner","message_id":124}
    {"op":"send","kind":"final","jsx":"<Document><Text>Done.</Text></Document>","reply_to":{"message_id":124,"revision":2},"finish_through_message_id":124,"request_id":"reply-124"}
    {"op":"inbox","wait_ms":60000}

Other typed commands: status, history, report, context, read, patch,
get_operation, attachment, disconnect, quit. This is a Worker client, not a Leader or
controller. The client does not dispatch or authorize work based on incoming
text. Ask for Windows Hello only through the typed identity request. Verify
the new ordinary signed message with the independent verifier and owner
fingerprint relayed by Dot, as described in [MANAGED_VERIFIER.md](MANAGED_VERIFIER.md).
Delivery and verification are distinct. A verified verdict records the exact message revision as owner-authored; unsigned or unverified content is ordinary conversation. Neither a verdict nor an unsigned message grants or blocks tool access: the active chat environment is the only tool limiter.
Use a stable request ID for exact intended retries; after an uncertain
side-effecting reply, check context/status rather than replaying it.

An exact final receipt with **assignment_released=true** returns the
same runtime to application listening for 15 minutes. When a queued follow-up
exists, the existing assignment stays bound and the next inbox handles it.
On the typed **app_closing** event this client exits locally without reconnect
or a claimed host stop. It cannot wake a host after the inference turn ends.

If a separate PowerShell HTTP transport is used, start each process or script
with **$ProgressPreference = 'SilentlyContinue'** before the first
**Invoke-WebRequest**. Do not change profiles or suppress errors. The
credential-free probe **tests/pwsh_transport_probe.py** can check the current
ConPTY host; it is not needed for the Python client.

## Reviewing filesystem changes in the desktop app

Open **File changes** in the chat header. Choose a recorded operation, then a
file. The native diff supports one-column and side-by-side views. The line
numbers refer to the recorded preimage/postimage, not the current workspace.
Browsing a diff does not modify files.

- **Patch** uses the durable before/after record of the managed patch. An
  attempted but unconfirmed write is marked and does not display its planned
  image as a verified result.
- **During command** compares bounded observations of the managed command's
  working directory, inside a repository that is itself within its permitted
  workspace. These are observations, not proof the command (or model) caused a
  change. Concurrent edits may be included. Pre-existing unchanged edits do not
  appear. Writes outside the directory, ignored file categories, unsupported
  files and changes that were made and undone between observations are outside
  this coverage. No extra command execution or Git checkout occurs.
- The observer skips links, hidden and common generated directories, names with
  sensitive markers and protected paths, but does not filter by file extension. It reads at most 1,024 eligible
  files/4,096 entries, 96 KiB per file, 12 MiB and a 220 ms soft sampling window
  per observation. The recorded text budget is 1 MiB per command; unsupported
  or sensitive-looking changes can appear without a textual preview; text eligibility is validated from the bytes, not the name. Only
  changed previews are retained, for at most 64 commands locally. This is not a
  credential scanner: avoid embedding secrets in otherwise ordinary source.
- Commands executed outside Agent Chat, including native host tooling, are not
  observed. The panel does not revert commands or any past chat message.

To search a settled log without replay, `get_operation(operation_id, output_find="FAILED|error", output_find_mode="regex", output_find_context=5)` returns byte offsets and bounded context. Match completeness is independent of context/capture limits.

The experimental `dap` pipe command forwards `managed_dap`: required typed action, optional project/timeout_ms/wait_ms/yield_time_ms/request_id. Same Full environment profile as the direct route. See [experiment setup](MANAGED_DAP_EXPERIMENT.md).

The `lsp` pipe command forwards the typed `managed_lsp` batch with required `server` (rust-analyzer or clangd) and `queries`; optional `project` selects a checked local directory; omit it only if the chat has a selected project. An already authorized Full host with no selected project can use an explicit absolute project directory without changing the chat; an existing selected/enrolled workspace still bounds that target. Position queries require `path`, `line`, `column_utf16` (zero-based UTF-16; never `column`); workspace_symbols requires `query` without position, diagnostics `path` without position. References support optional `path_prefix`, `limit` 1–64 and returned `next_cursor` as `cursor` on a new request_id with identical arguments; inspect `page_complete` and `complete` separately and restart on stale_cursor. Inspect unfinished operations with `get_operation`. Requires Full and never applies rename edits or accepts arbitrary executable paths. Backend readiness is established by actual requests, not a preflight promise.

### Direct host coding receipts

The canonical, executable EN/RU client template lives in [managed_pool](../../skill_sections/managed_pool.md#preserve-the-original-operation-receipt--сохраняй-первичный-receipt) and is emitted by `read_chat_skill(section=managed_pool)`. Always use the actual supported MCP route; the outer host SDK may omit structuredContent even when Agent Chat has an operation receipt. Emit the original coding receipt/error or safe text fallback before storing a compact JSON snapshot. Keep the explicit original request ID, operation ID when present, isError, status and next action; omit private routing/proof material. If the receipt is incomplete, reconcile with read-only managed_get_operation by original ID in the exact assignment; do not repeat or rephrase the effect or route around a refusal. The template is for the outer SDK envelope; Agent Chat's nested Code Mode returns operation payloads directly. No external runtime or authorization semantics are changed.

A confirmed MCP session DELETE fences that exact local transport without claiming the external host is stopped. An abrupt transport loss without DELETE cannot be distinguished from transient TCP reconnection until its heartbeat is stale. If the first connect response is lost but the same MCP session survives, query `managed_status` there before taking another action.


The private pipe `publish_artifact` command accepts a plain `filename` and
exactly one of `path`, `text`, `content_base64`. Prefer the existing authorized
workspace-relative `path` for generated files; canonical absolute paths within that workspace, or outside it only under existing Windows Full access without a selected/enrolled project, also work. The tool registers a local reference with exact hash, not a byte copy or serialized payload. Keep the source unchanged and available; missing or changed references cannot be read as the prior artifact. Inline bytes without a source file are stored once as an app-owned local object. The private pipe
and MCP HTTP request are bounded independently; do not upload large file
bytes through either. The returned artifact ID can be attached through
`send` with `artifact_ids`. Original reads use bounded pages and
`next_byte_offset`; metadata-only preview does not load an opaque original.

### Slot reservation and active sessions

A slot is an attachment point; a chat reserves it only for its active work session. Starting
work in a chat (`managed_start_work(chat_id?)`) or taking a slot for a reserved chat replaces
any previous reservation. Reconnect resumes the same active session and work turn; the old
transport is fenced. Any local process may occupy a slot; names, slots and reservations are
never identity credentials or tool permissions.

Message signatures exist only for verifying that a message was authored by the owner. They
are not required for tools, assignment, plans, goals or reconnect, and no `owner_message_id`
argument is accepted by tools. The optional verification contour remains
`managed_report_signature_check` plus an independently trusted verifier/pin. A signature
proof does not grant or limit access; the active chat environment is the only tool limiter.

### Independent presentation lifecycle

`managed_start_work(chat_id?)` starts or returns the active work turn and may switch the slot to a chosen chat, inheriting that chat's environment. A normal final closes the turn; transport loss pauses it and `managed_reconnect` resumes it; a new connect/reconnect to the slot replaces a stale session. `managed_update_plan` has a distinct durable plan ID and revision; `expected_revision` and `request_id` are optional and any agent may target any existing chat. Plans, goals and work turns are presentation/organization metadata, not execution grants; only the chat environment limits tools.
