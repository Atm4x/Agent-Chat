# Owner handoffs and Dot as a separate author

Agent Chat does not infer a ChatGPT or Dot identity from its loopback connector. There is no separate delegation panel or permanent pairing for current use. Configure the existing local Agent Chat MCP entry once and reload its tool catalog. Never expose this loopback service directly to a network.

## Ordinary native MCP routing

Configure the exact app admin public key once through the existing signed Ed25519 challenge/submit/status flow. Check the independently displayed fingerprint. Use the approved grant, current device and audience, fresh nonce and signed exact parameters for each administration action. The signature envelope remains recursively sorted compact UTF-8 JSON with integer numbers only and exact fields action, audience, authority_id, device_id, issued_at, nonce, parameters, purpose (agent-chat/dot-access-action/v1). Sign using Ed25519, unpadded base64url.

- Global snapshot, list_chats, open_chat and exact history use managed_dot_chat_action. Chat administration does not imply host or OS access.
- A new Worker calls managed_connect(model,slot_id?,wait_ms?) on the authorized local MCP route. No signed enrollment required; it has no prior chats, queues, Dot grant, or Leader privileges. Agent Chat privately returns the app-issued identity credential. Keep it in the intended runtime's private context. Signed enrollment remains for delegated identities including Leader; only it binds a role to the app-wide admin grant.
- A historical inactive Worker without credentials can receive queued messages at an app-created address before authentication. Those messages remain undelivered. To restore that exact address, after independently confirming the exact prior host disposition, the administrator signs `managed_dot_access_action` `adopt_agent` with `request_id, agent_ref, previous_run_id, previous, credential_hash`. The app takes role/model from the old run; ordinary enrollment, matching model or matching physical slot cannot claim this address. An active old assignment or unresolved host must not be silently displaced. Provision the credential only to the independently identified intended runtime, then use the same enrolled connect flow. The report is not host attestation.
- Re-entry uses managed_connect(agent_ref,agent_credential) and the existing role and live credential checks. While the exact local runtime is still live, this rebinds it to the new validated MCP transport session, revokes the old transport binding and invalidates its runtime checks. Across app process loss, existing exact Restore guards still apply. The session, not model-supplied run/assignment arguments, supplies runtime context. Prior history stays separate. A missing connect receipt is not a second launch authorization.
- Snapshot exposes app-scoped identities and occupied slot routes. Never treat agent_ref as a credential. The composer exposes one option per current occupied slot, including an offline Worker in reconciliation. A queued route only belongs to the exact identity selected by the owner; it never grants or reserves another slot. Detached historical queues remain available for exact recovery, not for new composer selection.
- For actual external host operations only, keep agent_ref → host reference privately under Dot. Signed record_host is an optional exact run report. Signed stop and guarded settle require the recorded reference and separately verified terminal observation; report is not an independent app attestation. Signed restore identifies the stable enrolled agent_ref with preferred slot only after exact previous host settlement, creating neither a replacement nor a capability. Re-entry requires the supported host's real permissions; missing host evidence is not absence. Old non-enrolled records cannot authenticate an identity by label/slot and need explicit enrollment.
- Use exact free_slot and release_assignment with existing guards. Forced local-only confirmation remains on the sensitive route, and never claims host termination. Cancel old pending replacement request before freeing; old launch claims and invitation-based replacements no longer authorize new launches.
- For Dot-signed instructions, signed select_recipient chooses the exact connected enrolled runtime and returns a sender claim and next revision. Dot signs the exact envelope; this never mints a Windows Hello receipt or widens project or platform rights.
- Existing settings and deletion checks remain exact; no host is started or stopped by Agent Chat.

### Workspace, carryover and execution

A chat project is optional. If the picker is empty, the chat owner's **Access → Workspace** can set or revoke one explicitly approved shared working folder for projectless chats. A preexisting chat-specific enrollment remains private to that chat. This is a one-time workspace setup, not per-assignment consent. No enrollment means Agent Chat uses only the dedicated default workspace where available, not PC folders or paths from old shell commands. Use `managed_find_repository` for relative matches inside the authorized root. When a new Worker has received and ACKed the current instruction, `managed_read_history(scope="prior_chat")` returns bounded prior public text from this same chat, not old receipts, private tool input, or permissions.

An Ed25519 Dot instruction from this exact Configure-approved key and run can supply the current instruction ID for typed patching in the already authorized working folder. The server verifies exact workspace/policy/assignment/revision, ACK, and live grant again at effect. It does not mint a Windows Hello receipt. Shell is still off unless the exact chat/root already has an authorized local commands profile, and existing host/platform checks still apply; the independent file-only enrolled workspace itself grants no shell. Do not recover a workspace or access profile from transcripts.

Verify reads the user TOML only. The server UI separately shows whether a recent MCP client declaring itself Codex initialized this app instance. This is live transport observation, not client identity authentication or a guarantee the active Codex thread loaded every tool. Existing sessions can reload the MCP catalog in Codex.

### Release acceptance

- Anonymous, wrong key or wrong runtime credential cannot read history or claim another identity.
- Enrollment and queued offline message do not occupy a physical slot. The intended connect returns the exact message and never a foreign assignment. Concurrent duplicate connection is rejected.
- Signed host lifecycle guards remain separate from local connection. A stale/unknown external host must not be called stopped or restored.
- Expiry/revocation is checked; the same app ref is not authorization. Identity rotation cannot replace a live runtime.

## Dot-signed instructions

Generate one Ed25519 key pair in Dot's own trusted signing environment, not in Agent Chat or on the owner's Windows host. Reuse that key for new authorized runs; sign each exact instruction and context afresh. Keep the private key in Dot-side protected storage and out of chat, logs, command arguments, Agent Chat and Worker environments. If Dot has no secure signer and storage, signed Dot sending is not available on that host. Agent Chat registers a public key only; there is no GUI button that generates or exports the Dot key.

For a POSIX Dot-side host with OpenSSL 3 and protected local storage, the following is an example, not an Agent Chat installer. Run the first command once (noclobber avoids overwriting an existing identity); subsequent signing uses the same key. Replace only the example paths. The raw public key is the 32-byte Ed25519 key at the end of its Ed25519 DER SubjectPublicKeyInfo. Neither command exports the private key beyond the chosen storage.

    (umask 077; set -C; openssl genpkey -algorithm ED25519 > /protected/dot-ed25519.pem)
    openssl pkey -in /protected/dot-ed25519.pem -pubout -outform DER | tail -c 32 | openssl base64 -A | tr '+/' '-_' | tr -d '='
    openssl pkeyutl -sign -rawin -inkey /protected/dot-ed25519.pem -in /protected/envelope.bin | openssl base64 -A | tr '+/' '-_' | tr -d '='

The last command takes the exact canonical signing bytes described below, not the message text alone. Prepare that input in protected Dot-side temporary storage; it is not the private key but can expose instruction metadata. The public key travels to the exact Worker before any signed instruction is trusted, via a separate trusted private channel. On key loss or rotation, do not overwrite a bound key: use a fresh authorized handoff and independent pin.

After the exact Worker connects, managed_host_bind_sender uses the private launch proof and its claim ID to pin one Ed25519 public key for the selected chat and run. The duplicate pin is idempotent and a different key is rejected. Dot holds the private key. The intended Worker receives only a public key through its existing trusted private channel. The app's copy of that public key does not establish trust by itself.

managed_host_launch_handoff(action="status") and binding return the exact device, chat, run, next revision and expiry. Build the v1 envelope in this field order: device_id, chat_id, run_id, claim_id, request_id, revision, nonce, expires_at, payload_sha256. Sign the bytes agent-chat/dot-message/v1, one NUL byte, then compact UTF-8 JSON with those fields in order. The nonce and SHA-256 of exact UTF-8 message text are 32-byte values encoded as unpadded base64url; the public key and signature likewise use unpadded base64url. Expiry is Unix seconds and cannot exceed five minutes from submission or the authorization expiry. Set the current revision; don't replay an older signed instruction to overwrite steering. Send with managed_host_send_signed. The assigned Worker can fetch managed_report_signature_check after inbox delivery and independently verify against the pinned key.

An exact retry does not create another message. A different payload under the same request, reused nonce, stale revision, expired scope, or wrong key/chat/run is rejected. Dot-origin proof plus the scoped handoff authenticates this Dot instruction only. Agent Chat displays Dot as a separate author, never as the owner or Windows Hello. Current workspace and tool permissions remain separate; this is not a signed-owner patch, shell grant, or platform approval.

## Repository work without a project

Agent Chat continues to carry the inbox, signed instructions, same-chat prior history, steering and final answers. A Worker with host-provided coding tools first uses the workspace already authorized by that host; no Agent Chat project or folder enrollment is required. `managed_get_project_context.native_workspace` describes the boundary but does not detect tools or grant permission. A project write block is still a directive not to write the affected project via native tools; Agent Chat cannot enforce or observe calls that never transit its server. The host enforces its own workspace and approvals. Native host calls do not satisfy a request for `managed_exec_command`. That tool requires the existing Agent Chat Local commands profile and cannot borrow native host authorization. A projectless chat can use its approved profile for the dedicated default folder, but that is not a new grant for an unrelated repository. If it supplies no suitable tool or access to the named repository, report that precise limitation. Do not treat the default Agent Chat folder as a list of the host’s repositories or bypass a denial by switching tools.

## Project folders

Save several folders per chat in Project. **Add folder** records a shortcut without selecting it or granting agent access. **Open folder** opens that exact directory in the desktop file manager. **Use** makes that saved folder the current working folder; **No project** clears the selection. The selected folder is visibly marked, and other saved folders stay available.

## Execution profiles: scope and current limitation

Workspace discovery and the initial working directory are different from the executor's security boundary. Codex's project settings are not inherited by an MCP server. In the local Codex reference, the policy modes (read-only, workspace-write and full access) are distinct from activation of the Windows restricted-token backend, including workspace roots. Agent Chat's existing Local commands profile is not that backend; a Windows Job Object and a working directory do not enforce filesystem permissions.

Restricted is the default in new and migrated chats. Without a project or enrollment, the first authorized managed command prepares the dedicated Windows AppContainer workspace; if setup cannot safely proceed, the command returns a concrete error and never falls back to the full executor. A selected project does not enroll its files in AppContainer. Scoped typed file tools remain a separate capability.

Full Access and Restricted are execution environments, not different levels of trust in a message. The owner's Windows Hello proof and the configured controlling Dot's independently verified proof use their own identities. Both can supply a fresh authenticated task for an exact managed assignment and use the same available coding tools under the chat's current environment. No second Configure option or per-task owner message is needed. Grant, chat, assignment, policy, steering and replay checks still apply; a changed project or revoked Dot binding cannot authorize a command.

Full Access uses existing Windows-account rights and is not an AppContainer. It neither gains OS privileges nor replaces mandatory platform approvals. On a projectless chat, MCP `workdir` remains relative to the app workspace; a permitted command can use an explicitly authorized absolute path inside the command subject to the actual executor's policy. Owner Windows Hello and Dot signatures remain separate identities. No new owner Hello message is needed for a fresh Dot task with this exact live consent.

## Native connector boundary

The normal installed Codex MCP connection to a loopback server does not carry an authenticated owner or controlling Dot principal. A trustworthy native broker could provision these scoped proofs on the owner's existing approval channel without moving a private handoff manually. The no-copy Configure route uses explicit local owner consent for the exact independently recognized Dot key instead of claiming native identity. No approved key means no tickets or transcript access. Application connectivity is not identity or permission.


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

An owner-exported Restore decision is completed with `managed_session_change_status`, exact accepted `managed_session_change_feedback`, then `managed_complete_session_change` with that accepted revision, the exact old run/assignment/chat, and independently confirmed terminal host disposition. Completion returns the same enrolled agent identity, not a credential or a slot reservation. A matching authenticated re-entry confirms the request; an unrelated connect cannot confirm it.
- The launcher may include a shareable host address (for Dot, the exact supplied `agent_name`) on fresh Worker connect as `agent_name`. The app-wide signed snapshot exposes it in the runtime, last slot binding, and identity metadata. It is self-reported, mutable only by choosing a new identity, and may be absent or duplicated; use your own host context to identify the intended session. It neither replaces `agent_ref`/the credential nor attests a host or its launch/stop state. The independent signed `record_host` behavior is unchanged.
Internal module names describe the controller role rather than its provider:
`controller_access` verifies and scopes signed requests, `controller_actions`
implements their local effects, and `controller_lifecycle` tracks Worker
lifecycle requests and reports. The existing MCP tool names and SQLite
identifiers are unchanged.
