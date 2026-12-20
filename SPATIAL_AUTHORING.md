# Spatial authoring audit — v0.65.0

Goal: the owner should not have to calculate coordinates or hand-align every diagram. The common source pass now supports explicit layers and connectivity-driven DAG layout. The author can choose a semantic topology, not a series of hand-tuned rectangles. Existing free geometry remains the correct tool for scientific curves, dot partitions and arbitrary drawings; no specialized R&D widgets were added.

## Implementation

`scene_layout.rs` normalizes shared frontend-neutral source before `scene_authoring.rs` lowers ordinary shapes and labels. `Graphics layout="dag"` accepts named block/rect families and named links. `spatial_model::rank_layers` is the same deterministic longest-path topological rank kernel used by the existing Flowchart. It does not replace the legacy Flowchart renderer. Explicit `SceneLayer` controls row grouping. Omitted canvas width defaults to 620; height is fitted to row heights and spacing subject to the existing bounds. Blocks have equal slots and capped widths, with automatic insets/label placement inherited from v0.64. Non-fitting rows and cycles are errors rather than silent overlap.

`SceneConnect` supports forward references to static local anchors or regular layer families. Cardinal sides can be selected explicitly; default facing sides are inferred. For family sizes n,m it emits max(n,m) links with integer balanced grouping. All links incident on the same side of one member share ordered ports along the straight span (taking radius into account). Sort by opposite endpoint position, then declaration order for ties. Fully rounded sides or `.center` may share a point. No crossing optimization across an entire graph or obstacle-avoiding router. Links form an underlay in their scope; other nodes keep authored order (DAG ranks determine order of ranked blocks). Port coordinate vectors are lowered to ordinary bounded expressions; affine sequences use compact expressions. No new runtime or state is introduced. Existing AST validation, expanded shape/label limits, expression costs and both frontend semantics stay authoritative.

## Authored size, not inferred tokens

| Scenario | v0.64 bytes | v0.65 bytes | Physical lines old → new | Manual geometry fields old → new |
|---|---:|---:|---:|---:|
| Reference 01: 4 inputs → 1 derivative → 1 result | 545 | 419 | 8 → 8 | 10 → 0 |
| Reference 05: 8 → 4 → 2 → 1 merging tree | 731 | 510 | 10 → 10 | 14 → 0 |
| Total | 1276 | 929 | 18 → 18 | 24 → 0 |

Actual authored UTF-8 byte counts including final newlines, measured from `tests/fixtures/v64_reference/{01_derivative,05_merge_tree}.jsx` and `tests/fixtures/v65_layout/{21_auto_derivative,19_auto_merge}.jsx`. Manual geometry fields count `at`, `size`, numeric `from`/`to`, `points`, `center`, `control`/`control1`/`control2`. Neither mathematical validity nor exact visual identity is claimed. Explicit topology/shape IDs replace coordinate formulas; the two new fixtures also omit canvas dimensions. This is a 27.2% reduction in source bytes, not measured inference tokens or controlled agent success. The fork variant `20_auto_fork.jsx` is a conceptual adaptation, not equivalent to the original bracket annotation, so excluded from the byte comparison.

The six v0.65 fixtures include the two reference patterns in both explicit-layer and DAG modes, a new five-block pipeline with a horizontal same-row link, and a fork/merge diagram. All previous 17 reference fixtures remain in the headless regression. `tests/ui_gallery_v65.py` uses disposable X11/CPU Rune windows and real local MCP validation/publication; full screenshots are in `evidence/v65/gallery`. Intermediate pre-port screenshots are separate from final evidence.

## Remaining authoring gaps

- Named anchor geometry and graph topology are static. Typed reactive labels/paints continue to work; dynamic repeat counts, arbitrary expression-driven positions, transformed/conditionally visible anchor targets and cross-group links are not supported.
- Graph placement has no global crossing minimization, obstacle routing, edge labels or text-measure-driven row/box sizing. Long labels may need explicit layers with larger heights or free geometry. Dense diagrams scale rather than reflow; readability at very narrow widths is not guaranteed. Arbitrary curves, matrices and repeated mixed subgraphs still need a composable data-driven scene-group abstraction.
- True first-pass agent generation success, authoring time and inference-token savings are not measured. Next evaluation should give agents unseen tasks, test the first emitted document, and measure retries and authored complexity. Do not equate expressive capability or a successful hand-authored fixture with agent usability.
