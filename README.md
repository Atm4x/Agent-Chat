# Agent Chat — v0.107 migration candidate (runtime package v0.97.0)

[Desktop build and dependency setup](BUILD.md) · [Agent pool guide](AGENT_POOL_GUIDE.md)

Native Rust/Rune desktop messenger for direct, explicitly authorized user–agent communication. It does not create, manage or extend the execution of agents. It exposes a local MCP Streamable HTTP endpoint while running.

## Managed agent pool (v0.125 baseline candidate)

Independent conversations, six local slots, Workers, and one optional Leader chosen by the owner through Dot onboarding. Set up via **Agents → Setup → Copy setup for Dot**. [The pool guide](AGENT_POOL_GUIDE.md) covers paired handoffs, role selection, idle policy, reset/restore, and the boundaries of Windows Hello and host control. The separate [Leader prompt](skill_sections/leader.md) binds it to the typed control feed.

## Build

- Rust 1.100.0, Git, Python 3.11+ (dependency restoration).
- Linux: C toolchain, libxkbcommon development library and an X11/Wayland environment.
- Windows: MSVC C++ build tools and Windows SDK; see [the Windows build guide](BUILD.md).
- For locked offline builds, obtain the separate dependency export described in [BUILD.md](BUILD.md). It is not included in this repository; a Rune Git bundle alone is not the registry vendor export.

```sh
python prepare_vendor.py /path/to/pinned-dependency-export.zip
cargo build --locked --offline
cargo run --locked --offline
```

Rune is pinned to `6efcb2210897bbeac44dcb50f72edeec2c490586`. The dependency export is verified by SHA-256 and restored without applying any legacy Rune engine patches. Five downstream patch entries remain, all pinned to the same Rune revision. Historical `apply_vendor_patches.py`, `vendor_patches`, old deep-probe scripts and R&D fixtures are retained only for old source archives: do not run them against the new vendor. The application-specific Rune Kit extension is still a local crate; its migration status is documented in `evidence/v107/PROFILE.md`. The separate RaTeX parser/layout extension remains unchanged. Reuse an existing target only when built from this exact dependency set; use a fresh target after migration. No network is needed for the locked build.

The optional v0.121 continuous-history candidate (wheel exhaustion, elastic edge claim and bounded detached selection) is separate from the stock build. See [`rune_candidates/README.md`](rune_candidates/README.md) for the exact reversible candidate preparation, feature flag and acceptance limits. Do not apply it for ordinary builds.

## Running

Default MCP endpoint: `http://127.0.0.1:8765/mcp`. History: `agent-chat.sqlite3` in the working directory. `AGENT_CHAT_PORT` and `AGENT_CHAT_DB` override these. Only run one instance per database. `--server-only` runs without the desktop. `AGENT_CHAT_CPU_ONLY=1` enables Rune's CPU-only rendering for machines without a GPU.

Configure the agent's approved Streamable HTTP MCP client to connect on the same host if permitted. `read_chat_skill` returns the compact SKILL.md core; detailed visual DSL and other sections are loaded with the optional section parameter. Keep resume and session tokens private. The channel returns only the latest user message after a cursor, not the full conversation. Local controls do not contact an agent; an explicit send action sends the preview as an ordinary user message to that chat. UI variable state is scoped to a message/block. Changed scalar and structural values, reactive collection overrides and quiz state are persisted locally in SQLite, independent of the history and owner approval state.

The MCP listener is loopback-only, rejects browser Origin headers and has no TLS/remote routing/central provisioning. Any local process can register a new agent ID; tokens isolate existing sessions but this isn't an OS security boundary. Database and tokens are stored locally in plaintext; use a protected directory. Do not expose directly on a network. Dots v0.2 integration was reported working by the user; v0.4 has not been tested with a live Dots subagent. `No observed activity` means no current observed calls or local operation, not a liveness guarantee. History uses message-boundary-aware cursor pages; older records are accessible through Older/Newer and local Search.

## Native frame profiling (v0.94)

Set `AGENT_CHAT_FRAME_PROFILE` to a new local file path before launching the desktop application. The optional profiler writes at most 4,096 JSONL records with frame sequence, outcome, completeness, phase invocation counts, inclusive/exclusive nanoseconds, and Rune update/encode timings. Existing files are never overwritten. The profiler records timings only, not messages, paths in messages, draft text, or input events. It uses Rune's native callbacks and also distinguishes application View phases (palette, chrome, timeline, composer and root). Several balanced redraw attempts sharing a sequence are accounted together. Ignore incomplete records and do not sum inclusive parent/child times. The profiler itself may perturb native frame pacing; it measures host wall time rather than GPU completion or thread CPU time.

For the controlled Linux CPU-rendered workload, use `AC94_BIN=/absolute/path/to/agent-chat AC94_EVIDENCE=evidence/my-profile python tests/frame_stages_v94.py`, then `python tests/frame_report_v94.py evidence/my-profile`. The workload sends 12 initial rich messages and measures 12 additional arrivals; no user messages are submitted. The report checks balanced stage accounting and excludes records without a View rebuild. Use a distinct evidence directory for each run. See `evidence/v94/PROFILE.md` for measured results and limitations.

## Asynchronous history search and navigation (v0.123)

Search still matches literal substrings with the original six-hit keyset query and exact SQLite ASCII case semantics. Explicit Find/Enter and page changes run on one cancellable read-only WAL connection, independent of the primary Store mutex, and show a pending status. A newer request supersedes the earlier one; closing or changing conversations cancels it. Results are scoped to the submitted chat epoch/reset revision and come from one committed read transaction per page, not a live subscription. Arriving records do not invalidate ordinary results. Actual resets/deletions and chat switches clear the page, and result navigation validates its source scope. Search does not acknowledge messages. The reader opens the existing file-backed database, never invokes Store initialization or changes journal mode; in-memory/non-WAL/unopenable databases fail explicitly rather than blocking the UI with a fallback. External replacement of a database file while the app holds it open remains unsupported (one instance per DB).

Set `AGENT_CHAT_HISTORY_PROFILE` to a new local file path to record at most 256 explicit search/reveal operations, with at most 64 inclusive phase intervals per operation. Search now records `search_submit` and `search_adopt` separately; the latter includes background queue, reader and SQL durations, not additive UI phase durations. Records contain operation kinds and timing only; no search terms, message text, conversation IDs or paths. Use it with `AGENT_CHAT_FRAME_PROFILE` for correlated diagnostics. Explicit Find/Enter, pagination and reveal use the existing native instant transaction; ordinary history scrolling and manual group folds keep their existing motion. See `evidence/v123/PROFILE.md` for matched pixel-marker and concurrent MCP measurements. The separate continuous-history and Rune candidate flags remain opt-in.

### Optional exact search index (v0.125 candidate)

Set `AGENT_CHAT_HISTORY_SEARCH_INDEX_PREVIEW=1` before launching to allow the existing search lane to keep a disposable 3/5-byte negative filter for one conversation. The default is still the exact SQL scan. Three completed eligible scans taking at least 75 ms each can admit an optional build **after** the third reply is published. Superseding/closing requests cancel the build; the build has an eight-second admission deadline checked by the reader and signature loop. It retains only row IDs and bounded folded signatures (112–1792 bytes per row), with a 32 MiB logical admission charge and at most 32,768 rows. This is not a process RSS limit. Conversation reset/switch discards it; same-conversation closing retains a completed cache. On budget or deadline rejection the scope stays on exact scan. Short queries and dense candidate sets use exact verification/scan. Each indexed result is verified with the same literal SQLite expression and keyset/snippet semantics; hashes never prove a match. Refresh uses the existing history revision/changed-row tables in the result transaction, and a failed refresh or commit discards the cache. No schema change, TEMP table, new writer trigger, extra read connection or dynamic SQLite extension. The database stays read-only and `query_only=ON`. See `evidence/v125/PROFILE.md` for measured costs and outstanding gates.

## Current execution policy (v0.32+)

The chat uses the existing native anchored popup (Project, Access, Activity, Settings). Sensitive-action and owner-proof requests appear directly above the composer. The signing shield reports actual signing status. The Send button or Enter sends; Shift+Enter inserts a newline. Queued, Delivered and Read (explicit ACK) are compact labeled receipts. The composer’s **+** button, native drag-and-drop, and clipboard file paste (Ctrl+V) add removable file cards. Only exact path strings travel in the message attachments array, without opening/uploading files. Raw clipboard images and Settings → Attach image… create a removable preview card, sent only with Send. Use `rg` for repository search.

Ordinary operations in a trusted local execution connection run directly. No new read/project/host scope request or per-call Run/Deny is required. Owner-controlled connection/project trust is a single enable/disable control, with optional parallel shell scheduling; legacy restrictions and revocations are preserved. Shell runs under the worker's OS identity, not in a sandbox. `request_operation_permission(request_id,title,reason)` now asks only for a specific sensitive decision; it cannot expand OS access or satisfy host-required authorization. Decisions are session-bound and appear in inbox/registry. Special owner identity and graceful-close protocols remain independent. Steering, idempotency, queue, checkpoint and output APIs are unchanged. Older descriptions of scope grants and per-command approvals are historical.

## Architecture

- `store.rs`: SQLite persistence, identity and session authentication, cursor-based latest-message delivery, idempotency, exact per-message receipts.
- `mcp.rs`: rmcp tool schemas and calls, Hyper HTTP listener, bounded wait.
- `dsl.rs`: shared typed AST, structural value state, pure bounded expressions, component/action schema and structural resource limits.
- `presentation.rs`: CommonMark fence segmentation, compiled message cache input, Rune Kit Markdown and native visual components, per-message reactive controls and scoped actions.
- `ui.rs`: dark graphite Material-inspired messenger, chat list, avatars, unread counts, separate drafts, borderless agent responses and right-aligned user bubbles and native composer.
- `math_worker.rs`: RaTeX native parse/layout and RM01 binary encoder. `--math-worker` invokes only the math worker, not the chat server.
- `extensions/rune-kit`: pinned Rune Kit copy with an adapted desktop math-worker transport. Reuses upstream Markdown, inline math baseline, glyph rasterization, math caches, chart and control implementations.
- `extensions/ratex`: relevant RaTeX 0.1.16 source crates from the supplied archive, with offline dependency adaptations described in THIRD_PARTY.md.

Math: text, inline `$...$`, display `$$...$$`, `\\(...\\)` and supported math/latex fences. Native layout/rendering, no WebView or JavaScript. A child process runs RaTeX; host deadline 750 ms, input cap 16 KiB, output cap 1 MiB, Linux address-space cap 256 MiB. The existing Rune decoder validates wire geometry and raster allocation bounds. This is process isolation, not a complete OS security sandbox. Windows resource isolation is not yet verified. Invalid/unsupported formula falls back to visible source. The optional mhchem extension and broader system-font fallback from RaTeX's full renderer are not integrated.

The DSL is independent, not a copy of any proprietary UI language. Supports typed native nodes, pure arithmetic/boolean/string expressions, charts, native controls, conditions and bounded vector scenes. It has no arbitrary JS, JAX, filesystem/network operations, remote image fetch or link navigation. Chart datasets in demos are illustrative, not measured research results. See SKILL.md for exact syntax and limits.

## Acceptance

```sh
cargo test --locked --offline
```

The thirteen unit tests cover routing/reconnect, exact persistent receipts, expressions, structural validation, Markdown fence extraction, scoped state and math layout. `tests/http_acceptance.py` is a real MCP client for the original transport; `tests/visual_acceptance.py` is a native X11 acceptance driver requiring Python Xlib and Pillow, a clean DB, a running 1200×850 window at origin, and `AGENT_CHAT_URL`. It exercises slider → expression → graph → explicit MCP send, local state across tabs, composer round trip, isolation, reconnect and visual examples. `tests/visual_acceptance.py` is the historical v2 fixture; its hardcoded coordinates do not match v3. `tests/visual_v3.py` exercises continuous plots, hover readout, heatmaps, embedded PNG/Markdown, cross-tab state, explicit send, and reconnect in the v3 window. Evidence is under `evidence/v3`. The prebuilt Linux x86_64 binary is a stripped development build, not a Windows build. Screenshots are from Xvfb with Rune CPU rendering.

## v0.3 presentation changes
Near-black surfaces (`#080a0d`, `#0c0f13`) with limited blue accents, borderless agent prose, calmer embedded cards, differentiated primary/secondary action buttons. `plot.rs` provides native continuous function plots with multiple curves, sampled markers, interval bands, axes, hover readout and reactive heatmaps. `inline_image.rs` resolves only bounded embedded raster data URLs via Rune’s own decoder and bounded recent-image cache; no arbitrary filesystem/network access. See SKILL.md for the public DSL.

## Read receipts
A gray single check means a user message was saved and sent; a blue double check means the agent explicitly acknowledged that message via `ack_message` after `pull_messages` or `wait_message`. Pulling alone does not mark read; skipped earlier IDs are not acknowledged. Receipts persist in SQLite and an existing database is upgraded automatically. Agent messages remain unread until the focused, visible live conversation reports geometric visibility of an unread message row. The cumulative read frontier advances only through that observed message ID, never the newly loaded page head. This is not proof of human attention; archive browsing does not advance it. The header offers a jump to the latest message. Agents can query their own outgoing message via `message_status`. Existing clients must follow the updated SKILL.md to emit acknowledgements.

## v0.4 listening state and composition
A session is Listening while an authenticated `wait_message` is actually blocked. RAII releases presence on return or cancellation; reconnection rotates the session identity. Tokio Notify replaces periodic inbox polling, with subscription preceding the inbox read to avoid lost wakeups. A bounded request does not guarantee agent liveness between waits. The DSL adds native section, tabs, disclosure, radio, switch, form, donut, and parametric chart nodes. The independent language is documented in SKILL.md; it is not a full implementation of any proprietary UI product. Form submission is explicit and includes only whitelisted fields. See tests/visual_v4.py and tests/presence_v4.py for v4 acceptance.

## v0.5: wait countdown, retained conversations, local owner approval MVP

The maximum and default `wait_message` duration are 120000 ms. The timer reflects the server's monotonic deadline; a client or transport can impose a shorter deadline. The UI shows the countdown in both the chat header and sidebar; registered idle sessions are distinct from blocked waits. Disconnect retains all stored history. The header's three-dot menu offers an explicit local two-step deletion; there is no MCP delete tool.

Windows-only native WebAuthn adapter: the supplied dependency archive uses `windows = 0.62.2`, already present in the pinned bundle. The app directly uses that version with Foundation, WindowsWebServices and HWND-related features. `owner_platform.rs` uses the real Win32 WebAuthn API, platform attachment, required user verification and the active HWND belonging to this process. No password/PIN imitation on Linux. `approval.rs` checks the pinned ES256 public key using ring, the RP ID, exact client-data bytes (fixed origin, operation and challenge), UP/UV flags, and the typed request. The compact v1 canonical format is fixed field-order JSON of the typed structure (not general JCS). It rejects unsupported COSE/flag formats, including backup-eligible credentials; compatibility with real Windows Hello credential output requires native testing.

The trusted-device panel enrolls a local credential, verifies possession, shows its fingerprint and explicitly pins it for the **local** broker. Revocation requires native verification. The local pin lives in `owner_config`; the dedicated `owner_approvals` table holds pending records and temporarily retains assertions needed for verification/reservation (not ordinary history or logs); terminal transitions remove the proof. A protected database directory and one process per database are required. On first opening an old DB, SQLite VACUUM INTO creates a consistent pre-v05 backup beside it before schema changes. The broker refuses replay, invalid sessions, expired or changed requests, and unsaved drafts. On restart pending/authorized work is revoked and interrupted execution is unknown, never retried.

The only supported action is graceful quit of this current Agent Chat instance. The trusted approval panel is not part of the untrusted message DSL. It cannot grant other processes, arbitrary commands, or platform permissions. External Dots trust registration and independent external signature verification are **not implemented**. Native Windows Hello pairing/prompt/close and Windows compilation of the full app have not been tested here. Linux shows the approval controls disabled; test signing keys exist only in Rust unit tests. 15-minute capability sessions are deferred until native MVP verification. See SKILL.md for the exact MCP contract.

## v0.6.0 — data-driven presentation
Derived state with validated dependency ordering, immutable typed datasets, sortable/filterable/selectable data tables, reusable row templates, snapshot-based batch updates, badges, callouts and reactive signed waterfall charts. See SKILL.md for the complete public protocol. Owner approvals, the transport, persistence and Windows integration remain unchanged from v0.5.0.


## v0.7 — external identity evidence and asynchronous Windows Hello

A separate external verifier challenge/response contract now exports public credential material and a WebAuthn proof only after a trusted desktop click. Registration and exact-message confirmation use a dedicated domain, request type and session-scoped SQLite table. The verifier independently checks and pins the key after explicit approval in its trusted channel. This app cannot register credentials in Dots or grant its permissions; attestation is none. See SKILL.md and tests/verify_external_identity.py.

All Windows Hello operations (enroll, revoke, local action approval and external confirmation) run in a single non-blocking worker. The GUI captures HWND on the GUI thread, passes a numeric handle to the worker, and the worker validates the window/process again. Completion is polled without join. Native Windows Hello may still be modal and restrict parent input; the application event loop is not blocked by the call. Linux is fail-closed and cannot imitate Hello. Actual Windows Hello and Dots trust configuration require native acceptance testing.


## v0.8 — Choice Cards and Quiz

`choice_ui.rs` defines the validated selection binding, option schema, structured response codec and local quiz state machine. `choice_cards` supports image cards, single and bounded multi-select with explicit submission. Bindings use existing writable document state, so choices compose with derived variables, charts, tabs and forms. The MCP payload is still an ordinary user message, not a privileged authorization. The user bubble formats valid choice responses as a compact selection summary while the stored JSON stays unchanged. `quiz` supports single/multiple answer questions, navigation, progress, exact set scoring, feedback and retry with no automatic network traffic. Quiz answers are part of the client-side document. The state is ephemeral, not persisted across app restarts. See SKILL.md for full schema and examples. `tests/visual_v8.py` exercises the native choice and quiz widgets with a real MCP client; `evidence/v8` records screenshots and the acceptance log. No changes were made to MCP transport, SQLite schema, Windows Hello or owner approval contracts. Windows and live Dots have not been retested on v0.8.

## v0.9 — Incoming delivery, activity and reusable visual UI

The supplied extensions.zip snapshot is the base of this release; its typed owner actions and external proof-only proposals are retained. The archive's historical Windows logs refer to the supplied baseline, not this release. The receipt-specific standalone `tests/action_receipt.py` referenced by ACTION_RECEIPT.md was not supplied.

Committed incoming messages now emit a store notification. The Rune loop is awakened by that event and also uses its native scheduled poll (150 ms nominal fallback). User input is not required for refresh. Incoming intermediate messages remain in history, and identical idempotent retries do not produce a new notification.

`set_agent_activity` accepts thinking, working, typing, polling, idle; active statuses expire after 1–120 seconds (default 30). Pulling implies a short polling status unless an explicit activity is active. Blocked wait status overrides those labels. Final messages clear activity; intermediate messages preserve it. These are public agent-declared statuses, not internal reasoning or lifecycle guarantees. The default 120-second blocked wait is unchanged.

Windows uses the system notification sound (MessageBeep) and taskbar flashing (FlashWindowEx) for incoming messages needing attention. Sound can be toggled in the GUI or disabled at launch with AGENT_CHAT_MUTE=1. Unread totals appear in the title and chat list; there is no native toast or taskbar overlay count. Linux has no platform sound/flash implementation. Windows behavior has not been run on this release.

The visual DSL adds reusable parameterized components, clickable directed acyclic flowcharts, and sampled orthographic mathematical surfaces with state-controlled viewing angles. Changed visual state persists by immutable message ID in a separate SQLite table; restoring state never executes a send action. No arbitrary code execution, external image URLs, new authorization or platform permissions are introduced. See SKILL.md for schemas.

## v0.10 — native graphics runtime

`graphics` is a bounded declarative vector scene: reactive geometry, local hit testing, translation, rotation, scaling, quadratic/cubic paths, even-odd polygon fills, selectable shapes and atomic local event updates. Optional timelines bind `scene_time` in seconds and `scene_progress` to geometry expressions. Playback is explicitly started by the user; no execution or network access. The ordinary `plot` node now includes horizontal zoom and pan with fresh function sampling, auto-scaled Y, drag controls and reset. Camera and playback positions are ephemeral; declared UI values still persist through the existing visual-state mechanism. See SKILL.md for the schema.

## Local image attachments (v0.11.0)

Agents can send local screenshots and rendered plots with the authenticated `send_image` MCP tool. The request names an absolute local file, not Base64; the image is validated off the GUI thread and the original encoded bytes are committed alongside the message in SQLite. The user can expand and copy a preview; six recent attachments per selected chat are automatically previewed, while older attachments can be opened individually. History survives source deletion and application restart. Settings → **Attach image…** opens the platform's native file picker and attaches a draft snapshot; Ctrl+V also accepts a raw raster image without a path. Text, path attachments and one snapshot are sent atomically. `read_message_image` provides bounded same-chat user image previews as standard MCP image content. On Linux the chooser needs a functioning native desktop portal. A later source-file change does not change the stored snapshot; the agent must verify the hash when accessing the selected path. See SKILL.md for the exact protocol and limits. File picking on Windows and the Windows clipboard remain untested here. No token streaming, generic file transfer, or automatic local-path resolution in the DSL.

## v0.12.0 — presentation and bounded simulation

Merged the supplied THIRD_PARTY v0.9-derived owner-message signing changes into the v0.11 local-image branch. The signing lease is fixed at 3600 seconds from issuance, with the original 120-second challenge window; this is not an action permission. The composer shield reflects the live local lease and opens the trusted device panel. Completed identity/approval cards do not occupy the ordinary message timeline. A reference independent verifier is included in `tests/verify_owner_messages.py`. No live Dots registration or Windows Hello runtime verification is claimed.

Rune Markdown uses its native syntax highlighter and a source-copy code frame. Semantic text colors and `rich_text` spans support colored inline values, table columns and metrics. The `graphics` simulation mode adds fixed-step local state, bounded transition rules, click events, and controls, without arbitrary script execution. See SKILL.md. Full incremental dependency invalidation, keyboard game input, numbered code gutters and persistence of running games are not implemented.

## v0.14.0 — focused input and incremental derived values

- Native physical keyboard input for local simulations: arrows, physical WASD, and Space. Start the scene and click its canvas. Held keys are sampled by the fixed-step simulation. An optional `press` update is applied once per physical key-down, never for OS auto-repeat. Input belongs to the focused canvas, not the application window. Pause, focus loss and hidden scenes clear held keys; ordinary chat editing and app shortcuts retain their meaning.
- `graphics.spec.shapes[].repeat` describes a bounded indexed family of primitives. The count can change reactively; each rendered instance receives a read-only `shape_index` and its own hit target. This is geometry instancing, not a mutable ECS or a scripting engine.
- Derived variables use a compiled dependency plan and a result/error cache scoped to the compiled visual block. Only expressions with changed dependency values are evaluated; unchanged intermediate results do not invalidate descendants. Numeric identity preserves signed zero. This optimization concerns derived expressions, not all layout or graphics rendering.
- Simulation/graphics and derived expressions are checked for operator arity before rendering/starting. Existing scalar, event, and expanded geometry budgets remain enforced. No changes to the MCP, image attachment, SQLite, or signed-message trust contracts.
- See `SKILL.md` and `tests/runtime_v13.py` for the new contract and a native keyboard arcade example. Linux offline locked build and native X11 acceptance passed; Windows and live Dots have not been retested.

## v0.14 practical UI

- Clickable HTTP(S) links and absolute local file paths (reveal, never execute).
- Named code fences group into independent collapsible file stacks with per-file copying and syntax highlighting.
- Authenticated `validate_message` and strict `send_message` admission (explicit `force:true` for invalid visual drafts). Shared message framing and semantic checking are independent of Rune, including in the headless build.
- Composer: attachment on the left, signing status on the right, with remaining-time tooltip. No signing or approval protocol changes.

See `tests/practical_v14.py` for the MCP regression. Native acceptance under Linux uses an intercepted OS opener to verify navigation dispatch, plus a real X11 clipboard. Windows Explorer and Windows Hello require Windows acceptance.

## v0.15 — scientific report composition

`layout_model.rs` owns the headless schema and validation for flexible boxes, typography and normalized segmented indicators. `layout_ui.rs` maps these to native Rune flex/grid and text styling. The original row/column/grid/card nodes remain supported. Plain tables can use column weights, horizontal separators and semantic tones without per-cell panel fills. `graphics_model.rs` and `graphics.rs` add transparent/centered scenes, coordinate labels, rounded rectangles, dashed strokes and end arrows. Mathematical labels use the existing bounded RaTeX worker and raster cache, without enlarging the bitmap past its intrinsic dimensions. Text labels use native Rune text and fixed font sizes, so extremely narrow viewports may clip labels; labels are painted as an overlay above shape geometry. Full SVG import and hierarchical graphic transforms are not part of this release.

`tests/report_v15.py` supplies five native fixtures based on user-provided scientific report screenshots; their data is illustrative and not an independent experiment. The same headless admission validator checks these nodes before storage. The existing MCP, owner and persistence protocols have not changed. See `SKILL.md` for the public contract and `evidence/v15` for tests and screenshots.

## v0.16 — workspace review

Added headless-validated `file_tree`, `diff` and `benchmark` components, with native collapsible rows, path copy/reveal, exact unified hunk copy, line numbering, and direction-aware reactive benchmark comparisons. These are views of agent-supplied data, not a filesystem browser or Git client. Optional per-view absolute root resolves relative paths for explicit user navigation. At v0.16 there was no persistent chat-wide project binding; v0.23 adds it below. No arbitrary file reads, patch application, or additional MCP permissions. See SKILL.md and `tests/workspace_v16.py` for fixtures and acceptance checks.

## Local tool proxy (experimental)

Optionally select a project locally before launch, e.g. in PowerShell (project selection is not required for local execution):

```powershell
$env:AGENT_CHAT_PROXY_ROOT = 'D:\Projects\Example'
.\agent-chat.exe
```

The launcher default is used only when there is no per-chat project selection. Clear the selection and unset the variable to work without a project; the canonical application working directory is then the starting directory. Disable Access to revoke local execution. The desktop user reviews the exact operation, project and potential permanent removal in an app-owned timeline entry. `request_local_tool` only queues; `get_local_tool_result` returns the actual result. Supports Git status, fetch of configured `origin`, and one project-relative regular file removal. No generic shell passthrough. Tool authorization is distinct from message signing and platform permission. See SKILL.md for the full lifecycle, limits, and trust boundary. No Windows execution test yet; the Git fetch acceptance used a local fixture remote, not a live authenticated GitHub connection. Process tree isolation, configurable per-operation policies and multi-project UI are not implemented. Git config/credential helpers are trusted local configuration and output may contain sensitive local data. Do not use an untrusted repository.


## v0.17.0 — audited terminal environment

The owner can opt into a general-purpose non-interactive terminal instead of implementing every CLI operation as a separate tool. It uses the existing tool timeline and actual execution results, not agent-authored logs. The selected shell starts in the authorized execution directory (optional project, launcher project, or application working directory), with the local account's permissions. It is not a filesystem sandbox or a new source of platform permissions.

Windows (native Windows PowerShell 5.1):

```powershell
$env:AGENT_CHAT_PROXY_ROOT = 'D:\Projects\my-project'
$env:AGENT_CHAT_TERMINAL_BACKEND = 'powershell'
.\agent-chat.exe
```

For WSL, set `AGENT_CHAT_TERMINAL_BACKEND` to `wsl` instead. WSL must already be installed with a default distribution and `/bin/sh`. The project must be on a local Windows drive. The bridge invokes `wsl.exe --cd <drive path> --exec /bin/sh -c <command>`. No distribution or executable can be selected by the agent. Linux: set `AGENT_CHAT_TERMINAL_BACKEND=sh` and `AGENT_CHAT_PROXY_ROOT` to an absolute directory before launching the desktop executable. Terminal execution is disabled by default; `--server-only` does not allow terminal requests.

1. `get_terminal_environment` reports the owner-selected environment (not a grant).
2. `request_terminal` queues the exact command, including all lines, with a unique request ID. The native card shows the shell, starting directory, timeout and entire command. User clicks Run locally or Decline. The agent cannot approve the card via MCP.
3. `get_local_tool_result` returns the application-recorded result. The same row changes from pending to running to final state. The original command, stdout, stderr, exit code and elapsed duration are stored locally. Collapse/expand and Copy result work as in the v0.16 timeline.

Commands use a fresh shell process per request. There is no persistent shell session, PTY, or interactive stdin yet. Live pipe output is supported as of v0.18.0. Preview capture is bounded to 64 KiB per stream before lossy UTF-8 conversion, with truncation/incomplete-output markers. v0.28 stores bounded settled raw bytes separately. Timeout defaults to 120 seconds (1–600 seconds allowed). Timeout attempts to terminate the direct child and preserves captured output; descendant processes and side effects may remain, especially with WSL. An unknown result is not automatically retried. Windows output encoding and Windows/WSL execution require native verification.

This records only commands explicitly routed to Agent Chat. Commands invoked directly by a Dot through a built-in tool, another app, or a terminal outside this bridge do not appear in the timeline. Agent Chat does not intercept internal platform tool traffic, private reasoning, or hidden commands. Existing typed operations remain available for compatibility. There is no MCP-server aggregation requirement.

## v0.18.0 — live execution timeline

In v0.18.0, the tool card opened automatically; v0.19.0 replaces that behavior with grouped, manually expanded activity. Running commands expose actual captured stdout and stderr plus elapsed duration while the process is still alive. The same durable SQLite record is updated at most once per 250 ms when output changes, or approximately once per second without new output. Terminal previews remain bounded to the first 64 KiB of each stream, before lossy UTF-8 conversion. The older typed Git operations have an 8 KiB preview limit. A noisy process may reach that limit before it exits; the truncation marker is not a full transcript. Programs that buffer output may not produce visible output immediately. Final state and output replace the running snapshot atomically. The command card can be collapsed while execution continues.

`get_local_tool_result` returns the current snapshot, including partial output. `wait_local_tool_result(message_id, timeout_ms?)` uses notifications rather than caller-side repeated polling: it returns `{message_id,call,finished}`. Default and maximum wait are 120000 ms, zero is a snapshot. `finished` is false when the wait deadline arrives while pending/running. Canceling the MCP wait does not stop the shell. Authorization rules are unchanged. Only the authenticated logical conversation may retrieve its results, including after resume (v0.28). A restarted application marks interrupted running operations unknown; it never replays them. Terminal logs contain actual local process output and should not contain secrets intentionally.

The native acceptance fixture `tests/terminal_v18.py` exercises a staged shell command, snapshots stdout and stderr before exit, waits concurrently through another authenticated MCP transport, verifies final output, checks timeout and isolation, and checks that only one tool row was created. See `evidence/v18` for test logs and actual screenshots. This is a Linux/X11 test, not a Windows or Dots runtime test. Persistent shell state, PTY/ConPTY, separate per-agent process supervision, process-tree cancellation and output beyond the capture limit are not yet implemented.

## v0.19.0 — compact tool timeline

Consecutive app-recorded tool calls between chat messages form one automatically derived expandable activity group. User messages and both intermediate and final agent messages separate groups. A late result stays in its original record. The agent never supplies a group ID; the GUI uses the first call ID internally only for stable expansion state. The collapsed group has a single row: a cosmetic command-type icon, the current or most recent command, count, pending/running/issue indicators and a right chevron. Expanding it reveals one compact line per recorded call. Expanding an individual call shows its exact command, working directory, output, exit code and duration. The only approval buttons are inside that call's review details. Approving a command does not automatically expand other rows or groups. A running row has a subtle left-to-right animated highlight; it is not a progress percentage.

The grouping model does not affect execution, authorization, transport, or durable message IDs. The original v0.19 desktop window read at most 1000 raw records. v0.24 replaces this with cursor-based pages of conversational messages and their complete tool runs. For closed calls, the desktop query omits stdout/stderr; expanding a call materializes its stored output, including live updates. Open state is local to the GUI session.

See `tests/timeline_v19.py` and `evidence/v19` for native acceptance. The 100-call stress group is deliberately synthetic fixture data, and the final terminal call is an actual shell execution approved through the native interface. The old v0.17/v0.18 coordinate-based GUI scripts are retained as historical evidence, not current-layout click drivers.

### v0.20 — Diff review

See `SKILL.md` for `prepare_diff_review`, public GitHub PR import, local tool-result import, split/unified modes, line annotations and numbered code. See `NEXT_AGENT.md` for the maintained handoff, audit and remaining limitations.


### v0.21 — Mixed Git review

The diff viewer reuses Rune Kit word-change ranges in both Unified and Split. `prepare_diff_review` accepts text changes alongside binary summaries, empty files, renames/copies and mode changes. Metadata-only files have no invented hunks or line annotations. See `SKILL.md` and `NEXT_AGENT.md` for limits and acceptance commands. The native fixture also verifies import directly from the actual approved terminal command result.


### v0.22 — per-file virtual diff

The custom review chrome stays intact. Short files retain natural inline size. A larger opened file has its own vertical viewport (up to 360 logical pixels) with a Rune Kit scrollbar and indexed virtual rows; no review-wide scroll container or page-per-hunk navigation is introduced. Hunk/file folding, metadata, notes, copy and both modes remain. The native Rune Kit similarity alignment helper is reused for changed runs. The former 512/768-line and 32-hunk caps are replaced by byte budgets: 60,000 input/aggregate patch bytes, 2,048 bytes per hunk line, 12 files and 32 notes per file. A standalone diff block can use the existing 64 KiB message byte budget; other blocks still have the 32 KiB cap. Since v0.25, larger patches use the separate immutable snapshot protocol described below.

The offline Linux acceptance in `tests/review_v22.py` imports a genuine 10,000-line Git patch, sends it through MCP, and verifies a last-line annotation. `evidence/v22` includes the top and bottom of the same file and the Split view. See `NEXT_AGENT.md` for the precise remaining limits and next tasks.


### v0.23 — Project context

Use **Project** in a conversation header. Enter an existing absolute local directory or Browse, then Save project. Use launcher default removes the per-chat binding. The selected path is persisted in the additive `chat_projects` SQLite table, separate from messages. Each chat can use a different root. Relative links, named code files and rootless local file-tree/diff views reveal paths under the current selection on click; explicit review roots remain fixed. A missing root or an escaping canonical path is rejected. This is navigation, not an automatic filesystem reader. Historical rootless relative links use the currently selected project; do not assume they refer to a past binding.

`get_project_context` exposes read-only context to the authenticated agent. Terminal requests retain the exact approved starting directory, and changing a binding invalidates pending requests; changing during running execution is refused. No change to per-command confirmation or signed-message trust. The old environment-based setup remains available as a default. See `SKILL.md` and the v0.23 handoff for verification and limits.


### v0.24 — History runtime

Search in the selected conversation through the header. Search matches literal substrings in ordinary message text and recorded tool commands, paths, working directories, stdout and stderr. It returns six compact snippets per results page; select a result to open its historical page, expand the relevant tool group and call if necessary, and reveal the record. Search is local GUI functionality, not a new MCP tool or a way for agents to retrieve the conversation. ASCII matching is case-insensitive; other scripts match case literally. It uses SQLite scanning with a bounded results page, not a full-text index.

History uses indexed message-ID keysets (no OFFSET over the entire history). A page includes up to 32 ordinary/intermediate conversation messages and their complete intervening tool runs, plus any leading calls. This preserves existing automatic tool grouping, including runs larger than the former record limit. Older and Newer switch pages; Latest restores the live tail. A historical page keeps its ID range while new ordinary messages arrive, and newly arriving messages are not marked read just because the archive is open. Continuing a trailing tool run can extend that group without moving it into a new group. Search is scoped to the currently selected chat, and switching conversations resets the browsing/search state. Sending a text message or visual reply returns to Latest. No messages are deleted or rewritten by pagination.

The page is not a hard memory cap for enormous tool runs: summaries for the complete groups are loaded, and expanded group rows are not yet virtualized. Search runs on explicit submission, not each keystroke. A full history FTS index, continuous scroll-to-load, precise live-scroll anchoring and virtualized expanded tool lists remain future work. The previous MCP latest-only semantics, approvals, signatures and tool runtime are unchanged. See `tests/history_v24.py` and `evidence/v24/acceptance.md` for native Linux evidence.


### v0.25 — immutable large reviews and scientific layout

`prepare_diff_review` accepts an explicit project-relative `patch_path` in addition to raw patch, completed local terminal result, or anonymous GitHub PR URL. `storage` is `auto` (default), `inline`, or `snapshot`. Auto selects an inline block only when it fits the legacy limits; otherwise the returned standalone `diff_ref` block contains only a chat-scoped SHA-256 reference. Send the returned `text` without replacing its reference. Supply line annotations at import using `notes: [{path,side,line,text}]`. Imported snapshots are immutable and deduplicated within the conversation. The message validator checks local snapshot ownership/existence, including on forced sends. No additional read or execution grant is created by a reference.

SQLite stores a manifest separately from each file payload; the collapsed review needs no hunk payload. Opened files use the existing virtualized per-file viewport and a bounded row-model cache. A review survives deletion of its original patch or checkout and chat reconnection. Explicit chat deletion removes its snapshots. Bounds: 2 MiB raw patch, 256 files, 200,000 row descriptors, 2,048 bytes per hunk line, 32 notes per file/256 imported notes, 5 MiB encoded snapshot, 64 MiB/256 snapshots per conversation, up to 4 references per message. The 64 KiB chat message limit remains; ordinary inline reviews retain their previous caps. As of v0.28, exact complete captured terminal stdout can be imported directly up to the same 2 MiB patch bound; use a patch file for incomplete or larger output. No lossless patch-apply, arbitrary file-read, or new Git execution API.

New native `icon` node for general report layouts. Four screenshot-inspired scientific examples in `tests/report_v25.py` exercise graphics, boxes, math, typography and icons. See SKILL for the exact contract. The diagrams are illustrative fixtures, not independent mathematical results.

The native math rasterizer avoids the tiny-skia thin-rectangle fast-path assertion for boxed formulas by using path fills. An isolated render panic no longer terminates the whole native worker queue. Boxed and aligned formulas were checked in the Linux desktop fixture.


### v0.26 — interactive image comparison

Send the two images normally using `send_image`, then reference their returned message IDs in a standalone `agent-ui` block. See SKILL.md for the schema. Open the comparison to load the stored immutable snapshots, not the original files. Native Rune Side by side and Wipe modes share a bounded normalized camera, with drag-to-pan, 1–8× zoom and a draggable divider. Images retain their proportions. Only one pair is open at once, and closing or leaving the history page releases the view. Existing bounded image previews (1536px maximum edge) are used; this is not a full-resolution pixel inspector. No new tools, network reads or execution permissions.

## v0.27 — cooperative MCP steering

The native composer shows durable Queued / Delivered / Acknowledged receipts, a pending count, inline/notification delivery and Pause/Resume writes. A minute-long event-driven `read_inbox` is the preferred idle wait. See the first section of `SKILL.md` for the agent contract. Pending messages block new workspace mutations; approved requests become stale when the inbox advances, and the worker checks again before effects. Read-only research and chat/control remain available. Existing platform and local approval gates remain unchanged. The new `read_file` and strict Codex-style `apply_patch` tools use the same local approval, timeline, scope and worker. This is cooperative MCP steering, not native inference interruption or host lifecycle control.


### v0.28 — observable control plane, not an inference runtime

The existing dispatcher, persistent tool records, owner approval and steering journal are retained. The chat header separates observable activity (blocked inbox RPC, active MCP calls, local reserved/executing operations, pending tool reviews, last authenticated contact) from agent-declared progress. Registration is not online inference telemetry; the host's internal state, tokens, reasoning and completion remain unknown. Contact timestamps persist; active RPC counts are session-scoped RAII observations. The journal adds queued and approved operation events, and output-storage metadata; no duplicated transcript or lifecycle hooks.

Settled process output is immutable raw stdout/stderr (2 MiB/stream, 64 MiB/chat), stored separately from existing bounded previews in the operation's SQLite settlement transaction. `read_local_tool_output` pages by byte offset (up to 32 KiB). UTF-8 or base64 preserves exact retained bytes, SHA-256 and capture completeness are reported. The native tool details show raw capture status and allow copying retained data. Successful same-session terminal output can feed the existing diff snapshot importer directly, without passing a large patch through the model. Incomplete output is not treated as an exact patch. Quota exhaustion preserves the actual command outcome and preview but marks raw data unavailable. No unlimited log retention, output search, arbitrary file access or replay. Since v0.39, the same endpoint also reads live raw byte pages (see the v0.39 section).

Exact retry of a local `request_id` reads its prior attempt even during steering or after reconnect. New mutations still require a clear inbox and fresh local review. Result reads across resume are scoped to the logical conversation, not authorization grants; original session still determines approval and terminal diff provenance. See SKILL.md and `OPAQUE_RUNTIME_AUDIT.md`.

### v0.33 composer

File drop and multi-file picker create removable, clickable path-reference cards above the input and in sent messages. The attachment payload is an array of absolute path strings, not file contents. Clicking reveals the path in the file manager, never executes it. Existing image snapshots remain separate. `ask_question` is an optional advisory request with 2–8 choices and a custom answer; response is correlated in the ordinary inbox and does not authorize actions. Pending questions expire on session rotation/restart. The send button sits outside the input; Enter also sends. The original v0.33 text-only receipt is superseded by v0.34 below.


### v0.34 message origin and process cancellation

Owner-message receipt v2 authenticates the logical message, including ordered path references, question answer correlation and image metadata, under the existing temporary owner-unlocked signing session. This is authorship evidence, not execution permission or authentication of arbitrary referenced file bytes. See the reference verifier and owner identity section.

`cancel_local_tool(message_id)` and the native Stop control operate on existing scoped operation records. Queued work cancels without effects; running Unix terminal/Git work is signalled as a managed process group and retains its slot until settlement. Detached descendants may escape; no rollback is promised. Windows/WSL running cancellation remains unsupported.

### v0.35 history projection

History pages use transactional revision metadata and incremental row updates. Large expanded operation groups use native Rune virtual rows in the existing scroll area. The periodic refresh still checks metadata and expiry, but no longer reads and groups an unchanged history. First loads and structural page changes still load full pages. See `evidence/v35/acceptance.md` for measured synthetic projection performance and native regression scope.


## v0.36 — native Rune DiffView
The reviewer embeds Rune Kit DiffView per expanded file with Agent Chat's dark palette. Native syntax highlighting and changed-word emphasis, gutter range selection and Copy lines are available in Unified/Split. Copy hunks still returns the exact represented patch. Small reviews remain inline; larger files scroll independently. Added/deleted files show a single side in Split. The strict patch validator, immutable reference/import limits and authorization are unchanged. Only supplied hunk lines are available; missing full-file context is not reconstructed or read from the workspace.


### v0.38 — general reactive graphics

Existing graphics paint fields accept text expressions resolving to hex; scene label color accepts semantic or hex expressions. Bounded repeated scene labels support scalar expression values. The previous overall expanded-shape/label limits and computation budgets remain; no new widget or MCP tool. See `skill_sections/graphics.md`, `skill_sections/scientific.md`, `INTELLIGENT_UI_AUDIT.md` and `tests/reactive_graphics_v38.py`.

### v0.39 — live process output

`read_local_tool_output` now reads the worker's existing bounded capture before settlement, with optional `wait_ms` (0–60000). It returns `status`, `live`, `finished`, `available_bytes` and `timed_out` in addition to the prior cursor and capture fields. `has_more` refers only to the currently available prefix. The live SHA-256 and whole-stream UTF-8 classification are null until settlement. Waits are event-driven through the existing progress/settlement/inbox notifier (progress typically every 250ms–1s), not a new polling loop; steering may end a wait early and never implicitly stops the process. The capture is frozen at settlement; persisted bytes extend any earlier live prefix, unless persistence fails or the existing per-chat quota is exhausted. An open pipe at settlement remains incomplete. No new SQLite table, authorization path, stream ID, stdin capability or job runtime.


### v0.40 — managed Windows process preview

The owner reports that Windows Hello and real Sol integration were accepted previously; do not treat them as new unimplemented milestones. No new native Windows verification was possible in the v0.40 Linux environment.

Native Windows PowerShell and Git process-tree cancellation is now an **opt-in preview**: set `AGENT_CHAT_WINDOWS_JOB_OBJECTS=1` locally before launching Agent Chat. The ordinary Windows default is unchanged until native acceptance. Each operation has one private Win32 Job Object with kill-on-close and no breakaway flags. The same application executable starts a short internal gate process, assigns it to the job, performs current session/project/access/steering admission immediately before releasing a single start byte, and only then launches the intended executable using the original program, arguments, working directory and explicit environment modifications. Existing output capture and operation identity remain unchanged. Failed setup does not fall back to an uncontained launch. A confirmed cancellation requires the managed job to report zero active processes and the gate process to have terminated with the cancellation exit code. Normal completion keeps the reported command exit code; remaining job members are terminated on job close. This manages processes created in that job, not arbitrary external effects or OS services, and is not a filesystem sandbox or rollback.

Run the Windows-only tests on the actual Windows host using the pinned dependencies and appropriate Rust 1.100.0 target: `cargo test --offline --no-default-features --test windows_process_v40 -- --test-threads=1`. They use disposable folders and verify denied admission, native stdout/stderr/exit status and environment, descendant termination and isolation between two jobs. Enable the preview only for a controlled native acceptance run; these tests were not compiled or executed on Windows in this iteration. WSL remains unsupported for running cancellation: stopping the Windows launcher is not proof of terminating Linux descendants. No distribution-wide shutdown or arbitrary PID killing is introduced.


### v0.41 — bounded line and multi-file reads

The existing `read_file` accepts inclusive 1-based `start_line` and `end_line`, or `files: [{path,start_line?,end_line?}]` for 1–16 entries. Legacy `path` alone retains raw text. Extended mode returns ordered JSON in `call.stdout`, with exact text, actual line coordinates, total line count, per-file errors and continuation. Maximum 4 MiB scanned per file and 64 KiB serialized result across the batch. Each read is authorized through the existing read lane; no separate approval, no new search tools. See `skill_sections/terminal.md` and `tests/read_files_v41.py`.

### Composable overlays and pages (v0.43)

`carousel` takes a writable text `var` and `slides` with the same `{label,value,children}` shape as tabs. It lazily renders the selected page, preserving normal document state across page changes. `popover` takes `label`, optional `placement` (`bottom_start`, `bottom_end`, `top_start`, `top_end`, `left`, `right`), and arbitrary validated `children`. Its native overlay has transient scoped identity, one open popup at a time, and dismisses on outside press/Escape; nested popovers are rejected. `tooltip` wraps `children` with a native text hint. `disclosure` optionally sets `indent:true`, allowing trees of arbitrary child nodes with existing boolean bindings. Hidden content is validated and counted against existing complexity budgets. No new tools or execution rights. See `skill_sections/rich_ui.md` and `tests/composition_v43.py`.

### v0.44 — scoped reactive components

Stateful components inside a bounded `repeat` now own state keyed by stable row and component identity. Reorder/filter preserve state, removal releases it, and reinsertion starts with defaults. Existing visual snapshots persist instance overrides. Slider, checkbox, switch, select and radio support optional typed `on_change` assignments evaluated atomically from the pre-event environment with `event_value` and `event_previous`. No script engine or new MCP tools. See `skill_sections/rich_ui.md`.

### Legacy tag notation (v0.45 compatibility)

The same top-level `agent-ui` fence accepts a single tag tree as an alternative to JSON. This is Agent Chat's own bounded markup, not JavaScript/JSX execution. The first non-whitespace character `<` selects the tag parser; JSON remains unchanged. PascalCase tag names lower to existing snake_case `type` names. This section describes the legacy v0.45 spelling; modern JSX also accepts camelCase attributes and dedicated declarations/handlers. Double-quoted strings use JSON escapes; `{...}` wraps a pure expression, scalar literal, array or object. Use quoted strings for labels, enum values and writable variable names; unquoted names in expressions refer to state/derived/row values. Objects inside attributes use a second pair of braces, e.g. `state={{n:4}}`. All existing JSON property structures (including graphics `spec`) can be represented as object/array literals. Do not mix markup with raw JS. Legacy examples use action records. The modern frontend supports only the bounded callbacks documented below; no spreading, imports, arbitrary calls, eval or implicit side effects.

```agent-ui
<Document state={{n:4,details:true}} derived={{square:n*n}}>
  <Card title="Local experiment">
    <Slider var="n" label="Size" min={1} max={16}/>
    <Row>
      <Value label="N" value={n}/>
      <Value label="Squared" value={square}/>
    </Row>
    <Checkbox var="details" label="Show details"/>
    <If condition={details}>
      <Text tone="muted">Selected size: {{n}}</Text>
    </If>
    <Button label="Reset size" action={{kind:"set",var:"n",value:4}}/>
  </Card>
</Document>
```

- Child tags lower to `children`. `Text`, `Markdown`, `Math` can have literal trimmed text bodies (mapped to `text` or `tex`) instead of that attribute. Use a quoted attribute for exact whitespace or a literal `<`. Existing `{{name}}` string interpolation is unchanged; body text is not an expression.
- Operators: `+ - * / **`, `== != < <= > >=`, `&& || !`, ternary `condition ? yes : no`, parentheses, existing named expression functions. `+` is numeric, `concat` concatenates strings. `&&`/`||` use the existing eager boolean operators; ternary is lazy as existing `if`. Unary negation binds before exponentiation; use parentheses when ambiguous. This is not a general JS evaluator. Use literal objects/arrays for structured properties; expressions work only in fields that already accept them.
- `<If condition={...}>...children...</If>` maps to `then`; optional `<Then>...</Then>` and `<Otherwise>...</Otherwise>` are explicit branch slots. `<Tabs>` contains `<Tab label="..." value="...">...</Tab>`, `<Carousel>` contains `<Slide ...>...</Slide>`.
- At document root, `<Define name="Run" state={{count:0}}>...</Define>` defines a reusable component. Invoke with `<Component name="Run" id="run" args={{...}}/>`. Within a definition, `local.count` is a scoped reference, `bind("count")` a scoped writable binding, `param.name` a parameter reference; quoted `"local.count"` is an assignment key. `Repeat`, `on_change`, collection edits, and the same scope rules work unchanged.
- Common validation, reference ownership, expanded node limits and rendering remain the same. Both source and normalized source IR must fit 32 KiB for non-diff markup blocks, expanded IR <=64 KiB. Syntax errors include markup line/column where available. JSON remains a supported parallel input format.

## v0.46 — Nested lexical scopes

`repeat` supports nesting to depth 3 with distinct row-field aliases and the existing weighted expansion budgets. Components may declare up to eight local derived expressions; their dependency schedules are compiled once and evaluated in lexical order. Scoped instance state is identified by the complete dataset/row ancestry and structural path. Removal clears affected descendants; reordering and restart preserve independent state. Local change events and Set/Batch/collection buttons evaluate current state at activation. See `skill_sections/rich_ui.md` and `tests/fixtures/v46_nested.ui`. No new renderer, transport or database schema.


## v0.47 — Independent JSX frontend

The tag language is now a separate authoring frontend (`ui_jsx.rs`); the legacy JSON codec is `ui_json.rs`. Both produce `ui_source::Source`, a frontend-neutral authoring IR. Component expansion and direct Serde decoding into the typed `Node`/`Expr`/`Action` model do not serialize or parse JSON. The same semantic validator, dependency plan and native Rune renderer consume both. The normalized byte budget is computed directly from the IR (using the already vendored float formatter), with regression checks against the previous compact encoding. Duplicate JSON object keys are now rejected rather than silently overwritten.

```agent-ui
state count = 0;
derive squared = count * count;
<Card>
  <Text>{count} squared = {squared}</Text>
  <Button onClick={() => setCount(count + 1)}>Increment</Button>
</Card>
```

Preferred syntax: state/derive/collection/component declarations; direct custom component tags with stable keys and props; lexical local/global/row references; `bind`, bounded arrow event handlers, atomic batches, computed text, conditional children and `For`. No JavaScript engine. All earlier valid JSON/tag documents remain supported (except ambiguous duplicate JSON keys). New `ComputedText` is a common typed node, not a second renderer. Some fields are still literal-only, and structured properties keep their existing schemas. See the JSX-first guide in `skill_sections/rich_ui.md` and the executable fixtures `tests/fixtures/v47_events.jsx`, `v47_nested.jsx`.

## v0.48 — Composable child slots

Custom JSX component tags accept ordinary child views and named `<Fill name="header">` content. Their definitions use `<Slot/>` and `<Slot name="header"/>`. The neutral Source IR also supports `children`, `slot`, and `fill` for JSON authoring. The component expander splices supplied children into actual structural child lists while retaining caller lexical bindings. Named/default slot forwarding and finite explicit nesting are supported, without an extra layout wrapper at the insertion site. No runtime slot interpretation or separate renderer. Each slot may be consumed once; missing optional content is empty, duplicate or unconsumed supplied fills reject. Moving a slot through a new repeat boundary rejects. The original component identity rules and expanded budgets remain in force. See `skill_sections/rich_ui.md` and `tests/fixtures/v48_slots.jsx`.

## v0.49 — bounded numeric-vector values

Both authoring frontends support finite homogeneous numeric arrays as first-class reactive values (0–64 elements, absolute value at most 1e15). The validated shared runtime representation uses an immutable reference-counted buffer. A vector can be document state, local component state, a derived value, a component expression prop, or a dataset field (`number_vector`). JSX literals support `[1, n, 3]` in expression positions and indexing `samples[i]`; state initializers remain literal-only. In JSON, arrays of numeric expressions are numeric vectors and `at` is the index operation. General typed arrays and records are introduced in v0.54 below.

Pure operations: `length(v)`, `at(v,i)`, `sum(v)`, `mean(v)`, `dot(a,b)`, `append(v,x)`, `replace_at(v,i,x)`, `remove_at(v,i)`, `slice(v,start,end)` (zero-based, end exclusive). Invalid indices, capacity overflow, empty mean, unequal dot lengths and out-of-range values are errors. An edit returns a new value and is committed through existing typed Set/Batch validation. `line_chart.series[].values` now accepts any numeric-vector expression, preserving existing literal expression arrays; labels must have the same length at render time. Variable-length chart labels were added in v0.57. JS method dispatch is unsupported. Record-valued state and nested arrays were added in v0.54. See the executable parity fixture `tests/fixtures/v49_vectors.jsx` / `.json`.

## v0.50 — unified bound-control change events

`Input`, `Tabs`, `Carousel` and `Disclosure` now accept the same typed `onChange={(next, previous) => ...}` (JSON `on_change`) as Slider, Checkbox, Switch, Select and Radio. Input text is committed through the common transaction before derived values and persisted state can observe it; the native editor owns caret/selection and transient IME preedit, not a second authoritative value. A rejected edit restores committed text (selection clamped to valid UTF-8 boundaries), and rejects the complete batch. Input edits are bounded to 1024 UTF-8 bytes. Programmatic assignments do not synthesize user change callbacks. Repeated selection of the same value does not run change assignments. See `tests/fixtures/v50_input.jsx`, `.json`, and `v50_navigation.jsx`.

## v0.51 — Reactive layout and Rune transitions

Box width/height, background, radius, opacity and paint offset accept typed expressions; a modern JSX Box can use direct layout attributes and a static `transition` object rather than a `style` record. JSON and legacy markup retain the common BoxStyle contract. Rune owns frame/opacity/offset tweening and optional inherited paint-spring interpolation; persisted visual state contains the target only. The existing semantic compiler checks references and types, validates literal ranges, checks computed ranges at render time and tracks style dependencies for pure-subtree memoization. No second animation loop or new MCP methods. See `skill_sections/rich_ui.md`, `tests/fixtures/v51_motion.jsx` and `.json` for the precise contract.

## v0.52 — Hierarchical graphics scene

The existing 2D scene now supports nested coordinate groups and direct JSX scene tags. JSON and JSX use the same semantic model. Each group resolves a shared translation/rotation/uniform scale once, then composes it with its parent. Drawing, selection and hit-testing use identical transformed geometry. Visibility hides the complete branch; validation still covers hidden branches and aggregate scene budgets. Labels are upright anchored annotations, not transformed glyph meshes. See `skill_sections/graphics.md` and `tests/fixtures/v52_groups.jsx` / `.json`.


## v0.53 — Ordered scene AST and dependency-driven graphics reuse

JSON `nodes` and direct JSX children now express a single canonical ordered scene tree. Geometry and nested groups can interleave at every level; depth-first order is used for painting and reverse interactive picking. The former split arrays are normalized only when decoding legacy documents. Labels remain upright passive overlays. The shared geometry expression visitor feeds arity/type validation and render-plan dependency collection. Pure graphics use the existing Rune memo infrastructure; selection, events, simulations, timelines and async math remain excluded. See `skill_sections/graphics.md`, `tests/fixtures/v53_ordered_scene.*`, and `evidence/v53/acceptance.md` for measured scope and limitations.

## v0.54 — Structural values and typed higher-order array expressions

`runtime_value` provides immutable typed records and recursively homogeneous arrays with the existing compact numeric-vector representation. The independent JSX and JSON frontends feed one expression decoder and structural semantic checker. `record({...})`, `typed_array(type,items)`, `field`/`with_field`, and general array operations preserve exact shape and element types, including empty arrays. Pure `map`, `filter`, `reduce` and stable `sort_by` have separate lexical bindings, statically inferred outputs, dependency tracking and bounded work. Existing state updates, components, dataset schemas, forms, snapshots and render memo use the same value contract; no JavaScript engine, new renderer or dependency. See `skill_sections/rich_ui.md`, `tests/fixtures/v54_compounds.jsx` / `.json`, and `evidence/v54/acceptance.md`. Chart labels were fixed until v0.57 and some widget properties remain literal-only; expression-driven row sources are introduced in v0.55.


## v0.55 — Expression-driven rows and transparent fragments

`RowSource` unifies named datasets and typed expression arrays of keyed records. For and DataTable share the same row projection and native rendering path. Stable keys preserve row-local state across filter/reorder/restart; scoped control and local assignment contexts resolve the current expression rows before committing. A temporarily absent expression key keeps its state within the existing bounded snapshot; no automatic reclamation for permanently absent keys. JSX fragments flatten to existing child lists, with no layout wrapper or renderer node. See `skill_sections/rich_ui.md`, `tests/fixtures/v55_query_rows.jsx` / `.json`, `tests/query_rows_v55.py`, and `evidence/v55/acceptance.md`. No new Rune dependency or permission changes.

## v0.56 visual language
Native visual messages use scoped design tokens, adaptive metric grids, compact actions, full-width sliders, and semantic soft surfaces. Direct lexical member access and expression-backed text properties are supported in both source frontends. See `tests/fixtures/v56_style.jsx` and `skill_sections/rich_ui.md`.

## v0.57 — reactive categorical charts and responsive report visuals

`TextList` supports a list of typed text properties or an expression returning a text array. `LineData` checks the resulting shared categorical labels against every numeric series before rendering; empty computed selections are valid, and mismatched lengths produce a local diagnostic. Both source frontends use the same AST and checked projection. Nested metric, bar, series and plot axis labels now use TextProp, including dependency tracking for pure plots. The native Rune Kit charts gain an adaptive legend, contained axis labels and opt-in same-width horizontal comparison tracks. Donut, mathematical plot shells and forms use the scoped visual tokens; the donut stacks its ring and legend in narrow layouts. See `skill_sections/rich_ui.md` and `tests/fixtures/v57_charts.jsx`.


### v0.58: shared atomic local mutations and adaptive choice cards

Mixed JSX Button `onClick` handlers can combine typed assignments and ordered collection edits (at most 16 operations). JSON `kind: transaction` has `values` (assignment map) and `edits` (ordered `{dataset, edit}` objects). Existing single-edit/Set/Batch syntax remains valid. All expressions use current pre-event values; the collection edits are staged in order on a candidate. State, row-local cleanup, editor buffers and dirty tracking are committed only after the combined message snapshot passes its bounds. On failure nothing is published. From v0.59, all nine ordinary `onChange` controls also accept ordered collection edits. The automatic binding and up to 16 additional assignments/edits share the same candidate; `event_value` and `event_previous` are available in both assignment and collection expressions. Legacy JSON `on_change` assignment maps remain valid. Reset/Send and simulation events remain separate. Choice cards use scoped colors, fixed selection marker geometry and native adaptive columns. See the rich UI guide and v58 fixtures.


### v0.59 — unified control mutations and table layout

```jsx
state threshold = 2;
state previous = 0;
collection rows = {schema:{score:'number'},capacity:2,rows:[{id:'a',values:{score:2}}]};
<Slider bind={threshold} label='Threshold' min={0} max={10} step={1}
  onChange={(v,p)=>{setPrevious(p);update(rows,'a',{score:v});}}/>
```

For JSON, set `on_change` to `{"kind":"transaction","values":{"previous":{"var":"event_previous"}},"edits":[{"dataset":"rows","edit":{"op":"update","id":"a","values":{"score":{"var":"event_value"}}}}]}`. Both fields `values` and `edits` are required for the explicit form, but either may be empty. Legacy assignment maps are decoded first, preserving existing state names. The binding itself is automatic and cannot be assigned a second time. No reset/send in change events. Re-selecting the same value does not invoke additional operations. A failed operation rejects the binding and all other mutations; committed Input text is restored on failure.

Table column headings, DataTable column labels/units, Tab/Slide labels and Radio labels/descriptions accept typed text expressions. Static Table and DataTable share aligned tracks, typographic defaults and neutral surfaces. Numeric tracks are right-aligned with tabular digits, text receives more default width, existing explicit Table weights remain supported. DataTable uses the declared/projected schema even with no visible rows. Its active sort and selected row have independent emphasis; empty results have an explicit neutral state. See `tests/fixtures/v59_change.{jsx,json}` and `tests/change_v59.py`.


### v0.60 — expression-driven visual lists

The shared `ItemList<T>` AST supports both the existing literal list syntax and typed record-array expressions for Metrics, Bars, Donut and LineChart series. `visual_items` (formerly `chart_data`) validates structural field types and projects bounded lists into the same native widgets. A single filtered/sorted query can feed all four components; computed empty lists have neutral no-data states. Runtime count, tone and line-length errors reject the whole projection. No new parser grammar, renderer or dependency. Existing static list bounds and semantics are retained; dynamic text is bounded to 16 KiB per projected list. Pure Metrics/Donut memoization tracks the list expression, and categorical hover samples are scoped to a fingerprint of the displayed data. Series/slice colors remain positional. See the rich UI guide and v60 fixtures.


### Keyed reactive choices (v0.61)

Both `Radio` and `Select` now use the same bounded `ItemList<T>` projection as dynamic report widgets: `options={visible}` (JSON `"options":{"var":"visible"}`) accepts a typed record array with text `value` and `label`, plus optional text `description`. Static strings and labeled records are supported. IDs must be unique, nonempty and fit the 1024-byte binding limit. Static initial values must match; computed empty lists and currently unavailable IDs have neutral states. The selected ID survives filtering/reordering without automatic state changes or callbacks. Native choices are keyed by ID; callbacks re-resolve availability and lexical guards before the common transaction. A reused ID is the same logical choice. See `tests/fixtures/v61_choices.jsx` / `.json` and `skill_sections/rich_ui.md`. Dynamic availability does not independently validate a separately authored form submission. No new transport, execution or permission behavior.

### Reactive numeric properties (v0.62)

The shared typed `Expr` now supplies slider bounds/step, progress maximum, categorical/scientific chart heights and scientific plot domains. `numeric_prop` shares literal validation and runtime resolution rules; the semantic compiler and render plan track dependencies. A changed slider range never mutates its saved value during rendering. It changes native gesture identity, and callbacks recheck the effective range in the existing transactional path. An out-of-range saved value remains visible with an explanation; the thumb alone clamps visually. Invalid projections produce local diagnostics. The native slider remains f32-based, with explicit endpoint/step decoding; not arbitrary precision. See `skill_sections/rich_ui.md` and the v62 parity fixtures. Other literal-only numerical properties remain unchanged.


### Keyed categorical colors and reactive layout (v0.63)

Bars, Donut and LineChart share checked `ChartItem<T>` projections with optional stable `id` and explicit opaque hex `color`. Dynamic unkeyed lists use their names; legacy unkeyed static lists keep the old colors. A fixed deterministic 12-color palette ensures order-independent color assignment, not collision-free assignment. Dynamic record metadata is checked and included in hover revision fingerprints. Rune Kit BarChart supports optional per-mark colors without changing defaults for other callers. Box spacing, min/max width, flex, track count, minimum track width, and border paint/width accept typed expressions, along with Row/Column gap and Grid columns. One resolved layout snapshot supplies the Rune view, including flex placement of direct row-Box children, and the dependency plan includes all new fields. Numeric rules reject invalid or fractional counts, conflicting bounds and invalid geometry; out-of-range shortcut gaps are no longer clamped. Both frontend grammars are unchanged. See `skill_sections/rich_ui.md` and `tests/fixtures/v63_*.{jsx,json}`.

### Compact visual explanations (v0.64)

Painted/bordered Box defaults now provide consistent insets, radii and alignment (explicit values remain authoritative). The shared source compiler expands concise SceneBlock/SceneRect/SceneCircle/SceneLine/SceneCurve/ScenePolyline/ScenePolygon forms to the existing validated shape/label scene, with deterministic IDs for noninteractive shapes, semantic tones and literal repeats. JSX and JSON do not get separate renderers. Responsive label font/inset scaling follows native scene width; Progress retains fractional percentages. See `REFERENCE_GALLERY.md` for the 17 owner-supplied reference capabilities reproduced as compact fixtures and the remaining authoring gaps.


### Connected spatial composition (v0.65)

`Graphics layout="dag"` with named `SceneBlock`/`SceneRect` children and `SceneConnect` edges compiles into automatically ranked rows, using the same topological rank kernel as the existing Flowchart. `SceneLayer` provides explicit row grouping and fitted placement, including literal repeated families. Canvas width/height can be omitted for layered/ranked scenes. `SceneConnect` resolves static sibling anchors, supports cardinal side suffixes, and emits balanced fan-in/out edges for repeated families as a straight-line underlay, with globally ordered per-side ports along the straight span of rounded rectangles. Both frontends lower to the original validated scene model; free geometry and existing rendering remain available. Since v0.71, dimensionless plain-text DAGs keep an internal typed spatial plan: Rune measures live label content, packs each rank, sizes families independently, and reprojects the same nodes and ports. Ordinary bottom-to-top links stay outside sibling blocks; links skipping ranks use reserved exterior tracks and rank-gap channels. Explicit canvas dimensions, math-label scenes, and explicit layers preserve fixed placement; cardinal/center override links remain direct. Dense DAGs may still scale, and global edge crossing minimization, dynamic topology, cross-group links and arbitrary reactive anchors are not supported. See `skill_sections/graphics.md` and `tests/fixtures/v65_layout` for the precise contract and examples.

### v0.66 collection-driven scene groups

`SceneGroup` can repeat a mixed typed graphics subtree with `each`, declared `capacity`, item/index bindings and optional row-major grid (`columns`, `cellSize`, `gap`). A single untransformed grid derives a capacity-sized canvas with margins; direct blocks/rects/labels default to the cell frame and circles to its center. Nested groups, pure collection filtering, shared transforms, same-scope static connectors and memoization use the existing compiler/runtime. Repeated descendants were read-only in v0.66; v0.67 enables keyed interaction. Product-of-capacities expansion limits remain. See `skill_sections/graphics.md` and `tests/fixtures/v66_groups`.

### v0.67 keyed interactive graphics

Use `key={item.id}` on each repeated `SceneGroup` ancestor for clickable descendants with explicit shape IDs. Keys are nonempty text (≤80 UTF-8 bytes) or safe integers, unique in each projected sibling set. Stable nested identity includes all ancestor keys, the authored shape ID, and the optional primitive-repeat index. Pointer-down captures the visible interactive target, pointer-up must resolve the same identity, and a fresh projection checks current geometry, visibility, data and lexical guards before the normal atomic state commit. Changes to values while the same target remains under the pointer use current values. Selection stores the opaque instance ID; use a state assignment to store a business/row ID. Unkeyed groups remain read-only. `onClick` also accepts named collection edits since v0.73; simulation events remain separate and simulations with collection groups are unsupported. See `tests/fixtures/v67_keys` and `skill_sections/graphics.md`.

### v0.68 — responsive visual composition

Button-only Rows start-align, Card spacing is compact, Metrics use smaller adaptive tracks, and ordinary Graphics default to transparent. Opt-in `Graphics flow={true}` fits a single regular root grid to current data and available width. Automatic cell frames grow into spare space and reflow at smaller widths; explicit geometry and normal fixed grids retain their coordinate system. `scene_cell_width`/`scene_cell_height` are read-only grid-local dimensions. See the graphics skill and `tests/fixtures/v68_flow/benchmark.jsx`.

### Adaptive tile defaults (v0.69)

A single repeated root `SceneGroup` containing one implicit `SceneBlock` now adapts automatically. `columns` and `cellSize` can be omitted (maximum 6 columns; preferred 132×52pt). Specify `flow={false}` with explicit grid parameters for fixed mathematical matrices. Explicit canvas geometry, mixed shapes and DAGs remain fixed by default. The shared JSX/JSON compiler selects the existing flow projection; no new renderer.

### Content-aware adaptive tiles (v0.70)

Implicit plain-text tiles automatically measure their projected labels using Rune's native font shaping. The regular grid chooses a bounded preferred width and wraps text, including long unbroken identifiers. Each row grows only as needed; other rows retain their compact preferred height. No new JSX or JSON property is required. `cellSize` remains a preferred size for these tiles, not a hard height. The fitted cell geometry is shared by drawing, lexical cell dimensions and current-event hit testing. Fixed grids, explicit geometry, mixed groups, math labels and labels dependent on cell dimensions retain their existing geometry contract. The 1024×600 scene bound still applies; an oversized current projection reports a local diagnostic. See `tests/fixtures/v70_intrinsic/inspection.jsx` and `tests/ui_gallery_v70.py`.


### v0.73 — shared graphic transactions and table identity

`SceneBlock` and other interactive graphic targets now support the same bounded local mutation format as ordinary controls: assignments and reactive dataset edits commit atomically using current keyed target values. Simulations remain local-state-only. `DataTable` accepts `field:"id"` for the actual read-only row identity, including sorting and search, without storing a duplicate schema field. See `tests/fixtures/v73_mixed/` and `evidence/v73/acceptance.md` for the frozen authoring cases, native linked report, and evidence.

### v0.74 — unified dataset read model and UTF-8 HTTP regression

Named datasets are immutable structural record arrays in ordinary expressions, using canonical `id` plus schema fields, and retain their existing authoritative collection storage and transaction model. A compiler-derived read plan projects only referenced datasets. The same read snapshot enters derived evaluation, render dependency hashes and fresh control/graphics event evaluation; no duplicated persistent state. Projection uses the existing bounded structural value representation, including typed empty arrays. Direct named tables retain their existing 80-row bound. Ambiguous dataset/global names are rejected. See `tests/fixtures/v74_dataset/unified.jsx` and `skill_sections/rich_ui.md`. `tests/transport_v74.py` sends complete UTF-8 bytes via HTTP, checks malformed request recovery, exact payload preservation at 509/8192/65536 bytes, stable idempotent retry and oversize rejection. No MCP protocol or authentication changes.

### v0.75 — optional project and primary local tool route

For the **legacy trusted local connection** described in this section, project information is not a local execution prerequisite. Fresh trusted connections can use Access without a project. The effective execution directory is the canonical selected project, launcher project, or application working directory if neither exists. An invalid configured directory fails closed. New explicit host Enable permits the native shell by default; `AGENT_CHAT_TERMINAL_BACKEND` overrides it, including `disabled`. Legacy grants are migrated with native default off; no automatic new permission. Typed reads/managed patches retain relative containment and scope/epoch checks. Shell is not a sandbox: obey the project task boundary and do not route around denied operations. `connect_agent.workspace`, `get_project_context.execution` and `get_terminal_environment` expose actual typed read/write and shell status, including when no project exists. External host tools cannot be intercepted by this local MCP service. Prefer Agent Chat operations and process steering envelopes; if a separately authorized external capability is required, explicitly checkpoint the inbox.


### v0.76.0 — message send time and explicit local wait outcomes

New ordinary user and agent messages receive an immutable UTC Unix-second send timestamp from the local SQLite transaction, independent of delivery or acknowledgment. The additive `message_times` table is populated automatically on insertion, and existing inbox timestamps are migrated once where known. No invented timestamp for older messages without a reliable original date. Native chat displays local `HH:MM` beside the user receipt and beneath incoming content, including the full local date in the tooltip. No timestamps are assigned to tool timeline entries; their elapsed runtime is unchanged. History, archive, retries and restart preserve send time; the existing inbox wire timestamp and signature payload are unchanged.

Local result waits now include `wait_reason` (`finished`, `steering`, `deadline`, `snapshot`). Output waits distinguish `available`, `finished`, `capture_limit`, `capture_error`, `steering`, `deadline` and `snapshot`. A zero wait is a snapshot, not a timeout. Pending steering wins over an otherwise empty deadline; available output and actual settlement remain observable. An interrupted wait does not stop or replay the underlying process, and the next mutation still requires the existing steering gate. Already acknowledged owner pause is not a permanent reason to return from every read-only wait. No change to execution authorization, project containment, or scheduling.

Bounded DataTables can now appear in repeated components and forms, using the existing scoped control context for sort/selection. Forms validate the current scope and exact displayed submission payload before sending. See `tests/fixtures/v76_nested/review.jsx`.


### v0.77.0 — keyboard-accessible graphics and native DAG viewport

Interactive scenes have one native tab stop, a transient stable target selection, arrow/Home/End navigation, and non-repeating Enter/Space activation. AccessKit custom actions expose visible interactive targets by their resolved block text (or ID). Mouse picking, keyboard and accessibility share one current-scoped event transaction. Keyed group and repeated layout identities are preserved; an absent target cannot activate a replacement. No new DSL syntax. Dimensionless plain-text DAGs preserve native label size inside a two-axis local scroll viewport capped at 440pt high; keyboard navigation reveals offscreen targets. Fixed geometry, simulation keyboard controls, existing budgets and authored geometry limits remain unchanged.


### v0.78.0 — typed form projections and scoped submit

Form fields support an explicit stable output `name`, typed `value` expression and optional human-readable `label`. Legacy `var` bindings retain their previous output keys unless an alias is explicitly supplied. Preview and explicit send share an exact JSON projection; only declared fields enter the payload. A changed projection invalidates a held submit gesture. Current row, conditional, tab, carousel, disclosure and popover visibility are checked by the existing scoped event context. Long previews scroll locally. Form field projection work is charged to the existing expanded layout budget. No new dependencies or permissions. See `tests/fixtures/v78_forms/review.jsx`.


### v0.79.0 — reactive form validation and staged composition

Forms evaluate every declared field in one current typed scope and display independent validation issues, including when another field fails. Optional `checks: [{valid: boolean-expression, message: text-prop}]` support cross-field and dataset constraints (up to four per field). Built-in required and bounds checks remain. The report retains exact projected JSON values and produces a sendable snapshot only when all checks pass and the payload fits the existing message limit. Validation shares the existing scoped submission event; a dataset-only dependency can invalidate a pending send even when the submitted values are unchanged. Existing Tabs or Carousel can organize editing steps without a new wizard state model, automatic submission, or state persistence schema. See `tests/fixtures/v79_validation/deployment.jsx`.


### v0.80.0 — conditional output fields and repeated form groups

A Form field accepts optional `when: boolean-expression` in JSX and JSON. False omits the field from both the preview and the outgoing JSON (no null or default value), and skips its label, value and validation evaluation. A failing condition blocks submission, and an entirely inactive form cannot submit. All declared fields remain statically checked and charged to existing limits; names remain unique even across mutually exclusive fields. Pair `when` with an ordinary `If` around corresponding editing controls, since Form does not own those controls or automatically hide them. Repeated groups use existing typed `map/filter`, keyed `For`, derived row properties and collection mutations: one dataset drives the editing rows, warnings, projected JSON array and group checks. There is no separate per-form mutable state, repetition engine or automatic submission. Any changed active-field set invalidates the previous preview and held submit through existing projection identity. See `tests/fixtures/v80_conditional/allocation.jsx`.

### v0.81.0 — scoped field feedback

Wrap one direct Input, Checkbox, Switch, Slider, Radio or Select in `<FieldFeedback field='note'>...</FieldFeedback>`. The literal field key must be declared in the nearest enclosing Form. The same FormReport used by the submission preview supplies the local messages; no validator is executed by the wrapper. An inactive field has no feedback. Text inputs additionally expose invalid state and error description to accessibility and use an error border. Other supported controls show adjacent text. Repeated Form instances own independent reports. See `tests/fixtures/v81_feedback/review.jsx`.


### v0.82.0 — keyed validation of submitted records

For an array of records with a unique, valid text `id`, add `row_checks:[{valid:form_row.note!='',message:'Review note required'}]` to the Form field. The `form_row` read-only record is the exact current submitted item, not an index into the editor's visible list. Use `<FieldFeedback field='reviews' rowId={run.id}><Input bind={note} label='Note'/></FieldFeedback>` to display just that record's messages. A row outside the submitted projection has no row feedback. The aggregate preview displays record IDs and issues; any invalid record or invalid/duplicate ID blocks submission. Field-wide checks remain independent. There is no separate mutable validation state or renderer-side validator. See `tests/fixtures/v82_row_checks/review.jsx`.


### v0.83.0 — dependency-cached lexical scopes and bounded variadic text

Local `derive` inside repeated components shares the existing exact dependency comparison algorithm used by document-level derived variables. The render-pass cache uses the compiled node and stable instance path; it retains only instances visited in the latest render pass and stores only dependencies, not full lexical environments. Reorder and unrelated changes no longer force evaluation; hidden instances are evicted and evaluated afresh when visible. Event handlers independently resolve the current scope before applying edits. No persisted cache or changed mutation semantics. `concat(a,b,... )` accepts 2–16 typed expressions in both frontends. It joins their existing display representations, preserving the 8192 UTF-8 byte limit and equivalent binary concatenation work accounting. Use `set(show_all, value)` for exact snake_case names, not `setShowAll`. See `tests/fixtures/v83_scope_cache/review.jsx` and the frozen authoring comparison.

### v0.84.0 — immutable dataset read snapshots

Named datasets and collection overrides share immutable row storage. Validation and typed expression projection are cached per row snapshot and schema/capacity, and direct table reads never need to materialize the expression array. Render and current event reconstruction read the same effective snapshot; edits still stage and validate before publishing, preserving independent dataset storage, exact numeric bits, and the existing serialized array shape. Snapshot caches are transient, not persisted. Expression-row projections built by arbitrary filter/map expressions and full-frame rendering are not yet incremental.


### v0.85.0 — shared compound types and streaming lexical evaluation

Compound array and record descriptors are immutable shared `Arc` trees. Dataset projection rows share one checked record schema; cloning a projected structural array, reading its type, and validating a valid structural value no longer allocate a copy of the type tree or serialize the descriptor to measure its logical budget. Array edits and higher-order outputs retain their validated type descriptor; wire representation, empty array types, signed-zero semantics and resource limits are unchanged. `map`, `filter`, `reduce` and `sort_by` traverse the immutable input directly rather than copying the complete input into a temporary vector. Lexical calls use bounded stack-local bindings linked to the enclosing scope (no heap vector or name copies); scope capture and shadowing remain unchanged. `filter` returns the input snapshot if every predicate succeeds and keeps all items, otherwise it builds a checked typed result, preserving stable input order and propagating any evaluation error. No new DSL syntax, cache persistence, dependencies or capability changes. See `evidence/v85/PROFILE.md` for measured allocation costs and their limits.

### v0.86: shared expression projection runtime

Bounded call operands and lambda arguments avoid unnecessary heap allocation and cloning. Numeric maps directly construct the immutable numeric vector from a bounded stack buffer. Expression-based table/repeat rows and scene groups use the same exact-dependency projection memo with up to four entries per authored source. Render/event clones share the memo; a fitted scene holds a separate literal snapshot, and current event geometry and keys are resolved from the original source. Neither memo changes persistence, author syntax, or execution policy. The headless-only allocator profile and its limits are in `evidence/v86/PROFILE.md`.

## Current managed Agent Chat runtime

For managed Workers and the optional Leader, use [the Agent Pool guide](AGENT_POOL_GUIDE.md) [the offline verifier](MANAGED_VERIFIER.md), and [the local Codex/Worker connection guide](AGENT_WORKER_TRANSPORT.md). Managed Workers do not fall back to the app cwd: the user-selected project, if present, or the dedicated desktop default workspace is the local file boundary. The platform's own native workspace and permissions remain separate. Build the Windows app and verifier together with `cargo build --locked --offline -j2 --bins`.
