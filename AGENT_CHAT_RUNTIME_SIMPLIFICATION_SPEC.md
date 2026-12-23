# Agent Chat — Runtime Simplification & Concurrent Execution

**Status:** implementation specification, not implemented code.\
**Baseline:** `agent-chat-v0.28.0-source.zip`, `NEXT_AGENT-v0.28.0.md`, `OPAQUE_RUNTIME_AUDIT.md`.\
**Date:** 2026-12-08.\
**Priority:** reduce agent-facing overhead, enable concurrent local operations, remove mandatory per-operation confirmation.

## 1. Scope and precedence

This document supersedes conflicting recommendations in `MCP_STEERING_SPEC.md` and `AGENT_CHAT_OPAQUE_RUNTIME_SPEC.md`, including mandatory local approval of ordinary read/write calls, duplicate job/session/approval infrastructure, and proposed generic lifecycle frameworks. Preserve the implemented v0.28 architecture unless a change is explicitly required below.

Agent Chat is an external execution and communication interface to an opaque cloud agent. It does not own model inference, conversation context, hidden reasoning, native turns, or token accounting. The cloud agent may send messages only when it chooses to call the communication tool. Do not invent inference state or require the agent to report private reasoning.

**Core rule:** complexity belongs inside the application; the agent should use the shortest natural tool path to perform its actual task. No new required session, job, grant token, workflow, acknowledgement per operation, or artificial completion handshake.

Owner's explicit corrections:

- Multiple local operations must be able to run simultaneously. Remove the global single-running-operation restriction.
- Neither read nor write operations should automatically trigger a user confirmation dialog merely because they are invoked.
- The agent itself decides when to ask the owner for a decision or additional permission.
- Provide a registry of active operation permissions that the owner can inspect and revoke.
- Preserve the existing steering/inbox behavior and real security boundaries. An inbox ACK is not permission.

## 2. Source audit: existing mechanisms to reuse

| Source | Current behavior | Required change |
|---|---|---|
| `src/store/proxy_store.rs:15–31` | Authenticated requests, stable request ID, stored operation, `pending`, 120 s approval expiry | Automatically admit ordinary authorized operations; pending scheduling is not owner approval |
| `src/store/proxy_store.rs:36–44` | `decide_local_tool` triggers execution; line 42 checks any running row globally | Extract common scheduling/admission path; remove global single-operation gate and compulsory UI decision |
| `src/store/proxy_store.rs:46–55` | Worker verifies session and steering revision | Preserve and extend with effective permission and scheduling checks |
| `src/store/proxy_store.rs:56–72` | Progress, settlement, persisted output, pending invalidation, recovery to unknown | Reuse; extend queued-state and concurrency handling |
| `src/local_tool.rs` | Typed operations, `read_only()`, shell execution, captured output | Reuse; derive resource/effect classes and process cancellation internally |
| `src/mcp.rs` | Existing tools, authenticated dispatcher, inbox injection, asynchronous wait APIs | Add direct bounded wait and compact discovery; do not build second dispatcher |
| `src/store/steering_store.rs` | Inbox revisions, explicit acknowledgement, pause and mutation fencing | Preserve; all new execution paths must honor it |
| `src/approval.rs` and owner authorization flow | Special owner proofs and app-close authorization | Preserve separation; ordinary operation grants are not Windows Hello or signed-message proof |
| `src/store/output_store.rs` | Bounded stored output with existing operation identity | Reuse; no duplicate artifact store |
| `src/store/observation_store.rs` | Observed RPC and local operation state | Reuse; never claim hidden reasoning or token counts |
| `SKILL.md`, `read_chat_skill` | Large monolithic skill returned in full | Compact core and opt-in sections |

Current `proxy_calls` is already the operation ledger. `messages.id` is already a usable operation identifier. Existing `request_id` idempotency and reconnect must survive this redesign. Do not add a competing execution/session ledger.

## 3. Execution policy: direct by default

### 3.1 Ordinary operation flow

The owner enables an agent's local execution access through existing trusted desktop controls and project binding. Within that explicitly enabled scope, normal read and write calls execute automatically. Do not introduce a mandatory per-call approval prompt, a required `permission_id`, or a mandatory `request_permission` before writing a file.

An operation call is a request to execute, not a request to display a Run button. Normal operations still undergo validation, authentication, project/root checks, applicable access policy, mutation steering, and internal scheduling.

The runtime may deny an operation for a real boundary violation. It must not turn every policy denial into a modal approval. Return a concise reason; if additional access is legitimately needed, the agent can choose to explicitly ask. No automatic broad escalation.

Existing per-command approval policy is changed intentionally. Migration must not silently treat an old connection or prior one-off approval as consent to unrestricted shell or host-wide access. Use an owner-visible execution-access setting (reusing existing trusted connection/project UI where possible). This is a scope-level opt-in, not an operation confirmation. Do not introduce repeated setup prompts once configured. Unconfigured legacy bindings retain no newly expanded access until owner enables the new policy.

### 3.2 Boundaries that remain mandatory

- Authenticated agent and current connection identity.
- Existing owner-controlled project binding and canonical path checks for typed filesystem operations.
- Owner-configured allowed capabilities and scopes, including explicit deny/revocation.
- MutationBarrier and owner pause; neither an operation grant nor a successful prior call overrides them.
- Existing special owner/platform authorization for actions such as graceful application close; ordinary local operation grants do not replace these.
- Existing tool/host security restrictions. No claim that Agent Chat can grant privileges to a cloud host or intercept tools outside its own proxy.

The current shell working directory is not a sandbox. If owner enables arbitrary shell execution, clearly present this as host execution under the worker's OS identity, not project-only isolation. Do not describe a root binding as containment of arbitrary shell commands. Typed read/write tools remain scoped as currently implemented. Do not add a complex sandbox project as a prerequisite to this refactor; retain real access controls and truthful scope labels.

### 3.3 Policy outcome table

| Condition | Result | Automatic user prompt? |
|---|---|---|
| Authorized read | Execute or queue for capacity | No |
| Authorized mutation, inbox clear | Execute or queue | No |
| Authorized mutation, inbox pending / paused | `STEERING_REQUIRED` / paused; no new effects | No |
| Capacity or resource conflict | Queue automatically | No |
| Out of enabled scope / revoked access | `ACCESS_DENIED` with reason | No |
| Agent explicitly requests approval | Create visible permission request | Yes, because agent requested it |
| Existing special owner-protected action | Preserve existing dedicated protocol | Only as required by that explicit protocol |

Do not infer that a command is read-only from agent-supplied text or a claimed intent. `request_terminal` remains conservatively classified as potentially mutating.

## 4. Agent-initiated permission requests and registry

### 4.1 Meaning of permission

A permission is an owner-issued authorization for a defined operation or class of operations. It is not a task, separate agent session, or substitute for conversation.

Ordinary operations in the enabled baseline access scope do not need an explicit additional grant. The permission registry displays both baseline execution access and separately issued active grants, clearly distinguishing their origin. Do not generate a grant row for every ordinary tool invocation.

Use a small extension of existing local approval storage/UI. Do not merge it with cryptographic owner proof storage or create another workflow engine.

### 4.2 Minimal agent-facing API

Proposed names (align with existing catalog and avoid collision with existing special `request_approval`):

- `request_operation_permission`: optional, explicit request initiated by agent; creates a visible request without executing the operation.
- `list_operation_permissions`: optional read-only inspection of current effective permissions and outstanding requests for this chat.

Reuse existing approval wait/status machinery where semantically compatible. Do not force the agent to call list/status before ordinary operations. Permission decisions also appear in existing inbox; normal steering delivery informs the agent without a polling loop. The UI can display requests as an ordinary compact approval card; keep non-permission questions as ordinary chat messages or existing interactive messages.

Example logical request payload (the current authentication fields remain unchanged):

```json
{
  "request_id": "permit-refactor-01",
  "title": "Replace the storage migration mechanism",
  "reason": "This changes the on-disk schema and removes the old migration path.",
  "scope": {
    "kind": "project_operation",
    "operation": "apply_patch",
    "paths": ["src/storage/**"]
  },
  "duration": "until_disconnect"
}
```

This is illustrative, not a mandate to expose a complex policy DSL. The actual contract should use a small typed scope vocabulary supported by the worker. Unsupported scopes must be rejected explicitly rather than interpreted as arbitrary shell permission. For a one-time exact operation, bind normalized operation arguments and target to the request. For a broad grant, the UI must state its actual breadth.

Agent may request approval of an architectural decision even where it already has execution access. Such approval is an advisory/task-level decision unless the request explicitly asks for a real execution grant. Do not confuse these two meanings. An advisory decision does not magically enforce restrictions on alternative shell operations; a genuine execution restriction must be implemented in the access policy itself.

### 4.3 Owner UI

Add a compact **Permissions** entry to existing chat/project controls. No new mandatory window before normal work.

Show:

- baseline execution access and real scope (typed project operations, arbitrary host shell if enabled, etc.);
- active explicit grants with title, scope, issuing owner action, time and expiration/remaining uses;
- pending explicit agent requests; grant or decline;
- revocation control for grants and baseline access;
- historical expired/revoked/consumed entries optionally collapsed.

For explicit requests, offer only suitable durations: one use, until disconnect, or persistent project permission if owner explicitly chooses it. Do not let an agent select final grant duration or silently broaden scope. Keep UI compact and consistent with existing Rune visuals.

### 4.4 Storage and effective authorization

Persist only what is needed: identifier, agent/chat binding, scope and canonical root (if applicable), request identity, owner decision, lifetime, status, timestamps and consumption information. Pending/declined are not active grants. Connection-limited grants expire when that connection ends; persistent grants require explicit owner action and must not silently transfer to a different project/agent. Rebinding project invalidates mismatching queued work/grants. Do not store session tokens or secrets in visible registry.

Check effective access at request admission and immediately before worker start. Consume one-use grants atomically at execution admission, not on request creation, result retrieval, or repeated lookup of the same request ID. Prefer exact matching before broader matching. Explicit deny/revocation wins. Multiple parallel callers must not consume the same one-use grant. Owner decisions must be applied through trusted UI, not through agent-authored text, inbox ACK, or a request tool itself.

A revoke prevents future admission, including not-yet-started operations. Already-running arbitrary shell operations are not magically rolled back or stopped; show them and allow explicit cancellation where supported.

## 5. Concurrent execution: remove global single-running lock

### 5.1 Existing defect

`src/store/proxy_store.rs:42` currently executes:

```sql
SELECT EXISTS(SELECT 1 FROM proxy_calls WHERE status='running')
```

If any operation runs, `decide_local_tool` returns `Another local tool is running`. This blocks independent reads, commands and other chats even when there is no conflict. Removing this query alone is insufficient: automatic admission, bounded capacity, conflict handling and settlement need to remain coherent.

### 5.2 Target behavior

Retain current operation identifiers and persistent operation records. Scheduling is an internal function of the existing proxy runtime. A slow command must not monopolize all tools. An agent can start a long build/test/benchmark, inspect files, search the repository, read inbox, publish updates, and retrieve results while the process runs. Multiple agents can execute independent operations concurrently.

No new session or job identifier, no `acquire_lock` tool, no concurrency mode required from agent. Existing `request_id` identifies the same operation on retries. The scheduler chooses safe parallelism from actual tool semantics; the agent need not explicitly batch or manage locks.

### 5.3 Resource/effect scheduling

Use bounded concurrent execution, not unlimited threads. Starting policy (implementation defaults, tune after tests): a small reserved read lane, a bounded process/mutation lane, fair queueing among chats. Suggested limits: up to 8 typed reads and 4 managed process/operation workers globally, with per-chat caps and an owner-configurable upper bound. These are configuration suggestions, not hard protocol limits. Communication, inbox, status and cancellation must not wait behind local execution capacity.

| Pair | Initial behavior |
|---|---|
| Typed read + typed read | Concurrent |
| Long shell/process + typed read/search | Concurrent; read observes actual filesystem at read time, not an immutable snapshot |
| Typed mutation + typed mutation in same workspace | Serialize initially |
| Typed mutation + typed mutation in provably disjoint canonical roots | Concurrent if no shared resource conflict |
| Typed mutation + read of same target | Coordinate read with atomic publication / patch commit, or return coherent before/after content; do not expose partially written managed files |
| Arbitrary unsandboxed shell + another mutation | Conservative serialization unless independence is actually established by enforcement |
| Independent managed processes with enforced disjoint resources | Concurrent |
| Two arbitrary shell commands with unknown effects | Queue conservatively by default; optional owner-enabled trusted parallel shell policy may allow concurrency, with explicit lack of isolation/consistency guarantee |

Canonical roots that overlap, aliases, symlinks, Git worktrees sharing repository metadata, and shared output directories may conflict. If independence cannot be established, serialize mutations; do not use string-prefix comparisons as proof. Do not create worktrees automatically. Ordinary reads must still be able to proceed during long shell commands; describe possible concurrent changes rather than pretending all reads are snapshot-consistent.

The default conservative policy must not recreate a global one-operation restriction. Concurrent ordinary reads and communication remain possible while the mutation/process lane is occupied. Multiple arbitrary commands are allowed where independence is enforced or owner has explicitly chosen trusted parallel shell behavior; the agent must not be required to request approval for each command. A trusted parallel mode is a scheduling policy, not a sandbox or guarantee of safe concurrent writes.

### 5.4 Operation states and admission

Reuse existing `Call` and `proxy_calls`; add a small `queued` state (or equivalent unambiguous representation). Do not use `pending` to mean both waiting for user and waiting for worker capacity.

```text
received -> validated -> queued -> running -> succeeded / failed / unknown
                    |       |         |
                    |       |         +-> cancelled (when proven)
                    |       +-> blocked / expired / cancelled (no execution)
                    +-> denied / steering_required (no execution)
```

Explicit permission requests are separate records and do not occupy execution slots. Ordinary execution does not pass through `awaiting_approval`.

Transactional reservation: check eligibility and capacity; reserve resources and change the record state atomically; release DB lock before execution. Use bounded workers; notify scheduler on settlement, queue insertion, access change, and steering changes. Avoid busy-loop polling. Existing notifier can be reused. Release capacity exactly once on all settlement/error paths. Do not hold SQLite mutex during command execution, filesystem IO, or long waits.

Use a common admission function rather than forking duplicate auto/manual worker-spawning paths. Existing `decide_local_tool` is not the normal start mechanism anymore. Keep a distinct UI handler for explicit permission decisions only.

### 5.5 Steering interaction

Keep original request revision for mutating operations. On new inbox message, invalidate stale queued mutations before start. Do not automatically execute stale work after ACK. Agent reads/handles message and, if still appropriate, submits a new operation with new request ID. Reads may continue and return steering notification or inline content.

Recheck session, project binding, owner access, pause and revision at worker admission, not just queue insertion. Serialize admission relative to relevant owner changes, and define the commit/start linearization point. Managed file mutations must recheck preconditions immediately before publication and avoid a check-then-write gap relative to other managed operations. A started shell process can continue mutating after later steering; show it truthfully and support cancellation, without claiming rollback or control over external tools. Do not kill every running process automatically when user sends a message.

### 5.6 Recovery and cancellation

Preserve existing behavior: replay of an existing request ID returns recorded operation, not a new execution; argument mismatch is a collision. After crash, do not replay uncertain mutations. Mark unresolved running records unknown. Queued work from a stale connection is expired/cancelled, not silently executed after reconnect. No exactly-once effect guarantee for arbitrary OS side effects.

Cancel queued work without effects. For a running process, stop the managed process tree using appropriate platform primitives where available (Windows Job Object / Unix process group, considering WSL boundary). Keep actual result and termination uncertainty visible. `cancel_local_tool` should take existing operation ID. A cancellation request is not proof that all descendants stopped. Do not conflate cancelled MCP wait with cancelled local operation.

## 6. Bounded synchronous fast path

Extend existing `read_file`, `apply_patch`, `request_terminal` and applicable typed operations with optional `wait_ms`, preserving existing request/result APIs.

- Default proposed: short automatic wait for quick typed calls (e.g. 2–5 seconds, tune against host behavior); shell may use a shorter default or explicit value.
- `wait_ms=0`: immediate response with existing ID and state.
- If operation completes during wait: return result in same MCP response; no required `wait_local_tool_result` call.
- If deadline expires: return ID, current state and available preview; operation continues.
- If new steering arrives: return promptly with normal steering envelope and current operation status. No duplicate execution or false cancellation claim.
- Reuse existing notifier and cancellation-safe wait pattern. Cap wait to verified host transport limits. No active polling loop by model or server.

Agent-facing example:

```text
read_file(path="src/main.rs") -> actual file content
request_terminal(command="cargo test --offline", wait_ms=1000)
  -> operation_id=73, status=running
search_code(query="MutationBarrier") -> matches while operation 73 runs
wait_local_tool_result(operation_id=73) -> final exit/result
```

Keep current request ID/auth fields in real API. These examples omit them for readability. Do not expose a new job/session API.

## 7. Compact research tools

Take specialized `Read`/`Glob`/`Grep` patterns from Claude Code rather than adding generic JavaScript Code Mode.

- Extend `read_file` with bounded line ranges and multiple files in one request. Preserve canonical containment and per-file errors; cap aggregate bytes. Return line numbers, actual range, truncation status and optionally content digest.
- Add `search_files` (glob/name) and `search_code` (literal/regex content, path filter), bounded and deterministic. Reuse an existing appropriate search primitive/crate or verified ripgrep integration; do not concatenate untrusted input into shell. Exclude binary and respect sensible ignore rules by default; explicit options may include ignored files.
- All genuine typed read operations are read-only and use the read lane. Do not classify arbitrary shell as read-only by user-supplied label.
- Keep `apply_patch` as existing Codex-style freeform patch mechanism. No need to introduce Code Mode or generic batch executor at this stage.
- Optional future improvement: bounded search within stored stdout/stderr via current output store. No new general artifact protocol.

## 8. SKILL: progressive disclosure

Replace monolithic startup skill with compact current operational contract. `read_chat_skill()` returns only core instructions and a section index; optional `section` loads extended documentation. Preserve all supported DSL and presentation functionality, but move unrelated detailed examples into sections. Remove historical release notes from the agent-facing core; keep them in `NEXT_AGENT.md`.

Proposed sections: `core`, `rich_ui`, `diff_review`, `graphics`, `scientific`, `terminal`, `owner_identity`. Keep security/steering rules mandatory in core, even if a section is not loaded. Include enough tool discovery in core that extra reads are exceptional. Target a substantial measured reduction in initial bytes and words (e.g. 500–1000 words for core, not an arbitrary rigid cap). No extra required bootstrap calls.

Suggested agent-facing core instructions (adapt to actual tool schema):

```text
Use local tools directly for ordinary authorized research and implementation.
Do not ask the owner to approve routine reads, edits, commands or tests solely
because they are tool calls. Ask explicitly when a substantive decision or
additional permission is genuinely needed. Use request_operation_permission
only for an actual operation permission request. Ordinary questions belong in chat.

Read the inbox at task start and at useful decision boundaries, not continuously.
Process inline steering and notifications; acknowledge delivered revisions using
the existing inbox protocol. If a mutation is blocked by steering, read/process
the new message and reconsider the operation before submitting a fresh request.
Do not treat inbox acknowledgement as permission.

Tools can run concurrently. Short calls can return completed results directly;
long calls return the existing operation ID. Continue independent work rather
than repeatedly polling. Wait for a result when it is needed. A timeout on waiting
does not cancel the underlying process.

Publish useful user-facing findings, progress and results naturally. Do not
publish private reasoning. No artificial status messages or session handshakes
are required. Use the existing long-poll inbox when genuinely idle and allowed
by the host. Detailed skill sections are available on demand.
```

## 9. UI and observation

Use existing timeline and operation projections. Replace mandatory Run/Deny affordances on normal tool rows with actual execution states, compact progress, result, cancel (if supported) and existing output viewer. Keep an explicit approval card only for an agent-initiated permission request or existing dedicated owner action. Show several simultaneously active calls, including from separate chats, without regrouping or losing operation identity. An owner-visible access toggle and registry remain distinct from the inbox.

No synthetic model reasoning. Show observed active tools/processes and last contact. Do not label time between calls as inference time. No token meter, native turn state or forced structured progress. Keep existing voluntary reporting, rich messages and renderers.

## 10. Undo and process controls (follow-up, not a prerequisite)

Reuse existing patch staging and operation record for optional bounded pre/postimage storage and user-initiated undo. Verify current content matches recorded postimage; refuse conflicting undo instead of overwriting unrelated changes. Record the undo as a new authorized operation and notify agent through existing inbox. No automatic shell rollback or hidden context rewind. Agent does not need to manage checkpoints.

Add incremental live output reads and stdin only if practical and needed. Reuse existing operation ID; do not expose a duplicate process-session type. Cancel/stop is more important than interactive stdin. Preserve bounded output and existing stored result paging.

## 11. Implementation sequence

1. Refactor proxy admission into a single automatic execution path; expose trusted owner execution-access setting; remove per-call UI approvals for ordinary authorized operations. Preserve special owner authorization paths.
2. Implement bounded scheduling and `queued` semantics, remove global running gate, preserve steering and idempotency. Validate concurrency and stale queued work together.
3. Add explicit operation permission request and active registry; integrate revocation and decision delivery with existing UI/inbox. No extra required agent calls.
4. Add direct short wait to existing operations, maintain asynchronous long-process path and cancellation.
5. Implement compact skill + on-demand sections; extend research tools. Update all current tool descriptions and UI labels to reflect direct execution, not old `local_ui_per_command` policy.
6. Add process-tree cancellation and managed undo as independent incremental follow-ups. Real Windows/WSL and real Dots/Sol acceptance required before asserting platform behavior.

Migrate schema additively. Historical tool rows and existing output must remain readable. Replace obsolete mandatory approval path in active runtime, not by leaving two competing policies. Update `NEXT_AGENT.md` with what is implemented, tested and still proposed. Do not edit unrelated Rune/NeuroMita code.

## 12. Acceptance tests

Use disposable DB/project and existing Rust 1.100.0/offline build setup. No real user project mutation during tests.

| ID | Scenario | Expected |
|---|---|---|
| A01 | Authorized `read_file` | Executes without manual approval or extra permission call |
| A02 | Authorized `apply_patch`, no pending inbox | Executes without manual approval |
| A03 | Authorized ordinary shell command | Executes without artificial Run dialog under enabled shell access |
| A04 | Access not enabled or outside scope | Rejected; no automatic approval prompt or silent escalation |
| A05 | Legacy installation migration | Existing one-off approvals do not become blanket shell access |
| A06 | Explicit agent permission request | Owner sees compact request; no operation runs merely because request exists |
| A07 | Owner grants requested scope | Registry shows active grant; matching calls admitted automatically |
| A08 | Owner declines | No grant; decision delivered through inbox |
| A09 | Concurrent use of single-use grant | At most one execution admission consumes grant |
| A10 | Grant revoked with queued operation | Not-yet-started operation blocked; no stale admission |
| A11 | Session/project change | Incompatible grants and queued work invalidated |
| A12 | Ordinary ACK / signed text | Cannot create operation grant |
| A13 | Special owner close authorization | Existing independent protocol remains intact |
| C01 | Long local process and typed read | Read completes while process runs |
| C02 | Multiple typed reads | Overlap execution; no global running error |
| C03 | Two independent chats | Independent allowed operations run concurrently |
| C04 | Conflicting managed writes | Serialized or rejected safely, no lost update |
| C05 | Disjoint managed writes | Concurrent when independence proven |
| C06 | Overlapping roots / aliases | Not falsely classified as independent |
| C07 | Saturated capacity | Queue automatically; no owner dialog; bounded workers |
| C08 | Capacity released after failure | Queued eligible work starts; no leaked slot |
| C09 | Inbox and send_message during saturation | Remain responsive |
| C10 | New user message while mutation queued | Stale mutation cannot start, even after ACK |
| C11 | Read during pending steering | Read succeeds, proper inline/notification result |
| C12 | Pause or revoke just before worker admission | No new execution |
| C13 | Running shell then new steering | State reported honestly; no claim it was automatically stopped |
| C14 | Two shell processes in trusted parallel policy | Can overlap; UI discloses lack of isolation |
| R01 | Quick direct call | Result returned in one MCP request |
| R02 | Long direct call / wait timeout | Same existing operation ID, continues running |
| R03 | Steering while direct wait | Prompt result/steering return, no duplicate execution |
| R04 | Repeated same request ID | Original result/state; no second side effect |
| R05 | Same ID with different args | Collision rejected |
| R06 | Crash after uncertain effect | Unknown, no automatic replay |
| R07 | Cancel queued operation | No side effects |
| R08 | Cancel wait RPC | Does not implicitly cancel local work |
| R09 | Cancel running tree | Accurate termination/uncertainty; no false success |
| S01 | Initial `read_chat_skill` | Compact core only, all mandatory rules retained |
| S02 | Section retrieval | Existing rich UI/DSL details still accessible |
| S03 | Multi-file read and search | Bounded, canonical, no command injection or arbitrary outside-root read |
| S04 | Existing history/output/reconnect | No regression in persisted records or isolation |
| U01 | Parallel timeline | Stable IDs, live progress, independent settlement |
| U02 | Registry | Effective active permissions inspectable and revocable |
| U03 | Ordinary tool rows | No Run/Deny workflow for normal authorized operations |
| U04 | Real cloud host | Verify actual tool response envelope, wait duration and concurrent calls; document limitations |

## 13. Evaluation and explicit exclusions

Measure on a representative local research/refactor scenario: 20 file reads, several searches, long test command plus concurrent inspection, several edits, and one voluntary permission request. Compare v0.28 with new implementation using MCP-call count, manual owner decisions, completed work while long process runs, startup skill bytes, end-to-end wall time, and correctness of steering. Do not invent token savings; measure token usage only if host exposes it, otherwise report bytes/words and calls as proxies.

Target: zero compulsory per-operation approval actions in normal authorized work; zero required extra session/permission handshakes; ordinary short operations return in one call when fast enough; independent research proceeds while another command runs; explicit agent permission requests remain available and visible.

Do not implement: a second session system, generic Event Bus, mandatory goal store, `complete_task`, compulsory progress reports, extra per-operation ACK, generic Code Mode interpreter, model context compaction/rewind, inference state estimator, or token meter. No automatic worktrees, no implicit broad permission escalation, no claim of native cloud steering. Do not require a separate user confirmation simply to read or edit an authorized project.

References for design inspiration (not dependencies): OpenAI Codex persistent execution and freeform patch, Claude Code specialized research tools and permissions, Freehand minimal harness/progressive skill loading. The concrete implementation authority is the audited v0.28 source and owner corrections in this document, not another harness's exact protocol.
