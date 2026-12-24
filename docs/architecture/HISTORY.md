# Conversation history and search

The desktop uses one bounded continuous virtual history. The SQLite Store loads pages of 32 ordinary messages with grouped tool records (`src/store/history_store.rs`); paging is an internal data operation, not a second UI mode. Current viewport motion can request earlier/newer rows and preserve anchors. Search navigates to matching messages while keeping both sides accessible. Selection/scroll support in the supported Windows package comes from the pinned [Rune overlay](../../tools/rune_preview/README.md). Local/global search is independent of the visible window and validates exact conversation scope.

Read receipts are based on actual live geometry and focus, not simply loading the newest page or arrival. The visible unread frontier is cumulative; archive viewing does not advance it. The Store checks the previous snapshot and exact message ID within its transaction. Geometric visibility is not an OS/GPU present or proof of human comprehension.

Search uses a separate bounded reader lane with generation/scope cancellation. The optional `AGENT_CHAT_HISTORY_SEARCH_INDEX_PREVIEW=1` is an explicitly gated search optimization (not a different history UI). Candidates remain verified by the exact SQLite predicate. See `src/store/history_search.rs` for admission, budget, cancellation and fallback. Current code/tests are the source of truth; historical comparative profiles are in Git history. Do not use the removed fixed-chat MCP route or old Rune staging patches as a test entry point.

Run the native package regression gates and `cargo test --locked --bin agent-chat history_ui_tests` in an isolated profile. No live DB is needed.
