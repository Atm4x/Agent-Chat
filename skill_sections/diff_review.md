# Agent Chat — diff_review

This section is an on-demand tool and format reference. Use managed_send_message for supported inline diffs and reports. The desktop can still display older stored snapshot references; current managed replies cannot publish a stored diff_ref.

## File trees, inline diffs and benchmarks

Use `file_tree` to show a compact, collapsible snapshot of a project, not to browse the host. `spec` has `title`, optional absolute local `root`, and `entries` (1–128). Entries use forward-slash relative `path`, optional `directory` (default false), `status` (`unchanged`, `added`, `modified`, `deleted`, `renamed`) and `detail`. Implicit parent directories are generated. Duplicate paths, path traversal, file/directory conflicts and excessive depth are rejected. The root is a display/navigation hint, not a permission grant or trusted sandbox. The user can copy paths or explicitly reveal an item in the OS file manager when a root is provided. Deleted items have no Reveal action. No disk enumeration, file reads, edits or Git invocations are performed.

```jsx
<Document><FileTree spec={{"title":"Changed project files","root":"D:/Projects/demo","entries":[{"path":"src/main.rs","status":"modified"},{"path":"src/report.rs","status":"added","detail":"Report calculation"},{"path":"tests/report.rs","status":"added"},{"path":"Cargo.toml","status":"unchanged"}]}}/></Document>
```

Use `diff` for a read-only review of text changes. `spec`: `title`, optional `root`, `files` (1–12), each `{path,old_path?,patch}`. Paths have the same rules as file_tree. `patch` is the exact unified text **hunk body**, starting with `@@ -oldStart,oldCount +newStart,newCount @@` (counts may be omitted for one line), followed by space-prefixed context, `-` deletion, `+` addition, and optional `\\ No newline at end of file` markers. Do not include `diff --git`, `---`/`+++` file headers, mode metadata, binary patches or combined merge diffs. The validator checks hunk counts, ranges, and ordering. The UI computes old/new line numbers and per-file addition/deletion counts. Files start collapsed. Copy hunks copies the original supplied text, not a reconstructed git-apply patch. No automatic apply. Limits: 60,000 aggregate hunk bytes and 2,048 bytes per hunk line, subject to the document byte/complexity limits. No fixed line or hunk count cap.

```jsx
<Document><Diff spec={{"title":"Review changes","files":[{"path":"src/report.rs","patch":"@@ -1,3 +1,3 @@\n pub fn count(n: u64) -> u64 {\n-    n + 1\n+    n.saturating_add(1)\n }\n"}]}}/></Document>
```

Use `benchmark` for explicitly supplied paired numeric measurements or local what-if values. `spec`: `title`, optional `baseline_label`, `candidate_label`, and `rows` (1–24). Each row has `label`, `baseline`, `candidate` (numeric expressions), optional `unit`, and `better` (`lower`, `higher`, `neutral`, default neutral). Values must be finite, nonnegative and at most 1e15. Relative change is `(candidate-baseline)/baseline*100`; zero baseline yields N/A. Color follows the stated direction, not the sign of change. Each pair of bars shares its own maximum; do not compare bar lengths across different metrics. The renderer does not run or verify benchmarks. Clearly distinguish illustrative values from measured evidence. Expressions can depend on document state/derived values. Workspace components cannot be nested in `repeat`. Tree/diff expansion state is local to the current process; existing reactive variables retain their usual persistence.

```jsx
<Document><Benchmark spec={{"title":"Illustrative comparison","baseline_label":"Before","candidate_label":"After","rows":[{"label":"Latency","baseline":10,"candidate":8,"unit":"ms","better":"lower"},{"label":"Throughput","baseline":100,"candidate":125,"unit":"ops/s","better":"higher"}]}}/></Document>
```

## Reviewing actual changes

Use managed workspace tools to inspect changes. If local shell is enabled, managed_exec_command can obtain a small Git diff; use tool output as evidence. For an inline `diff`, split file headers from their hunk bodies and provide actual paths, not guessed content. Pass the block in managed_send_message; its compiler checks the review before saving. For oversized reviews, send focused valid hunks in separate messages or a Markdown attachment. An inline review is presentation, not an apply patch operation.

Optional `files[i].notes` items have `side` (old/new), `line` and `text`. Refer to a line present in the supplied hunks. The local Rune view supports folding, Unified/Split, notes and copying. Missing file context is not reconstructed. Historical snapshot references still render in the saved chat, but the managed route does not create or accept new snapshot references.
