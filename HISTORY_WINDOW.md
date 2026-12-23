# Bounded live history retention (v0.110 candidate)

## Problem and scope

The live history request selected the most recent 32 ordinary messages at every refresh. Once the page was full, a later arrival advanced the first row even if the user was reading above the tail. This is separate from the v109 geometric read-frontier contract in `HISTORY_VISIBILITY.md`.

## Contract

`HistoryRequest` selects the conversation page (live or archive). `LiveWindowPolicy` independently selects `FollowTail` or `Preserve`. Only a live page is eligible for preservation. In the same conversation epoch and reset revision, `Preserve` prevents a refresh from advancing the first row when the canonical latest page would evict it; the previous interval is queried as fixed bounds, preserving existing tool-group semantics. When there is still space in the page, normal appends are allowed. The page never grows beyond 32 ordinary messages solely to preserve its start. The existing policy of including complete tool groups still applies; this is not a bound on total raw records or rendered memory.

The held page still receives updates to its own rows and tool details. The latest unread count and `has_newer` are derived from the same database transaction. An off-page message cannot be acknowledged by merely loading metadata. The previous observed-frontier admission and transaction rollback rules are unchanged. A reset/recreated chat cannot retain the old interval or consume its observed receipt.

A held page has `has_newer=true`. Resuming `FollowTail` recomputes the canonical bounds even if the DB revision has not changed. The unchanged-projection guard includes bounds equality. Delta loading cannot skip newly admitted suffix rows solely because the database revision matches. Returning to the tail loads the latest page; this may intentionally skip intermediate pages if many arrivals accumulated.

`HistoryVisibility` records `on_at_bottom_if` separately from the 48 pt jump-button affordance. Rune's bottom report is within 1 logical point and is scoped to the live-history generation. Unknown/mounting state defaults to following. The normal poll consumes this report; an explicit Latest action overrides preservation for that refresh and requests Rune's existing instant scroll-to-bottom. The jump affordance is visible for a held page even if no unread agent messages remain. Old archive navigation and cumulative seen semantics remain unchanged.

## Limitations

This is bounded page retention, not continuous history virtualization. It does not preserve exact scroll geometry when an existing row grows, a view is resized, a chat resets, or the user explicitly jumps to the latest page. A callback reports previously rendered geometry, not an OS compositor or GPU present acknowledgement. New arrivals concurrent with a same-frame scroll are subject to Rune's normal observer/poll ordering. Sending while in a live held page does not itself override retention. No engine, vendor, schema, transport, permission or steering changes.

## Gates

- `cargo check --release --locked --offline --tests -j1` checks both desktop Runtime fixtures and normal app test targets.
- `cargo test --release --no-default-features --locked --offline -j1` covers the model and actual SQLite projection. New cases include the 31/32/33 boundary, a 200-message burst, unchanged-revision resume, expanded tool details while held, reset/epoch handling, and a deterministic independent two-chat model.
- `cargo test --release --locked --offline -j1 history_retains_page_at_eviction_boundary` requires a larger-memory host for actual Rune Runtime codegen. Checks mounted IDs, first row rect, scroll offset, unread frontier, and programmatic bottom return at 1x, 1.25x and 2x. Run v109 `incoming_receipts_follow_drawn_history_not_loaded_rows` too.
- `python tests/history_window_v110.py --binary /path/to/desktop/agent-chat --evidence /path/to/empty/output` exercises 32 initial messages, real wheel events, five arrivals, stable pixel crop, SQLite read frontier and real return to tail. Run on a disposable Xvfb host with no other test using display :196 or port 18796. Existing `tests/history_visibility_v109.py` remains the separate 20→21 scenario.

The complete default desktop build, native fixtures and performance acceptance remain open because of v108's 4 GiB codegen failure. See `evidence/v110/PROFILE.md` for measured checks, not just the gate specification.
