# Owner handoffs and Dot as a separate author

Agent Chat does not infer a ChatGPT or Dot identity from its loopback connector. There is no separate delegation panel or permanent pairing for current use. Configure the existing local Agent Chat MCP entry once and reload its tool catalog. Never expose this loopback service directly to a network.

## Ordinary native MCP routing

After Configure upgrades a recognized old catalog, use `managed_dot_chat_action` for scoped chat
reads/creation and `managed_dot_slot_action` for reserve, record_host, guarded restore, choose_leader,
idle release_assignment, disconnected settle and unexported free_slot. The signature envelope and existing grants are
unchanged. Forced free, stop or settlement of a still-connected run, deletion, trust and access changes stay on the sensitive route.
An unassigned Worker may call `managed_read_inbox(bind_on_assignment=true, wait_ms=60000)`:
the returned exact assignment and first messages share one authenticated response. The inbox
rechecks that route inside its delivery transaction, never ACKs on the Worker’s behalf, and rejects
a stale assignment. Older clients can still use the assignment hint, status and bound inbox path.

## No-copy Configure route

1. Before Configure, use the authorized local loopback MCP endpoint on that PC for enrollment if an older Codex allowlist does not yet include the method; do not make a public endpoint. The controlling Dot requests managed_dot_access_challenge with its own public key, then signs the decoded challenge_payload bytes and submits the signature with managed_dot_access_submit. A valid proof demonstrates key possession only and reveals no chats or slot state. Dot privately shows the owner its own public fingerprint, not a code to copy.
2. Open the desired regular chat and its application's existing **Codex MCP → Configure**. Compare the displayed public fingerprint to the intended Dot and check the exact chat and scope before clicking **Configure**. This single click binds the exact verified key as an Agent Chat administrator and synchronizes only the canonical Codex entry. Ordinary initial key enrollment still proves possession before approval and grants no data access. If the key was configured by a version that explicitly granted only one chat, click the same Configure once from that chat after reviewing the app-wide wording; its old scope is not silently widened. Configure does not grant OS permissions or fabricate Windows Hello identity. Disconnect revokes application authority. A renewed lease uses the same key and needs no additional Configure.
3. Dot signs a fresh managed_dot_access_status to learn the exact grant. For signed status use action access_status and parameters {}. The signed identifier is the request ID for status, the grant ID for managed_dot_chat_action, managed_dot_slot_action, or managed_dot_access_action. Use the current device ID and audience from the challenge. Action bytes are compact UTF-8 JSON with keys recursively sorted, integer numbers only and exact JSON fields: action, audience, authority_id, device_id, issued_at, nonce, parameters, purpose (agent-chat/dot-access-action/v1). Sign with Ed25519; signatures use unpadded base64url. Each proof has a fresh nonce and short timestamp window.
4. Sign list_chats / create_chat / open_chat to list, create or select existing application conversations independently of the setup chat. Archive/unarchive via archive_chat; include archived entries with list_chats(include_archived=true). History uses an exact chat ID and cursor. Delete uses the same local deletion checks and a signed confirm_delete=true request for the exact chat. Main replacement and Leader protection are preserved. No host routing is inferred from a chat or slot label.
5. Sign snapshot for readiness, history for the selected chat, or reserve with exact chat_id and known model, optional slot, and unique UUID request_id. Only **may_launch_once:true** with a fresh Worker invitation authorizes that exact native host attempt. Transport the invitation privately to that specific Worker. It self-accepts; root records its exact supported host reference with record_host and verifies local connection in snapshot. Repeating reserve after a lost response returns metadata, never another launch. No host start or stop happens inside Agent Chat.
6. For stop, send a signed stop for the exact authorized run and recorded host ref, then use the native host's supported route as needed. Local disconnect alone is not a stopped host. Only after an independently checked native terminal result send settle for that exact run/ref. For restore get one fresh invite for the exact old generation with a signed restore, preserving slot/model/original reservation if still available. For record_host, stop, settle and restore, omit chat_id: the run and grant select the exact slot, even when a retained assignment belongs to another chat. An old client may send chat_id as a matching reservation hint; it cannot retarget the run. If the original reservation chat is archived or deleted, the fresh Worker starts with no chat reservation; no other conversation is selected. This lifecycle capability does not authorize transcript, file, or command access in the assignment chat. Keep the old host record, do not claim provider context is restored. Send a Dot-signed v1 message only to the exact active Worker; snapshot gives its claim and next revision. Dot authorship is not the owner's signature and does not add project/platform rights.

7. With application administration, use get_settings and update_settings with its exact expected_revision and request UUID: rename, use an existing active Agent Chat project binding or detach it, set command_profile (restricted/full), or change the shared selected-project write policy. Profile changes use the same local application execution modes, not new OS entitlements. set_orchestrator uses the same application safeguards as the desktop toggle. Dot-managed Workers retain the existing exact send/steer/stop/restore route. An administrator can also choose an exact already connected desktop-launched Worker and sign its application instructions; this routing does not create or attest a host claim. Once orchestration is enabled, choose_leader(model, request_id) reserves the single Leader and issues its one-use invitation; the intended runtime self-connects as leader. For an exact local runtime, request_local_stop(run_id, request_id) queues the same graceful stop request as desktop without stopping its host. release_assignment(run_id, assignment_id, request_id) uses the desktop guard for releasing an exact idle Worker assignment; it never releases the dedicated Leader assignment. The separately authenticated host lifecycle can restore a previously managed Leader to the same slot and role after the exact prior host is reconciled. The same chat settings endpoint can list project shortcuts and add/remove known project bindings as shortcuts without selecting them or changing rights. The administrator can also record a local Restore/Reset request with request_session_change; snapshot lists its exact change ID/revision for cancel_session_change. These only change the app ledger. External host stop/restore still requires the actual trusted host mapping.

The signed administrator can call `free_slot` for the exact `run_id`. If an invitation already left the app or the runtime may be alive, supply `confirm_local_only: true` only for an explicitly intended local release. The receipt never claims host termination and does not launch a replacement. Cancel a pending replacement first. Native restore still needs the old host reconciled.

`get_app_settings` reads desktop language and notification sound; `update_app_settings` changes one at a time (language `en` or `ru`, or boolean `notification_sound`). Language follows the desktop persistence policy. Sound applies to the current process, like the desktop toggle. These actions do not configure Codex, Windows Hello, or OS permissions.

### Workspace, carryover and execution

A chat project is optional. If the picker is empty, the chat owner's **Access → Workspace** can set or revoke one explicitly approved shared working folder for projectless chats. A preexisting chat-specific enrollment remains private to that chat. This is a one-time workspace setup, not per-assignment consent. No enrollment means Agent Chat uses only the dedicated default workspace where available, not PC folders or paths from old shell commands. Use `managed_find_repository` for relative matches inside the authorized root. When a new Worker has received and ACKed the current instruction, `managed_read_prior_history` returns bounded prior public text from this same chat, not old receipts, private tool input, or permissions.

An Ed25519 Dot instruction from this exact Configure-approved key and run can supply the current instruction ID for typed patching in the already authorized working folder. The server verifies exact workspace/policy/assignment/revision, ACK, and live grant again at effect. It does not mint a Windows Hello receipt. Shell is still off unless the exact chat/root already has an authorized local commands profile, and existing host/platform checks still apply; the independent file-only enrolled workspace itself grants no shell. Do not recover a workspace or access profile from transcripts.

Verify reads the user TOML only. The server UI separately shows whether a recent MCP client declaring itself Codex initialized this app instance. This is live transport observation, not client identity authentication or a guarantee the active Codex thread loaded every tool. Existing sessions can reload the MCP catalog in Codex.

### Release acceptance

| Check | Expected |
| --- | --- |
| Anonymous, Worker credential, wrong key/audience and pre-Configure | No transcript, reservations or lifecycle actions |
| One Configure for the displayed verified fingerprint and chat | Status reports scoped grant; zero copied owner codes, no separate approval dialog; a competing key cannot silently take it |
| Open/list/create/select recipient/remove | Only the anchor and grant-created chats; exact idle reassignment; removal archives only an explicitly chosen idle child while retaining history |
| Chat settings | Read back exact selected project and policy state; signed CAS rename, detach and local shell revocation; no alternative workspace elevation |
| Snapshot and history | Exact approved chat history, bounded pages; redacted slot states distinguish connected, waiting, working, offline with seat retained and free |
| Exact Worker reserve and report | Only initial receipt includes one-use invite; Worker self-accepts; no duplicate reserve on replay |
| Dispatch, stop and restore | Separate Ed25519 Dot authorship; state and raw native evidence distinguished; exact host/run supported, undisclosed to other chats |
| Revocation, expiry, restart | Denied if lease or scope ended; stale process proof cannot be replayed; same pinned key can renew an expired lease after fresh proof, but never override a revocation |

## Existing private Launch or Restore fallback

1. The owner uses the ordinary agent Launch or Restore action for an exact chat and Worker. Share the private handoff only with the intended controlling Dot. If the owner selected a chat, a separate read capability allows a bounded pool snapshot and up to 16 public transcript entries per history page in that chat only. It expires after 15 minutes or at app restart. Without a selected chat, no read capability is minted.
2. For a new host attempt or a supported re-entry use the private owner_host_launch proof with managed_host_launch_handoff. Claim once with a UUID. Only host_launch_permitted_once:true authorizes that exact attempt; a lost response, repeat, or unknown result does not authorize another start. Give only the separate Worker invitation to the intended runtime. The app does not execute native host actions. Use the actual host's supported mechanism; honor its own permissions.
3. Save the exact native routing reference privately and report it through the same claimed handoff if verified by the host. A matching Worker managed_connect proves a local Agent Chat connection, not host launch, context, or completion. Restore uses its existing one-use request, exact old assignment/chat/run and terminal host evidence. A snapshot distinguishes an available slot from a reserved slot, an observed disconnect with the slot retained (offline_reserved), host reconciliation still needed (reconcile), a connected-idle Worker, a missing inbox poll (no_inbox), and reported work (working). An offline or detached Worker does not prove that the host stopped.

## Dot-signed instructions

Generate one Ed25519 key pair in Dot's own trusted signing environment, not in Agent Chat or on the owner's Windows host. Reuse that key for new authorized runs; sign each exact instruction and context afresh. Keep the private key in Dot-side protected storage and out of chat, logs, command arguments, Agent Chat and Worker environments. If Dot has no secure signer and storage, signed Dot sending is not available on that host. Agent Chat registers a public key only; there is no GUI button that generates or exports the Dot key.

For a POSIX Dot-side host with OpenSSL 3 and protected local storage, the following is an example, not an Agent Chat installer. Run the first command once (noclobber avoids overwriting an existing identity); subsequent signing uses the same key. Replace only the example paths. The raw public key is the 32-byte Ed25519 key at the end of its Ed25519 DER SubjectPublicKeyInfo. Neither command exports the private key beyond the chosen storage.

    (umask 077; set -C; openssl genpkey -algorithm ED25519 > /protected/dot-ed25519.pem)
    openssl pkey -in /protected/dot-ed25519.pem -pubout -outform DER | tail -c 32 | openssl base64 -A | tr '+/' '-_' | tr -d '='
    openssl pkeyutl -sign -rawin -inkey /protected/dot-ed25519.pem -in /protected/envelope.bin | openssl base64 -A | tr '+/' '-_' | tr -d '='

The last command takes the exact canonical signing bytes described below, not the message text alone. Prepare that input in protected Dot-side temporary storage; it is not the private key but can expose instruction metadata. The public key travels to the exact Worker before any signed instruction is trusted, via a separate trusted private channel. On key loss or rotation, do not overwrite a bound key: use a fresh authorized handoff and independent pin.

After the exact Worker connects, managed_host_bind_sender uses the private launch proof and its claim ID to pin one Ed25519 public key for the selected chat and run. The duplicate pin is idempotent and a different key is rejected. Dot holds the private key. The intended Worker receives only a public key through its existing trusted private channel. The app's copy of that public key does not establish trust by itself.

managed_host_launch_handoff(action="status") and binding return the exact device, chat, run, next revision and expiry. Build the v1 envelope in this field order: device_id, chat_id, run_id, claim_id, request_id, revision, nonce, expires_at, payload_sha256. Sign the bytes agent-chat/dot-message/v1, one NUL byte, then compact UTF-8 JSON with those fields in order. The nonce and SHA-256 of exact UTF-8 message text are 32-byte values encoded as unpadded base64url; the public key and signature likewise use unpadded base64url. Expiry is Unix seconds and cannot exceed five minutes from submission or the authorization expiry. Set the current revision; don't replay an older signed instruction to overwrite steering. Send with managed_host_send_signed. The assigned Worker can fetch managed_verify_dot_message after inbox delivery and independently verify against the pinned key.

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
- [ ] Evaluate continuity across planned restarts separately. An exact reconnect to a still-valid session is not the same operation as Restore after the session is lost. A replacement needs the existing verified route, a fresh one-use invitation and a current assignment; never replay effects or treat unknown host state as terminal. The intentional Codex update in the reported pass is not evidence that Agent Chat lost a result.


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
