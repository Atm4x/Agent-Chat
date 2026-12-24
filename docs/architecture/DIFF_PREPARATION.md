# Embedded diff preparation (v0.111–v0.112)

The embedded diff retains the local Rune Kit view. At the pinned Rune revision, the public upstream data constructors do not support adopting our strictly validated line stream, and independent hunk folding is not exposed. The existing strict snapshot parser remains authoritative. Word ranges use the upstream rune-headless implementation instead of a duplicate.

## Ownership and lifecycle

- `PreparedEmbeddedDiff` is a data-only transferable result: file, paired lines, rows, keys and lookup indexes. `DiffState` owns UI handles, selection, annotations and viewport state. Both synchronous and worker paths share the row-building implementation.
- The worker loads the exact scoped immutable snapshot from `Store`, validates it and prepares the requested layout mode. The UI polls the result at its existing refresh cadence. It adopts only an active matching file/snapshot scope; otherwise it drops the result.
- A single preparation slot bounds concurrency. Cancellation does not forcibly interrupt SQLite or CPU work; the slot remains occupied until completion. Cancellation and scope changes prevent stale publication. Errors are scoped to the requested file. There is no unbounded queue.
- Inline diffs remain synchronous. Stored mode transitions use the v0.112 path below. Syntax and word-range materialization remain lazy. These changes do not eliminate all UI work or change patch semantics.

## Acceptance

Run the headless suite and desktop typecheck. On a host able to compile Rune desktop code, run `prepared_review_worker_adopts_only_live_scope_and_mode` and existing embedded-review tests, then exercise open/close/reopen, split/unified, hunk collapse, large snapshots and copy/selection. Measure UI responsiveness using matched binaries before claiming a speedup.

## Stored mode changes (v0.112)

The initial v0.111 worker only prepared the requested mode at open time. The old renderer still called `set_mode` synchronously on an existing view, including when a user changed mode during the initial import. The local Kit now shares the immutable file model through `Arc<Vec<FileDiff>>`. A `ModeLayoutRequest` captures this model, the current fold/gap state and the globally unique `keys_rev` of the source layout. `prepare` calls the same pure row builder as the synchronous path and produces `PreparedModeLayout`. It contains no UI handles. Capturing the request copies fold/gap metadata, not hunk lines. `apply_mode_layout` accepts only the captured layout generation and a different target mode. Annotation, selection and viewport state remain on the existing `DiffState`; installation uses the same key-based visible-row remapping as `set_mode`. A fold, reveal, file replacement or any intervening row installation rejects the stale result, even if the shape later becomes equal. `set_mode` remains the synchronous API for generic Kit/inline callers.

`ReviewCache` sends initial open and mode changes through the same single `ReviewJobs` lane. The old view remains mounted with its real mode and controls while the requested mode is pending; a small status label distinguishes pending/error from completed. Explicit mode actions cancel conflicting relayouts in the exact review block and clear that block's mode errors for retry. Closing a file, resetting its scope or leaving the retained message set cancels publication as before. Initial opens may finish in their originally requested mode after a toggle; their valid file model is adopted, then the requested mode is prepared on the same lane. No stale mode result is allowed to replace a different layout generation. The request is never an instruction to re-read the snapshot, re-pair the lines, or rebuild the view's UI handles. A failed relayout preserves the current view and is cached by file/mode until retry, close, reset or eviction. Jobs remain non-preemptive; a cancelled job keeps the lane until completion. Multiple open files transition independently on this lane, not as one atomic review-wide mode swap. Small stored files also use the lane, so they may have a poll-delay even when layout preparation is cheap. Repeated folds may postpone the requested switch until a stable source generation exists.

Memory/time limits: one candidate row layout may coexist with the current layout. The source line model is shared, but row arrays, keys and lookup indexes are newly allocated. Capturing the fold/gap state is O(hunks); adoption still performs the existing top-key search, swaps indexes and releases the previous layout on the UI thread. This is not a full O(visible) renderer and does not prove a responsiveness or throughput improvement. Fold/unfold itself and inline review preparation remain synchronous. No engine/vendor, schema, transport, permission or history changes.

### Acceptance

- Run actual `ReviewJobs` and `ReviewCache` Rust tests, including scope, adoption, cancellation and mode generation checks.
- `cargo check --release --locked --offline --tests -j1` checks all desktop test targets, including the new actual `mode_worker_keeps_old_view_and_rejects_stale_fold_and_toggle` fixture.
- Run the actual desktop tests and use a large stored diff to verify mode toggle while preparing, toggle-back, fold during preparation, repeated selection/copy, navigation, errors/retry, close/reopen, different files sharing the lane, and correct old/new headers while pending. Capture matched current binaries for any new performance claim.
