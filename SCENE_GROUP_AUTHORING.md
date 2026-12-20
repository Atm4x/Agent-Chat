# Collection-driven spatial authoring — v0.66.0

The owner wants agent-friendly scientific diagrams rather than merely an expressive graphics API. This release adds collection-scoped mixed scene groups and regular grid authoring. It does not claim that agents independently prefer the language; the test is a paired authoring/renderer comparison and five additional native scenarios.

## Matched authoring comparison

`tests/fixtures/v66_compare/matrix_v65.jsx` and `tests/fixtures/v66_groups/22_matrix.jsx` describe the same 4×4 Boolean matrix, including a colored indicator, label, and aggregate metrics. The legacy fixture uses the v0.65 leaf-repeat syntax; the new fixture uses one collection group. Counts include the entire authored document, not generated IR or tool calls.

| Metric | Leaf repeats | Collection group |
|---|---:|---:|
| UTF-8 bytes | 676 | 558 |
| Physical lines | 8 | 10 |
| Manually calculated absolute-position components | 4 | 0 |
| Explicit indexing into `bits` in leaf expressions | 4 | 0 |
| Explicit canvas dimensions | 2 | 0 |
| Resolved matrix cells | 16 | 16 |

Byte reduction: 118 bytes (17.46%). The line count increases because a group is explicit; the author specifies local cell geometry once, not parallel indexing/position formulas. The optional corner indicator still uses a local `[58,10]` coordinate. This is not a measured token, time, or independent first-pass-generation comparison.

Exact model regression checks both shape positions/sizes, circle radius/positions, labels and paint for all 16 cells. The final native gallery captures both variants in 1400×1000 windows. The 328×256 canvas crop (83,968 pixels) is identical: zero differing pixels. Other visual states/window sizes are not claimed to be pixel-equivalent.

## Additional scenarios

- `23_partitions.jsx`: a sorted, filtered record array drives whole mixed groups (block, bar, label). Actual native clicks test 3→2→0→3→2 cells, pixel presence at all three fixed slots, SQLite threshold state, and filtered restoration after restart.
- `24_nested.jsx`: two parent records own three numeric values each. Nested group sources read the enclosing record; descendants can reference both lexical scopes.
- `25_motifs.jsx`: three copies of a linked two-block motif, with same-scope static connectors. One authored topology and local geometry.
- `26_dot_grid.jsx`: 8×8 colored point grid, no canvas size or point-coordinate expressions. The remaining index arithmetic describes the selected subregion, not position. This is a geometric illustration, not a mathematical theorem.

All five new sources and the legacy matrix are accepted by the actual MCP compiler and rendered in native CPU Rune/X11. All five new fixtures also have captures at a 720px window width. These are authored/inspected fixtures, not a blinded test of arbitrary model output.

## Architecture and invariants

- `scene_authoring` normalizes literal group repeats to numeric arrays, flat grid props to a shared `GroupGrid`, and cell geometry defaults before same-scope connectors. A single untransformed root grid fits the declared capacity and adds at least 12pt margins; explicit canvas dimensions and transforms remain available. No clipping guarantee for geometry extending outside its cell; no text-aware auto-sizing or adaptive column reflow.
- `GroupRepeat` stores a typed expression, capacity, and two local names. Semantic traversal is lexical: source in outer environment; body, visibility and transform in per-item environment. Distinct local names prevent capture, and JSX resolves member references accordingly. Nested group capacity products charge against global expanded-shape, label, group and compute bounds.
- `SceneLeaves` projects each group source once per enclosing instance. All leaves in an instance share its immutable environment (Arc); old ordinary groups need no scope allocation. The same renderer handles geometry, labels and paint. Scoped memo dependency traversal includes the collection and external expressions, excluding local aliases only within their lexical subtree. No alternate frontend/renderer or additional dependency.
- Repeated descendants are read-only; `selectable` or click handlers are rejected, and a document selection ID cannot highlight a repeated read-only template. Simulations with repeated collection groups are rejected. Stable per-item interaction keys and stale-event revalidation are explicitly deferred. Fixed local connectors can be copied with a motif; cross-group/reactive anchor topology remains unsupported. A 720px window scales diagrams; tiny secondary labels can become small rather than reflowing. Windows/Sol and performance not rechecked.
