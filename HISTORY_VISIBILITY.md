# Read frontier and live history (v0.109 candidate)

The v106 native observation fixture demonstrated a defect: a focused window scrolled above the tail left the history pixels unchanged on arrival of the 21st message, while `agents.seen` advanced to its ID. `HistoryRequest::Latest` names the page, not the user's location within it.

## Contract

- Geometry: only unread agent message rows in the live history subscribe to upstream Rune `El::on_visible`. The current Rune uses the drawn rect clipped by scroll/ancestor/window bounds, effective nonzero opacity, and a 50% visibility threshold relative to the portion that can fit in the viewport. It is not a GPU-present acknowledgment, occlusion proof, reading comprehension, or per-glyph visibility test.
- State: `HistoryVisibility` owns current visible unread message IDs and a generation scoped to the live page and active conversation. Navigation/reset invalidates observations; negative reports and eviction remove them. `on_scroll_tail_gap_if(48.)` controls the jump-to-tail affordance; it does not authorize receipts. Observations do not modify DB state from a rendering callback.
- Policy: refresh can propose only the largest *observed* ID if the window is focused and visible, the live page is active, and neither the image preview nor the image comparison is open. It preserves the pre-existing cumulative frontier semantics (older incoming messages are considered read when the frontier advances). Archive pages never advance it. The model does not add individual message receipt rows or change the MCP receipt protocol.
- Storage: `HistoryProjection::refresh` accepts `Option<i64>` instead of an unbounded Boolean. Within the projection transaction it checks the preceding cursor's chat, page, DB epoch and reset revision, as well as an exact agent message ID in the preceding decoded projection. It does not derive the frontier from the *new* page head. The existing read/update transaction rolls back on failed decoding. The authoritative unread count is computed at the same snapshot as the projection (on changed revision/seen/details); unchanged refresh returns the previous count. A subsequent arrival is not acknowledged accidentally.
- UI: the header displays `↓ Latest` when the live viewport is >48 pt above the tail or has unread messages. Clicking uses the existing explicit scroll-to-bottom command; the click itself cannot mark a message read. Read observations come from the normal UI render callbacks.

## Boundaries

No changes to Rune vendor, dependencies, storage schema, permissions, transports or agent ACK behavior. Still a 32-conversation-message page, including full grouped tool runs; continuous history and preservation of scroll position across page eviction are separate tasks. This does not claim to solve them. Do not equate Rune geometric visibility with actual OS/GPU present or freedom from occlusion by arbitrary overlapping UI.

## Test gates

- `cargo test --release --no-default-features --locked --offline -j1` checks the transaction and visibility state logic.
- `cargo test --release --locked --offline -j1 incoming_receipts_follow_drawn_history_not_loaded_rows` exercises the full public GUI Runtime and store at 1x, 1.25x and 2x; includes offscreen arrivals, jumping and focus changes. Needs compiled desktop Rune.
- `python tests/history_visibility_v109.py --binary /path/to/desktop/agent-chat --evidence /path/to/new-output` performs genuine X11 wheel events and verifies the unchanged history crop, SQLite read frontier and return to tail. Use a disposable Linux/Xvfb host, no other test on that display/port. The older `tests/history_follow_v106.py` remains an observational baseline, not a regression gate.

The candidate is not an accepted GUI release. v108's memory-limited GUI codegen blocker still applies. See the accompanying profile for the exact tests actually executed in this iteration.
