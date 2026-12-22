# Local administration, owner signing and host handoffs

Agent Chat does not infer a ChatGPT, Dot or other controller identity from its loopback connector. Configure the existing local Agent Chat MCP entry once and reload its tool catalog. Never expose this loopback service directly to a network.

## Unsigned local administration

Any connected local MCP process may call `managed_admin_action` while Agent Chat is running. Administration no longer has an Ed25519 key, enrollment approval, challenge, nonce, grant, signed envelope, device binding or runtime-identity requirement. Supply one `action` and an exact `parameters` object. Unknown fields, including legacy `grant_id`, are rejected by the action's parameter allowlist.

Every write action requires a UUID `request_id`. Repeating the exact action and parameters with the same `request_id` returns the recorded receipt. Reusing that ID for a different action or parameters is rejected. Existing chat liveness, revision, assignment, operation and host lifecycle guards remain in force. Administration can change local Agent Chat state, manage identities and assignments, and record host lifecycle reports. It cannot execute shell commands, launch or stop a real host, widen project/OS access or replace platform approvals.

- **Reads:** `snapshot`, `list_chats` (`before_chat_id?`, `limit?`, `include_archived?`), `open_chat` (`chat_id`), `history` (`chat_id`, `before_id?`, `limit?`), `get_settings` (`chat_id`), `get_app_settings`, and `find_repository` (`chat_id`, `name`). These are transactional SQL reads and require no `request_id`.
- **Chats and settings:** `create_chat` (`request_id`, `title`), `update_settings` (`chat_id`, `request_id`, `expected_revision`, plus explicit title, project, command-profile, write-policy or shortcut changes), `archive_chat` (`chat_id`, `request_id`, `archived`), and `delete_chat` (`chat_id`, `request_id`, `confirm_delete=true`). `set_orchestrator` (`request_id`, `enabled`) toggles Leader nominations. Desktop builds also accept `update_app_settings` with exactly one of `language` or `notification_sound`, plus `request_id`.
- **Identities and assignments:** `enroll_agent` and `rotate_agent` take `request_id`, `agent_ref`, `credential_hash`, `role` and `model`. `adopt_agent` takes `request_id`, `agent_ref`, `previous_run_id`, `previous` (`completed`, `stopped` or `absent`) and `credential_hash`. `release_assignment` takes `request_id`, `run_id` and `assignment_id` and is refused while operations or open questions remain. `request_session_change` (`request_id`, `run_id`, `kind=restore|reset`) and `cancel_session_change` (`request_id`, `change_id`, `revision`) manage local replacement requests. `request_local_stop` takes `request_id` and `run_id`. `free_slot` takes `request_id`, `run_id` and optional `confirm_local_only`. `select_recipient` takes `chat_id`, `run_id` and `request_id`, selects an exact connected enrolled runtime, and returns its assignment and next inbox revision. It issues no sender signature, grant or host authority.
- **Host reports:** `record_host` (`run_id`, `host_ref`, `request_id`, optional matching `chat_id`) records an opaque host route reference. `stop` requires that same recorded reference, requests graceful stop when the run is active, and marks the reported host state `stop_requested`. `settle` additionally requires `host_state` (`completed`, `stopped` or `absent`), the `stop_requested` phase, a disconnected run without an active assignment and no fresh runtime heartbeat. `restore` returns the same enrolled `agent_ref` and preferred slot only after a terminal host state was reported for that exact reference. Restore starts no host and issues no credential. Every host report is unverified local data, and missing host evidence is not proof of absence. Never put credentials in `host_ref`.

A new Worker calls `managed_connect(model, slot_id?, wait_ms?)` on the local MCP route. It has no prior chats, queues, grants or Leader privileges. Agent Chat privately returns the app-issued identity credential. Keep it in the intended runtime's private context. Exact re-entry uses `managed_connect(agent_ref, agent_credential)` and the existing role, live runtime and credential checks. Ordinary local enrollment, including explicit `enroll_agent` or `rotate_agent`, needs no signature or approval.

A historical inactive Worker without credentials can receive queued messages at an app-created address before authentication. Those messages remain undelivered. To restore that exact address, independently confirm the exact prior host disposition and call unsigned `managed_admin_action` with `adopt_agent`. The app takes role and model from the old run, refuses to displace an active assignment or unresolved host, and then the intended runtime connects with the newly provisioned credential. The previous-host value is not host attestation.

While the exact local runtime is still live, `managed_connect` rebinds it to the new validated MCP transport session, revokes the old transport binding and invalidates its runtime checks. Across app process loss, existing exact Restore guards still apply. The session, not model-supplied run or assignment arguments, supplies runtime context. Prior history stays separate. A missing connect receipt is not a second launch authorization.

`snapshot` exposes app-scoped identities, occupied slot routes, pending changes and recorded host reports. Never treat `agent_ref` as a credential. The composer exposes one option per current occupied slot, including an offline Worker in reconciliation. A queued route belongs only to the exact identity selected by the owner. Detached historical queues remain available for exact recovery, not for new composer selection.

For actual external host operations, coordinate the host route privately outside Agent Chat. Agent Chat records only the exact reported host state, and neither `record_host`, `stop`, `settle` nor `restore` proves an external launch, stop or recovery. Re-entry requires the supported host's real permissions. Old non-enrolled records cannot authenticate an identity by label or slot and need explicit enrollment.

Use exact `free_slot` and `release_assignment` with their existing guards. Forced local-only confirmation never claims host termination. Cancel an old pending replacement request before freeing a slot. Old launch claims and invitation-based replacements no longer authorize new launches. Existing settings and deletion checks remain exact. No administration action starts or stops a host.

### Workspace, carryover and execution

A chat project is optional. If the picker is empty, the chat owner's **Access → Workspace** can set or revoke one explicitly approved shared working folder for projectless chats. A preexisting chat-specific enrollment remains private to that chat. This is a one-time workspace setup, not per-assignment consent. No enrollment means Agent Chat uses only the dedicated default workspace where available, not PC folders or paths from old shell commands. Use `managed_find_repository` for relative matches inside the authorized root. When a new Worker has received and ACKed the current instruction, `managed_read_history(scope="prior_chat")` returns bounded prior public text from this same chat, not old receipts, private tool input, or permissions.

Only a current verified owner Windows Hello message can supply `owner_message_id` for signed owner work such as typed patching, commands and external MCP calls. There is no signed Dot instruction or administration grant. At effect the server rechecks the exact workspace, command profile, write policy, assignment, revision, acknowledgement and signed-task requirements. Owner message signing does not mint execution permission. Shell is still off unless the exact chat/root already has an authorized local commands profile, and existing host/platform checks still apply. Do not recover a workspace or access profile from transcripts.

Verify reads the user TOML only. The server UI separately shows whether a recent MCP client declaring itself Codex initialized this app instance. This is live transport observation, not client identity authentication or a guarantee the active Codex thread loaded every tool. Existing sessions can reload the MCP catalog in Codex.

### Release acceptance

- Anonymous, wrong key or wrong runtime credential cannot read history or claim another identity.
- Enrollment and queued offline message do not occupy a physical slot. The intended connect returns the exact message and never a foreign assignment. Concurrent duplicate connection is rejected.
- Local administration is accepted only while Agent Chat is running, with exact action parameters and idempotent writes. Retired signed Dot administration tools are not exposed, and their old schema is removed by migration v8.
- Host reports and local phase changes are separate from verified external host state. A stale or unknown external host must not be called stopped, launched or restored.
- Owner Windows Hello signing remains the only message-authorship signature. It is separate from local administration and never substitutes for a current assignment or platform approval. A historical neutral `dot` message is neither a Windows Hello signature nor an instruction with delegated authority.

## Owner message signing

Windows Hello signing remains for trust in subagent conversations. During one successful Windows Hello authorization, new owner messages sent from the desktop are signed for up to 24 hours or until revocation or app exit. The intended Worker or Leader verifies the owner proof against the owner-provided public pin and an independently trusted verifier, as described in `managed_pool` and `MANAGED_VERIFIER.md`. Owner authority comes only from a desktop-origin message. Agent, controller or Dot-authored text is not an owner signature and cannot satisfy a signed owner-task requirement.

The former Ed25519 Dot administration and Dot-signed message system has been removed. There is no Dot key configuration, challenge, grant or signed host-sender tool. Migration v8 converts historical `dot_delegated` rows to neutral `dot` records, drops the legacy grant and nonce tables, and preserves messages and local identity records. Legacy Dot rows remain readable for history only and carry no signature, authority or delegated permission.

## Repository work without a project

Agent Chat continues to carry the inbox, signed instructions, same-chat prior history, steering and final answers. A Worker with host-provided coding tools first uses the workspace already authorized by that host; no Agent Chat project or folder enrollment is required. `managed_get_project_context.native_workspace` describes the boundary but does not detect tools or grant permission. A project write block is still a directive not to write the affected project via native tools; Agent Chat cannot enforce or observe calls that never transit its server. The host enforces its own workspace and approvals. Native host calls do not satisfy a request for `managed_exec_command`. That tool requires the existing Agent Chat Local commands profile and cannot borrow native host authorization. A projectless chat can use its approved profile for the dedicated default folder, but that is not a new grant for an unrelated repository. If it supplies no suitable tool or access to the named repository, report that precise limitation. Do not treat the default Agent Chat folder as a list of the host’s repositories or bypass a denial by switching tools.

## Project folders

Save several folders per chat in Project. **Add folder** records a shortcut without selecting it or granting agent access. **Open folder** opens that exact directory in the desktop file manager. **Use** makes that saved folder the current working folder; **No project** clears the selection. The selected folder is visibly marked, and other saved folders stay available.

## Execution profiles: scope and current limitation

Workspace discovery and the initial working directory are different from the executor's security boundary. Codex's project settings are not inherited by an MCP server. In the local Codex reference, the policy modes (read-only, workspace-write and full access) are distinct from activation of the Windows restricted-token backend, including workspace roots. Agent Chat's existing Local commands profile is not that backend; a Windows Job Object and a working directory do not enforce filesystem permissions.

Restricted is the default in new and migrated chats. Without a project or enrollment, the first authorized managed command prepares the dedicated Windows AppContainer workspace; if setup cannot safely proceed, the command returns a concrete error and never falls back to the full executor. A selected project does not enroll its files in AppContainer. Scoped typed file tools remain a separate capability.

Full Access and Restricted are execution environments, not different levels of trust in a message. Owner message authorship is proven only by the current Windows Hello signature verified against the independently obtained owner pin. There is no separate Dot signature or administrative grant. A fresh signed owner task still requires its exact chat, assignment, workspace, policy, steering and replay checks. Administration calls are local app controls and do not authorize shell or project effects.

Full Access uses existing Windows-account rights and is not an AppContainer. It neither gains OS privileges nor replaces mandatory platform approvals. On a projectless chat, MCP `workdir` remains relative to the app workspace; a permitted command can use an explicitly authorized absolute path inside the command subject to the actual executor's policy. Administration needs no Windows Hello message or signature. Typed writes and commands still require their current verified owner instruction and the active profile.

## Native connector boundary

The normal installed Codex MCP connection to a loopback server does not carry an authenticated owner principal. Local connectivity is sufficient for `managed_admin_action` while the app is running, so protect the loopback listener and never expose it on a network. Connectivity grants no owner-message authorship, signed-task permission or platform authority. Owner-signed instructions still require independent verification against the owner-provided pin.


### Managed execution: diagnosing a live pass

- [x] Advertise and validate the same requested shell timeout range, 1–600000 ms. The current executor rounds the requested value up to whole seconds. A timeout is not a request to wait for that long.
- [x] Report failed instruction binding, acknowledgement, trust, and workspace path separately. `workdir` is workspace-relative in both profiles. Under Full, a command can change directory itself only where the executor and host permit it.
- [ ] Attribute measured end-to-end handoff latency before merging status, inbox, signature or ACK. Loopback and live transport measurements characterize different boundaries; a slow status round trip need not imply slow work inside Agent Chat.
- [ ] Revisit queue visibility if typed reads appear to wait. Loopback proved the read lane can complete while the shell effect lane is busy; this does not explain an individual live wait. Do not infer that arbitrary PowerShell is read-only.
- [x] Document the output contract: a process can be terminal while unread stdout/stderr pages remain. Read the same operation with `next_output_cursor` until `has_more_output` is false; do not start a second command to fetch the tail.
- [ ] Evaluate continuity across planned restarts separately. An exact reconnect to a still-valid session is not the same operation as Restore after the session is lost. A replacement needs verified prior host disposition and the independently provisioned enrolled agent credential; never replay effects or treat unknown host state as terminal. The intentional Codex update in the reported pass is not evidence that Agent Chat lost a result.


### Balanced DIARAL benchmark

One live DIARAL, Windows PowerShell 5.1 without profile: 12 native/managed pairs, four per scenario, alternating call order. Output was identical and 24/24 calls exited 0. Median agent-observed wall time (seconds):

| Scenario | Native | Managed |
|---|---:|---:|
| Short echo | 0.89 | 12.91 |
| Hash Cargo.toml and read HEAD | 0.97 | 11.00 |
| Sleep 1.2 s, early poll | 2.09 | 11.44 |

Useful work was 128/113 ms (native/managed) and 1.253/1.248 s for the timed scenarios; Agent Chat queue was 5–11 ms. First response took 8.7–10.3 s; three ordinary `managed_status` calls took 8.0–8.3 s. Short managed commands with stdout required a second call in that experiment. The no-stdout single-call control was 2.0–2.5 s outside vs about 0.26 s inside Agent Chat. Initial signature/ACK/profile work was about 14 s and is not included in the table. Earlier local-loopback status was 3–4 ms. These are separate observation boundaries, not evidence that a specific bridge or application function caused the gap.

- [x] Opt in to `managed_exec_command(wait_until="exit")` for short noninteractive commands. The first call waits for completion, steering, cancellation or the existing `yield_time_ms` deadline, not the first output byte. It does not extend the process timeout. This mode returns bounded stdout/stderr deltas from zero by default; if it returns before completion or reports more output, poll the same session/operation with the returned cursor. The default `output` mode is unchanged for interactive and long work.
- [x] Copy reply text from the Agent Chat message row. The visual reveal does not change the copied text.
- [ ] Obtain synchronized measurements on both sides of the actual native MCP bridge before attributing the live slowdown. The isolated status fixture reports direct Store, status handler, app ingress-to-response-headers and full loopback client timings, with cold MCP initialization separated from warm calls.

### Correlate one live MCP round trip

Use an authorized runtime on the existing route. For a diagnostic run, start the **candidate** Agent Chat under `AGENT_CHAT_STATUS_TRACE=1` with stderr captured in a protected local diagnostics file (do not capture global verbose/request tracing). This is off by default. Stop the diagnostic process/unset the variable afterward; there is no runtime switch or transport proxy. The process emits at most 256 records, with a non-blocking buffered writer that can drop records under load or on shutdown.

1. On the existing native agent route, generate a fresh random lowercase UUIDv4 **only** for diagnostics. Record its ID and UTC time just before invoking `managed_status`, and the UTC time and local monotonic elapsed immediately after the matching result or timeout. Supply the value as `trace_id` alongside the ordinary authorized arguments of `managed_status` or `managed_exec_command`. For another tool, use the HTTP header if the route supports it; otherwise use the returned `local_ref` if native transport preserves result metadata. All tool calls are traced when enabled, even without an explicit UUID; unknown caller-supplied names are reported only as `unknown_tool`. Do not copy the other arguments or result into a log. The server echoes the diagnostic IDs in result `_meta["agent-chat/status-trace"]` when the client preserves metadata. The UUID in the server record also works if the bridge strips metadata.
2. An authorized direct-HTTP comparison can instead use header `X-Agent-Chat-Status-Trace` with the same format (new UUID per attempt). The existing local Worker client supports `--trace-status` with its ordinary private pipe bootstrap, and emits up to 128 bounded credential-free JSON records on stderr. This comparison bypasses neither application auth nor the endpoint policy, but it does not traverse the native bridge. Its "send" means immediately before calling urllib, not bytes observed on a NIC. Client HTTP headers and matching decoded reply are separately observed.
3. Match the client UUID to `correlation` in the server line prefixed `agent_chat_status_trace`. A separate random `local_ref` disambiguates retries/duplicate client UUIDs; never reuse an ID on purpose. If no caller ID arrived, the local row is still useful but does not prove which agent request it was. Correlate the `record_kind=end` row for the full timeline; an earlier `ingress` (explicit header) or `tool_enter` row can still locate a timed-out request with no final row. If header and argument conflict, the decoded/final rows discard both rather than guessing; link the early header observation by `local_ref` only. Local HTTP errors before MCP dispatch are visible with a valid explicit header, not sprayed for every unrelated failure.
4. Read the local timeline in monotonic microseconds since server ingress at the Hyper HTTP request callback (after network and HTTP header parsing). It separates request body end, decoded/dispatched tool entry, app dispatch and status-store duration, tool-result adaptation, response headers ready, response first chunk handed to the HTTP-body consumer and local body end/drop. The gap from body end to tool entry includes JSON-RPC decode **and** rmcp session scheduling/dispatch; the vendored transport exposes no independent queue/decode boundary. Headers and the first body chunk can precede tool entry (for example, an SSE prelude); neither identifies the matching result. Tool adaptation to local response-body end can bound the combined serialization/body-production interval for a completed response, but the observer does not parse the response or identify the matching result chunk. Body readiness/end is not socket flush, remote arrival, or a peer ACK. An aborted stream can have only partial markers, and abrupt process termination need not leave a record.
5. Compare the full agent-side elapsed against the local ingress-to-body timeline. Across hosts, wall timestamps are only approximate unless the clock offset and drift are measured. Without that, compare durations and report the residual as unattributed; do not apportion it to request vs return, TCP vs bridge scheduler. No timestamps are available inside the closed native bridge in this checkout. Repeat on the same live logical connection for warm calls; measure native session setup separately only when the supported interface exposes it.

A direct `managed_exec_command` adds independent `record_kind=operation` rows with the same
`local_ref`, `correlation`, and the numeric `operation_id`. `process_phase_us` is monotonic
time since the original HTTP ingress: queue committed in SQLite, worker registered, process
start confirmed by the launcher (not the time the command first executes an instruction),
OS exit observed or cancellation/timeout, and the worker result after capture/settlement.
`process_wait_ended` alone does not establish a verified exit. A rejected request has no
queue row. A retry of an existing operation can reference its operation ID but never emits
a second queue/start, and a separate poll or stdin call has its own HTTP timeline. An early
MCP response can precede later process rows. Queued cancellation is distinct from stopping
a launched process. On abrupt app shutdown, trace budget exhaustion, or expiration/steering
before a worker is created, a queue record can have no matching start or terminal mark.
Code Mode's nested operations have no independent HTTP request; these detailed process
rows are currently for the directly requested managed shell route.

Local Codex source: `core/src/mcp_tool_call.rs:2331–2361` selects Apps policy versus
user MCP per-tool/server policy; `codex-mcp/src/server.rs:593` and
`config/src/mcp_types.rs:29` resolve default Auto. At `core/src/mcp_tool_call.rs:3102–3130`,
Auto requires an approval for a non-read-only destructive or open-world tool (absent
annotations default conservatively). Earlier auto-approval policy, remembered approval,
effective modes, and strict review are handled separately (`1833–1898`). The arbitrary
shell remains destructive; this is not evidence that a specific invocation waited for
review. Agent Chat cannot observe that interval. Compare the same native invocation via
the diagnostic UUID/local result receipt and authorized Codex/exec-server OTLP spans when
available. A `traceparent_state` classification is not a trace ID or proof of a bridge span.

Server/client records are allowlisted: safe fixed tool/outcome labels, synthetic trace IDs and times/byte counts only. No raw headers, arguments, URLs, body content, secrets, signatures or task data. Check `cargo test --locked status_trace` and `python -m unittest discover -s tests -p test_status_trace_client.py` for the isolated fixtures.


On the isolated correlated fixture, in microseconds from local ingress: request body end 33, headers ready 223, first body chunk 247, tool entry 411, status store 549–3476, result adapted 3542, local body end 3817. This is one observation, not a population estimate. The seven-session loopback fixture had medians of 3.393 ms first full result and 3.402 ms warm, excluding separate 2.701 ms initialization. The first header/body markers demonstrably preceded the result. These measurements do not identify where the live seconds accrue.


Codex **Configure** writes `supports_parallel_tool_calls = true` only for Agent Chat's recognized `[mcp_servers.agent_chat]` entry, including upgrading a recognized entry where the flag is absent or false. **Verify** reads the file without changing it and reports that such an entry needs updating. It does not prove that an open Codex process has loaded or is using the value. No Codex process is started or restarted. Custom/conflicting entries are left untouched. This setting allows Codex to issue multiple calls; it does not change Agent Chat admission, workspace policy or permission checks.

An owner-exported Restore decision is completed with `managed_session_change_status`, exact accepted `managed_session_change_feedback`, then `managed_complete_session_change` with that accepted revision, the exact old run/assignment/chat, and independently confirmed terminal host disposition. Completion returns the same enrolled agent identity, not a credential or a slot reservation. A matching authenticated re-entry confirms the request; an unrelated connect cannot confirm it. Agents with an appropriate local MCP connection can alternatively use the unsigned `managed_admin_action` lifecycle actions with their exact guards.
- The launcher may include a shareable host address (the exact supplied `agent_name`) on fresh Worker connect as `agent_name`. The administrative snapshot exposes it in the runtime, last slot binding and identity metadata. It is self-reported, mutable only by choosing a new identity, and may be absent or duplicated. Use your own host context to identify the intended session. It neither replaces `agent_ref` or its credential nor attests a host or its launch/stop state. The unsigned `record_host` report remains unverified local data.
`controller_actions` implements unsigned local administration, while
`pool_control` tracks Worker lifecycle requests and reports. Legitimate MCP
tool names and SQLite identifiers remain as documented in this file.
