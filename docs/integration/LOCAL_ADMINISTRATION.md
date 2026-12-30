# Local administration and harness contract

Agent Chat is a local transparent harness for agents. It does not infer a ChatGPT, Dot or
other controller identity from its loopback connector. Configure the local Agent Chat MCP
entry once and reload its tool catalog. Never expose the loopback service directly to a
network.

## Unsigned local administration

Any connected local MCP process may call `managed_admin_action` while Agent Chat is running.
There is no administration key, enrollment approval, challenge, nonce, grant, signed envelope,
device binding or runtime-identity requirement. Supply one `action` and an exact `parameters`
object. Unknown fields, including legacy `grant_id`, are rejected by the action's parameter
allowlist.

Every write action requires a UUID `request_id`. Repeating the exact action and parameters with
the same `request_id` returns the recorded receipt. Reusing that ID for a different action or
parameters is rejected. Existing chat liveness, revision, assignment, operation and resource
guards remain in force. Administration can change local Agent Chat state, manage identities
and assignments, and record local lifecycle metadata. It cannot execute shell commands, launch
or stop a real host, widen project/OS access or replace platform approvals.

- **Reads:** `snapshot`, `list_chats` (`before_chat_id?`, `limit?`, `include_archived?`),
  `open_chat` (`chat_id`), `history` (`chat_id`, `before_id?`, `limit?`), `get_settings`
  (`chat_id`), `get_app_settings`, and `find_repository` (`chat_id`, `name`). These are
  transactional SQL reads and require no `request_id`.
- **Chats and settings:** `create_chat` (`request_id`, `title`), `update_settings` (`chat_id`,
  `request_id`, `expected_revision`, plus explicit title, project, command-profile, write-policy
  or shortcut changes), `archive_chat` (`chat_id`, `request_id`, `archived`), and `delete_chat`
  (`chat_id`, `request_id`, `confirm_delete=true`). `set_orchestrator` (`request_id`, `enabled`)
  toggles optional Leader nomination. Desktop builds also accept `update_app_settings` with
  exactly one of `language` or `notification_sound`, plus `request_id`.
- **Identities and assignments:** `enroll_agent` takes `request_id`, `agent_ref`, `role`,
  `model` for explicit metadata registration. It creates no runtime or secret. `adopt_agent`
  takes `request_id`, `agent_ref`, `previous_run_id`, `previous` (completed/stopped/absent)
  with the existing historical settlement guard. Neither action binds a transport. `release_assignment`
  takes `request_id`, `run_id` and `assignment_id`. `request_local_stop` takes `request_id` and
  `run_id`. `free_slot` takes `request_id`, `run_id` and optional `confirm_local_only`.
  `select_recipient` takes `chat_id`, `run_id` and `request_id`, selects an exact connected
  runtime, and returns its assignment and next inbox revision. It does not sign messages or
  change host permissions.
- **Removed legacy actions:** `request_session_change`, `cancel_session_change`, `record_host`,
  `stop`, `settle` and `restore` were removed from `managed_admin_action`. They belonged to the
  old external-host handoff/session-change machine, which is replaced by `managed_reconnect` and
  ordinary local `free_slot`/`request_local_stop`. No administration action starts or stops a
  real host.

## Slots, chats and reconnection

A process calls `managed_connect(model?, slot_id?, agent_name?, wait_ms?)` on the local MCP
route. Omitting `slot_id` selects the first free slot; an explicit `slot_id` attaches to that
slot and fences any previous transport. Any local process may occupy a slot. No enrollment,
identity proof, owner confirmation or continuity header is required.

A chat is a conversation plus its environment profile (workspace, write policy, command
profile, timeout). It reserves a slot only for its active work session. `managed_start_work(chat_id?)`
starts or switches the active work turn to a chosen chat; the turn inherits that chat's
profile. `managed_send_message(chat_id?, jsx)` and `managed_read_history(chat_id?)` work with
any available chat. User messages from another chat are not injected into the active turn.

After transport loss, `managed_reconnect(slot_id?, ...)` reattaches any process to the slot's
active work session. The previous transport is fenced; the same work turn, chat and operation
receipts continue. There is no forced inactivity timeout; reconnect later or connect again to
the same slot to replace a stale session. Agent Chat does not restore model context or
attest external host lifecycle.

`snapshot` exposes app-scoped identities, occupied slot routes and local metadata. Never treat
`agent_ref` as a credential. The composer exposes one option per current occupied slot,
including offline Workers. Old launch claims and invitation-based replacements no longer
authorize new launches. No administration action starts or stops a host.

## Workspace and environment

A chat project is optional. If the picker is empty, the chat owner's **Access → Workspace** can
set or revoke an explicitly approved shared working folder for projectless chats. No enrollment
means Agent Chat uses only the dedicated default workspace where available, not PC folders or
paths from old shell commands. `managed_read_history(chat_id?)` reads public history of any
existing chat.

Tools take only functional arguments; no tool requires `owner_message_id` or a signature.
Patching, commands and external MCP calls are limited only by the active chat's environment:
workspace, command profile, write policy, timeout and host/platform checks. Shell is off
unless the exact chat/root has an authorized local commands profile. Do not recover a
workspace or access profile from transcripts.

Verify reads the user TOML only. The server UI separately shows whether a recent MCP client
declaring itself Codex initialized this app instance. This is live transport observation, not
client identity authentication or a guarantee that the active Codex thread loaded every tool.

## Message signing

Windows Hello signing exists only for message authorship verification. During one successful
authorization, new owner messages sent from the desktop are signed for up to 24 hours or until
revocation or app exit. An agent may verify an exact message with
`managed_report_signature_check` against the owner's independently supplied public pin and an
independently trusted verifier; see `managed_pool` and `MANAGED_VERIFIER.md`. The signature
proves the message author. It is not a tool permission, no tool requires it, and it never
blocks reading, work, plans or Goals. Agent-authored text is ordinary unsigned content.

The former Ed25519 Dot administration and Dot-signed message system has been removed.
Migration v8 converts historical `dot_delegated` rows to neutral `dot` records, drops legacy
grant/nonce tables and preserves messages and local identity records. Legacy Dot rows are
readable history only and carry no signature or delegated permission.

## Repository work without a project

Agent Chat carries the inbox, public chat history, active work turns and final answers. A Worker
with host-provided coding tools may use the workspace authorized by that host; no Agent Chat
project or folder enrollment is required. `managed_get_project_context.native_workspace`
describes the boundary but does not detect tools or grant permission. A project write block is
a directive not to write the affected project via native tools; Agent Chat cannot enforce or
observe calls that never transit its server. The host enforces its own workspace and approvals.
Native host calls do not satisfy a request for `managed_exec_command`. That tool uses the
active Agent Chat chat profile and cannot borrow native host authorization. A projectless chat
can use its approved profile for the dedicated default folder. Do not treat the default Agent
Chat folder as a list of the host's repositories or bypass an environment denial by switching
tools.

## Project folders

Save several folders per chat in Project. **Add folder** records a shortcut without selecting
it or granting agent access. **Open folder** opens that exact directory in the desktop file
manager. **Use** makes that saved folder the current working folder; **No project** clears the
selection. The selected folder is visibly marked, and other saved folders stay available.

## Execution profiles

Workspace discovery and the initial working directory are different from the executor's
security boundary. Codex project settings are not inherited by an MCP server. In the local
Codex reference, policy modes are distinct from activation of the Windows restricted-token
backend. Agent Chat's Local commands profile is not that backend; a Windows Job Object and a
working directory do not enforce filesystem permissions.

Restricted is the default in new and migrated chats. Without a project or enrollment, the
first authorized managed command prepares the dedicated Windows AppContainer workspace; if
setup cannot safely proceed, the command returns a concrete error and never falls back to the
full executor. A selected project does not enroll its files in AppContainer. Scoped typed file
tools remain a separate capability.

Full Access and Restricted are execution environments, not levels of trust in a message. Tools
are limited only by the active chat environment, workspace, policy and replay fences.
Administration calls are local app controls and do not authorize shell or project effects.

Full Access uses existing Windows-account rights and is not an AppContainer. It neither gains
OS privileges nor replaces mandatory platform approvals. On a projectless chat, MCP `workdir`
remains relative to the app workspace; a permitted command can use an explicitly authorized
absolute path inside the command subject to the actual executor's policy. Typed writes and
commands follow the active profile and need no owner instruction or signature.

## Native connector boundary

The normal installed Codex MCP connection to a loopback server does not carry an authenticated
owner principal. Local connectivity is sufficient for `managed_admin_action` while the app is
running, so protect the loopback listener and never expose it on a network. Connectivity does
not prove message authorship or change platform limits. Message authorship verification remains
a separate optional check against the owner-provided pin.

### Managed execution diagnostics

Use the actual current chat profile and global command timeout from
`managed_get_project_context`; command wait duration is separate from the local process
deadline. A terminal process can still have unread stdout/stderr pages. Drain with the same
operation ID and cursor. Do not retry an uncertain accepted effect. Use independent typed reads
where appropriate; an arbitrary shell command is never classified as read-only by its text
alone. See [CODEX_TOOLS_SPEC.md](CODEX_TOOLS_SPEC.md).

### Correlate one live MCP round trip

Use an authorized runtime on the existing route. For a diagnostic run, start the candidate
Agent Chat under `AGENT_CHAT_STATUS_TRACE=1` with stderr captured in a protected local
diagnostics file (do not capture global verbose/request tracing). This is off by default. Stop
the diagnostic process/unset the variable afterward; there is no runtime switch or transport
proxy. The process emits at most 256 records, with a non-blocking buffered writer that can drop
records under load or on shutdown.

1. On the native agent route, generate a fresh random lowercase UUIDv4 only for diagnostics.
   Record its ID and UTC time just before invoking `managed_status`, and the UTC time and local
   monotonic elapsed immediately after the matching result or timeout. Supply the value as
   `trace_id` alongside ordinary arguments of `managed_status` or `managed_exec_command`. For
   another tool, use the HTTP header if the route supports it; otherwise use the returned
   `local_ref` if native transport preserves result metadata. All tool calls are traced when
   enabled, even without an explicit UUID; unknown caller names are reported only as
   `unknown_tool`. Do not copy other arguments or results into a log. The server echoes
   diagnostic IDs in `_meta["agent-chat/status-trace"]` when the client preserves metadata.
   The UUID in the server record works if the bridge strips metadata.
2. An authorized direct-HTTP comparison can use header `X-Agent-Chat-Status-Trace` with the
   same format (new UUID per attempt). The existing local Worker client supports
   `--trace-status` with its ordinary private pipe bootstrap and emits up to 128
   credential-free JSON records on stderr. This bypasses neither application auth nor endpoint
   policy, but does not traverse the native bridge.
3. Match the client UUID to `correlation` in the server line prefixed
   `agent_chat_status_trace`. A separate random `local_ref` disambiguates retries/duplicate
   client UUIDs; never reuse an ID on purpose. If no caller ID arrived, the local row still
   shows which request it was.
4. The local timeline in monotonic microseconds since server ingress separates body end,
   decoded/dispatched tool entry, app dispatch and status-store duration, result adaptation,
   response headers ready, first body chunk and body end/drop. The gap from body end to tool
   entry includes JSON-RPC decode and rmcp scheduling/dispatch.
5. Compare agent-side elapsed against local ingress-to-body timeline. Across hosts, wall
   timestamps are approximate; measure clock offset/drift or report the residual as
   unattributed. Repeat on the same live logical connection for warm calls.

A direct `managed_exec_command` adds independent `record_kind=operation` rows with the same
`local_ref`, `correlation`, and numeric `operation_id`. Process phase timestamps are monotonic
time since original HTTP ingress. A rejected request has no queue row. A retry of an existing
operation can reference its operation ID but never emits a second queue/start. An early MCP
response can precede later process rows. Queued cancellation is distinct from stopping a
launched process.

Local Codex source: `core/src/mcp_tool_call.rs:2331–2361` selects Apps policy versus user MCP
per-tool/server policy; `codex-mcp/src/server.rs:593` and `config/src/mcp_types.rs:29` resolve
default Auto. In local codex-main, Auto requires approval for a non-read-only destructive or
open-world tool when annotations are absent; this is Codex policy, not Agent Chat admission.
Agent Chat's own catalog annotations are documented in [MCP_TOOL_ANNOTATIONS.md](MCP_TOOL_ANNOTATIONS.md).

Codex **Configure** writes `supports_parallel_tool_calls = true` only for Agent Chat's
recognized `[mcp_servers.agent_chat]` entry, including upgrading a recognized entry where the
flag is absent or false. **Verify** reads the file without changing it and reports that such an
entry needs updating. It does not prove an open Codex process loaded or used the value. No
Codex process is started or restarted. Custom/conflicting entries are left untouched.
