# Agent Chat — diff_review

This section is an on-demand tool and format reference. Use the actual tool catalog for the current route; legacy snapshot/import calls apply only where advertised.

## v0.16 — workspace snapshots and benchmark reports

Use `file_tree` to show a compact, collapsible snapshot of a project, not to browse the host. `spec` has `title`, optional absolute local `root`, and `entries` (1–128). Entries use forward-slash relative `path`, optional `directory` (default false), `status` (`unchanged`, `added`, `modified`, `deleted`, `renamed`) and `detail`. Implicit parent directories are generated. Duplicate paths, path traversal, file/directory conflicts and excessive depth are rejected. The root is a display/navigation hint, not a permission grant or trusted sandbox. The user can copy paths or explicitly reveal an item in the OS file manager when a root is provided. Deleted items have no Reveal action. No disk enumeration, file reads, edits or Git invocations are performed.

```agent-ui
{"type":"file_tree","spec":{"title":"Changed project files","root":"D:/Projects/demo","entries":[{"path":"src/main.rs","status":"modified"},{"path":"src/report.rs","status":"added","detail":"Report calculation"},{"path":"tests/report.rs","status":"added"},{"path":"Cargo.toml","status":"unchanged"}]}}
```

Use `diff` for a read-only review of text changes. `spec`: `title`, optional `root`, `files` (1–12), each `{path,old_path?,patch}`. Paths have the same rules as file_tree. `patch` is the exact unified text **hunk body**, starting with `@@ -oldStart,oldCount +newStart,newCount @@` (counts may be omitted for one line), followed by space-prefixed context, `-` deletion, `+` addition, and optional `\\ No newline at end of file` markers. Do not include `diff --git`, `---`/`+++` file headers, mode metadata, binary patches or combined merge diffs. The validator checks hunk counts, ranges, and ordering. The UI computes old/new line numbers and per-file addition/deletion counts. Files start collapsed. Copy hunks copies the original supplied text, not a reconstructed git-apply patch. No automatic apply. Current v0.22 limit: 60,000 aggregate hunk bytes and 2,048 bytes per hunk line, subject to the document byte/complexity limits. No fixed line or hunk count cap.

```agent-ui
{"type":"diff","spec":{"title":"Review changes","files":[{"path":"src/report.rs","patch":"@@ -1,3 +1,3 @@\n pub fn count(n: u64) -> u64 {\n-    n + 1\n+    n.saturating_add(1)\n }\n"}]}}
```

Use `benchmark` for explicitly supplied paired numeric measurements or local what-if values. `spec`: `title`, optional `baseline_label`, `candidate_label`, and `rows` (1–24). Each row has `label`, `baseline`, `candidate` (numeric expressions), optional `unit`, and `better` (`lower`, `higher`, `neutral`, default neutral). Values must be finite, nonnegative and at most 1e15. Relative change is `(candidate-baseline)/baseline*100`; zero baseline yields N/A. Color follows the stated direction, not the sign of change. Each pair of bars shares its own maximum; do not compare bar lengths across different metrics. The renderer does not run or verify benchmarks. Clearly distinguish illustrative values from measured evidence. Expressions can depend on document state/derived values. Workspace components cannot be nested in `repeat`. Tree/diff expansion state is local to the current process; existing reactive variables retain their usual persistence.

```agent-ui
{"type":"benchmark","spec":{"title":"Illustrative comparison","baseline_label":"Before","candidate_label":"After","rows":[{"label":"Latency","baseline":10,"candidate":8,"unit":"ms","better":"lower"},{"label":"Throughput","baseline":100,"candidate":125,"unit":"ops/s","better":"higher"}]}}
```

All three nodes use the existing `validate_message` and `send_message` admission path. Use actual measured data when reporting test/benchmark outcomes. The new views grant no authority to operate on a project.

## v0.20 — reviewing real Git changes

Use `prepare_diff_review` before composing a review. Authenticated arguments: `agent_id`, `session_token`, `title`, and exactly one of `patch` (full Git unified patch), `tool_message_id` (successful terminal result from this session, e.g. `git -c core.quotePath=false diff --no-color --no-ext-diff`), or `github_url` (`https://github.com/OWNER/REPO/pull/NUMBER[.diff]`), or since v0.25, `patch_path` (relative to the locally selected project). For raw patch only, optionally pass `root` for local path navigation. The terminal result already supplies its root. The tool performs no Git write and does not send a message. For GitHub it explicitly requests the anonymous public PR diff and rejects HTTP access errors, timeouts, redirects and oversize responses. Private repos require an independently authorized tool to supply the raw diff. No secrets/tokens in URLs. `validate_message` and `send_message` remain offline; a source URL in a manually authored diff is only a link, not proof of access or provenance.

The tool returns `node`, `text` (a ready-to-send Markdown block), and `validation`. Optionally add `notes` to `node.spec.files[i]`, each of the form `{"side":"new","line":42,"text":"Explain the review concern here"}`. `side` is `old` or `new`; the line must exist on that side in an included hunk. Re-encode as a fenced `agent-ui` JSON block and call `validate_message`, then `send_message`. Notes are agent annotations, not actual GitHub comments. The user can collapse files and hunks, toggle Unified/Split and show/hide notes. `source_url` opens the PR. Since v0.22, Split uses Rune Kit similarity alignment inside contiguous changed runs (bounded search, ordinal when no worthwhile shift is found).

Limits (v0.22): 60,000 input/aggregate hunk bytes, 12 files, 2,048 bytes per hunk line, 32 notes/file; no fixed total-line or per-file line cap. Text hunks with Git `diff --git`, `---` and `+++` headers, plus the metadata summaries described below. Combined diffs, full `GIT binary patch` payloads and C-quoted paths are rejected rather than silently omitted. Use v0.25 snapshot imports for larger changes. Ordinary fenced code and named files use logical line numbers (up to 1000 visible lines; Copy retains the full source).


## v0.21 — file metadata and word-level review

`prepare_diff_review` also imports empty added/deleted files, rename/copy headers with old/new paths and similarity, file-mode changes and standard `Binary files ... differ` summaries. It preserves exact text hunk bodies and validates file paths/status/header consistency. For `node.spec.files[i]`, optional `metadata` contains `status` (`modified`, `added`, `deleted`, `renamed`, `copied`), `binary` (default false), optional `old_mode`/`new_mode` (Git mode strings), and optional `similarity` (0–100; only for moves/copies). Metadata-only changes have `patch:""` and cannot have line notes. For a manually authored diff prefer importing actual Git output rather than inventing metadata. `metadata` is optional for earlier text-only blocks. No new required MCP arguments. The overview is not a lossless git-apply artifact; index hashes and dissimilarity headers are not retained, binary bytes are not decoded. Use ordinary `git diff` (not `--binary`).

The desktop highlights changed word ranges on paired replacement lines in Unified and Split. The existing Rune Kit word-diff algorithm is reused. The word range runs from the first to last changed word. In v0.22 pairing uses the native bounded similarity alignment helper. Long lines (>1000 UTF-16 units) get line-level color only. Unmatched lines and metadata-only files have no fabricated counterparts. Copy hunks remains exact text hunks; metadata-only files offer Copy path. Import stays read-only and `validate_message` stays offline. The updated v0.22 byte limits below remain in force.


## v0.22 — large file review

No new MCP arguments. The previous 512-per-file, 768-total-line and 32-hunk limits are removed. A standalone `diff` block may exceed 32 KiB but must still fit the entire existing 65,536-byte chat message limit, including JSON escaping, fences, notes and prose. Raw Git patch import and the aggregate decoded hunk content are limited to 60,000 bytes. Keep files <=12 and notes <=32/file; lines <=2,048 bytes. If the encoded block exceeds the message limit, split the review into separate messages or provide a focused patch. For larger reviews use the v0.25 snapshot protocol below. Do not silently truncate or use `force` to conceal a malformed patch.

Opened large files have their own bounded, virtualized scroll viewport; short files remain inline. The overall review, other files and chat do not scroll together with the file while its viewport consumes the wheel. Both Unified and Split retain folding, copy, line notes and metadata. No changes to authorization or tool execution.


## v0.25 — immutable large diff snapshots and native icons

`prepare_diff_review` supports exactly one source: `patch`, `patch_path`, `tool_message_id`, or `github_url`. `patch_path` is an explicit regular UTF-8 patch file relative to the current authorized execution directory (a project is optional). The app checks canonical containment and byte bounds; no automatic reads from message markup. Local patch file import requires enabled project read access; stored tool output has a 2 MiB raw capture limit per stream. To generate a local patch, use the discovered command tool with `git -c core.quotePath=false diff --no-color --no-ext-diff --output=review.diff` and check its result. On a fixed-chat route offering both tools, run it with `request_terminal`, then call `prepare_diff_review(title="Review",patch_path="review.diff",storage="auto")`. For a managed route use `managed_exec_command` and its output or the available workspace tool to inspect the patch. The import tool only reads the specified source; it does not run the command.

- `storage`: `auto` (default), `inline`, or `snapshot`. Inline keeps the previous 60,000-byte/12-file constraints. Auto returns inline only if all inline limits and the encoded message budget permit it. Snapshot returns `storage`, `snapshot_id`, file summaries, a validated standalone `node` and ready-to-send `text`; send that text normally. Use the returned reference, not a guessed ID.
- Optional `notes` on import: `[{"path":"src/main.rs","side":"new","line":42,"text":"Review note"}]`. The path and old/new line must exist in the imported hunks. Snapshot notes are immutable; import again with the changed notes for a new snapshot. For small inline blocks the existing editable `node.spec.files[i].notes` remains supported.
- Snapshot block: `{"type":"diff_ref","snapshot_id":"<returned 64-character lowercase hex SHA-256>"}`. It must be a standalone `agent-ui` block, not a nested node or component. `validate_message` checks local chat ownership/existence without network access; `send_message` checks again before storing. `force=true` cannot bypass the reference checks. Up to four references/message. No new history-reading or authorization capabilities.
- Snapshot bounds: 2 MiB raw/aggregate patch bytes, 256 files, 200,000 row descriptors (including hunk headers), 2,048 bytes per hunk line, 32 notes/file, up to 256 notes in import, 5 MiB encoded spec, 256 snapshots/64 MiB per chat. Same metadata restrictions as earlier; no full binary patch decoding or combined diffs. The 64 KiB message cap remains. GitHub public PR import uses the new raw cap; no new private-repo support. Oversize or malformed input is rejected rather than silently truncated. Snapshots deduplicate per chat and survive reconnect/restart; local chat deletion cascades to the stored review. There is no separate snapshot deletion/GC UI yet.

The collapsed snapshot uses only a file manifest; expanding a file loads that file's own payload. Unified/Split, notes, hunk folding, copy and independent file scrolling remain as before.


Use actual captured successful terminal output by tool_message_id when complete. Do not copy a large patch through model context. Snapshot references are same-chat immutable presentation data, not a filesystem permission.


## v0.36 — native Rune DiffView
The reviewer embeds Rune Kit DiffView per expanded file with Agent Chat's dark palette. Native syntax highlighting and changed-word emphasis, gutter range selection and Copy lines are available in Unified/Split. Copy hunks still returns the exact represented patch. Small reviews remain inline; larger files scroll independently. Added/deleted files show a single side in Split. The strict patch validator, immutable reference/import limits and authorization are unchanged. Only supplied hunk lines are available; missing full-file context is not reconstructed or read from the workspace.
