# Agent Chat MCP tool reference

The server's `tools/list` is the canonical schema: no static older catalog or model-facing runtime routing credentials. Use the same validated MCP session after `managed_connect` / `managed_reconnect`; ordinary connection requires no enrollment, identity proof or owner confirmation. The [Worker skill](../../skill_sections/managed_pool.md) defines slot/session behavior, any-chat messaging/history, work turns, plans/goals and the supported command/read/patch workflows. [Local administration](LOCAL_ADMINISTRATION.md) documents exact administration actions. [Transport](AGENT_WORKER_TRANSPORT.md) documents the optional private pipe and Code Mode bridge. [Independent verifier](MANAGED_VERIFIER.md) documents optional owner-message verification; signatures are only for message authorship, never tool permission.

For ordinary work, use `managed_exec_command` with `rg` for current-tree text search, bounded UTF-8 reads for file ranges, and Git commands for revision comparisons. Use typed file tools when their bounded scope suits the task, and `managed_lsp` for semantic navigation. The experimental `managed_dap` offers live owned-process diagnostics when an installed LLVM backend is available; see [experiment setup](MANAGED_DAP_EXPERIMENT.md). Check terminal operation state and drain output; a yielded or truncated result is not command completion. Use `managed_exec` for supported grouped operations; independent safe reads can overlap. Do not retry an uncertain effect blindly. Use schema discovery for exact arguments and current supported tools. The desktop Configure operation writes the canonical actual MCP tool catalog, not old tool groups.

### Typed search: scoped alternative to shell rg

`managed_search_files` keeps its default path/literal/case-insensitive search.
For source text set `scope="text"`; choose `pattern_mode="literal"|"regex"`,
`case_sensitive`, `include` and `exclude` glob arrays, and up to five lines of
`before` / `after` context. `mode="matches"|"files"|"count"|"statistics"`
selects matching lines or per-file line counts; page statistics are always
reported. Line numbers and `byte_column` are one-based; the snippet surrounds
the first match. A match count counts matching lines, not each occurrence.

Read `search.next_cursor`, if present, with the same query, options and area
until it is null. The cursor is signed by this server process and bound to the
assignment, root, options, and directory manifest. A stale/foreign cursor fails
rather than restarting silently. Its lifetime is fifteen minutes; it is not an
access grant. Each page re-enumerates the authorized tree and reopens only
verified regular files through checked handles. File metadata changes invalidate
continuations; changes that restore identical file metadata are not guaranteed
detectable. Read authorization is checked on each call and during traversal.

Scan/page limits are independent: 80,000 visited entries, depth 64, 1 MiB per
line, 32 MiB raw scan per page, 28 KiB
serialized match records, about eight seconds for traversal/scan checkpoints.
No fixed total file size or total line count applies; byte-offset continuations preserve whole-file UTF-8 validation before emitting matches. A hard manifest-budget failure cannot resume because the complete traversal
identity was not built; narrow the query area. `complete=false` and
`stop_reasons` distinguish page continuation, unscanned limits and read errors;
binary/non-UTF-8, protected paths, links and ignored entries have separate
counters. Counts are page-local, not an asserted total before completion.

The offline dependency set includes regex but not ripgrep's ignore/globset/
grep crates, so this is not a full ripgrep clone. Local `.gitignore` supports
common wildcard, directory, anchored and negation patterns; escaped patterns
and oversized rule sets report incomplete. Global git excludes, inherited rules
above a selected subdirectory and all gitignore corner cases are not supported.
`include_ignored` does not bypass the protected-path boundary. For normal
repository exploration use shell rg when appropriate; this remains a scoped,
shell-free alternative.

The local owner may select a 10, 30, 60, 120 or 240 minute command limit, or Unlimited, in Settings > Access. The setting governs newly admitted commands in all existing and new conversations. Omitting `timeout_ms` uses the current application-wide setting (30 minutes by default). `shell_execution.timeout_unlimited:true` and a null `max_timeout_ms` mean no local command timer; cancellation, host policy, session and steering checks remain. Explicit finite durations must fit any finite application ceiling. Code Mode cells follow the owner-global command timeout (Unlimited leaves the timer disabled, but authorization and runtime fencing remain): an already dispatched command may continue after cell expiry. Keep its stable request_id or operation_id and observe with standalone `managed_get_operation`. `managed_get_operation(request_id=...)` resolves existing accepted work without replay. Settled commands support `output_find` (UTF-8, max 256 bytes), `output_find_mode="literal"|"regex"` (literal default), and `output_find_context` (bounded lines, up to 5; at most 8 KiB raw across contexts). Matches return original stream byte offsets and explicit capture/match completeness. Example: `managed_get_operation({operation_id:42, output_find:"FAILED|error", output_find_mode:"regex", output_find_context:5})`. This search does not change the page cursor.

### Native semantic navigation (LSP)

For a Rust workspace whose root contains Cargo.toml, batch 1–8 independent semantic
queries in one `managed_lsp` request under the active chat's Full environment.
Use the session-bound MCP route, e.g.:

```json
{"server":"rust-analyzer","queries":[
  {"kind":"definition","path":"src/lib.rs","line":12,"column_utf16":7},
  {"kind":"references","path":"src/lib.rs","line":12,"column_utf16":7},
  {"kind":"workspace_symbols","query":"Widget"}
],"yield_time_ms":1000,"timeout_ms":60000}
```

Position queries require all three fields: `path`, `line`, `column_utf16` (never `column`). Coordinates are zero-based, UTF-16 code units (not UTF-8 byte columns);
input positions splitting surrogate pairs are rejected. Also supported:
`implementation`, `hover`, `diagnostics` (path, no position), `incoming_calls`,
and `outgoing_calls`. Results carry workspace-relative path/range, omitted count
and per-query status. Diagnostic availability is explicit; a missing publication
does not mean the file has no errors. Diagnostics are analyzer-native only, with `compiler_check=false`; an empty native result is partial, not a clean compiler verdict. No rename or arbitrary LSP method is
accepted, and analyzer-requested edits are rejected.

**References pagination.** A references query supports optional `path_prefix`
(exact project-relative file or directory segment prefix, case-sensitive,
forward slashes, no glob) and `limit` (1–64; default 64). Example:
`{"kind":"references","path":"src/lib.rs","line":12,"column_utf16":7,"path_prefix":"src","limit":40}`.
Results are unique and ordered by path and numeric source range. Continue with
the same arguments and the returned opaque `next_cursor` as `cursor` using a
new request_id; never increment an offset manually. Each page reruns the
authorized semantic request and checks the query document, filter, graph
fingerprint when available, complete normalized visible result, and exact
lease authority. If changed, the continuation returns `status:"stale_cursor"`
with no items; restart without a cursor. Cursor state is not persisted across
application restart and does not grant access. This is not an immutable
workspace snapshot.

`matched_visible` counts unique checked/filter-matching locations available in
the bounded scan; `returned` and `remaining_visible` describe the page;
`page_complete` means no further visible pages, not necessarily exhaustive
analysis. `available_complete` indicates no omitted/outside/oversized/unscanned
locations in the available analyzer result, while `complete` also requires the
last page and a backend that can claim the analyzed scope. Clangd retains
`complete:false` when background indexing is disabled. Counters distinguish
filtered, duplicate, invalid/outside, oversized and unscanned locations.
The native incoming response frame is capped at 4 MiB, references scan at 8192 analyzer locations,
each page at 64 entries and 8 KiB serialized items. If the analyzer exceeds
the scan bound, narrow the request or report incompleteness; the scan cap
cannot be overcome by additional cursors. The same contract applies in
`tools.lsp` nested Code Mode.


This is a Full-only host effect, not a read-only shortcut. It inherits the
existing verified owner-task gate, workspace/assignment/epoch checks, scheduler,
steering fencing and native process containment/cancellation. Restricted is
rejected rather than launching a host process. The language server is an installed supported executable, never an arbitrary caller-supplied command; no automatic installation. For rust-analyzer, Cargo is configured
offline; build scripts, proc macros, and background checks disabled by default.
Full is not an OS filesystem sandbox: Cargo configuration and external tooling
may still have effects according to the host's granted profile. Navigation
returns only checked workspace-relative locations, never raw LSP traffic or
outside file URIs. The query scope excludes target, vendor, vendor-rune,
rune_candidates, .git, evidence and node_modules; dependency or generated source
navigation is consequently limited.

Each batch opens current UTF-8 documents (64 MiB aggregate resident source bytes and a 64 MiB serialized outgoing frame budget; no 256 KiB per-file ceiling), waits for a new
Rust analyzer's quiescent index (clangd issues document AST queries), and rechecks input file bytes before delivery. Under
the same exact authorized run/assignment/session/profile/epoch, an idle analyzer may be reused across separate MCP operations: document
edits use full-text didChange with incremented versions, while bounded Cargo
manifest/lock/config/toolchain fingerprints trigger a cold restart. Automatic
Cargo reload for rust-analyzer is allowed only during an active, authorized cold bootstrap while
the analyzer builds its actual crate graph. Before any idle lease, the native
client requires an observed configuration reply and verifies disabled
autoreload through an internal analyzer status check; otherwise it stops the job
and returns a one-shot result, not a purported warm session. Compiler checks,
build scripts and proc macros remain disabled. Unknown host effects evict the idle resource; bounded typed source patches do
not. There are at most four idle sessions globally, max 60s idle and max 5min age; a
250ms lease watchdog kills/revokes it when authority or app lifecycle changes.
A warm response reports cold_start=false, analyzer_instance and document_versions. Clangd uses its own installed C/C++ adapter with background indexing, local configuration and clang-tidy disabled; results such as open-document references can be incomplete. No arbitrary executable, custom LSP methods or edit application are accepted. Public operation results expose the structured payload as `lsp`.
Concurrent changes to unobserved files may require a new batch; server watching
does not establish an immutable whole-project snapshot. Use the existing
operation_id to wait on cold indexing; do not re-execute on a short deadline.

Navigation timing fields: `index_ready_ms` is the elapsed batch interval before semantic queries (including as applicable initial graph indexing, or warm preflight); `elapsed_ms` ends with semantic/configuration handling; `graph_fingerprint_before_ms` and `graph_fingerprint_after_ms` measure the bounded manifest scans separately, and `operation_elapsed_ms` includes the final graph/admission fence before parking or teardown. None is a host/model RTT. `autoreload_disabled_confirmed` is required for warm retention; `cache_retained` and `cache_reason` explain the lifecycle result.

## Explicit argument patching

Same-tool `patch_from` is available on managed_exec_command, managed_call_mcp_tool and managed_exec. Supply a fresh explicit request_id, immutable prior operation_id, and 1–16 changes to existing arguments (JSON Pointer with unique find/replace, or value). Original input and patch form are mutually exclusive. Current authorization and ordinary validation are mandatory. Unknown/in-flight/cancelled/denied sources and uncertain nested cell effects are not replayable. New receipt records patched_from_operation_id; no automatic retry or rollback. See managed_pool skill for examples.

See [MCP_LIMITS.md](MCP_LIMITS.md) for all tool bounds and streamed checkpoint/read contracts.

`managed_search_files.path` accepts either a checked regular file or a directory tree; direct file selection retains parent ignore rules and path guards. The LSP batch reports `invalid_position` with query index, path, zero-based line and UTF-16 coordinate limits; other valid queries may run, yielding `batch_status=partial`. An all-invalid batch is failed without analyzer launch. See [MCP_LIMITS.md](MCP_LIMITS.md) for updated wire budgets and timeout settings.

`managed_list_operations` lists metadata only for the current assigned conversation and exact authenticated Worker identity, including its previous assignments in that same chat. Optional `tool_name`, `status`, `since_unix`, `until_unix` (UTC seconds), `assignment_filter`, `project_root` (exact recorded string), `before_id`, `limit` (1–100, default 50). Use `next_before_id`; aggregates are a live snapshot over all matches, not just the page. No full command or output, no foreign records, no replay. It does not broaden `managed_get_operation` authorization. Available directly and as `tools.list_operations` in Code Mode after the host refreshes the actual catalog.
