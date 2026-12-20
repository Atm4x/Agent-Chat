# Reference capability gallery — v0.64.0

The owner supplied 17 screenshots of scientific visual explanations. This is a capability/authoring benchmark, not an attempt to prove the mathematical statements or reconstruct the exact original implementation. The fixture numbers follow the archive order. All sources are in `tests/fixtures/v64_reference`, all native Rune screenshots in `evidence/v64/gallery`. `tests/ui_gallery_v64.py` validates/publishes via the real loopback MCP and uses a fresh temporary database per fixture, CPU Rune/X11. No existing user DB is used. It also reproduces the previous layout bug using the unchanged v0.63 source and captures compact and narrow states.

| # | Capability | Source | Lines |
|---|---|---|---:|
| 01 | Four inputs converge into two labeled blocks | 01_derivative.jsx | 8 |
| 02 | 8×8 colored matrix and two outcome blocks | 02_space.jsx | 9 |
| 03 | Repeated slots and curved links | 03_parity.jsx | 8 |
| 04 | Peaked curve, dashed comparison, axis/legend | 04_degree_curve.jsx | 15 |
| 05 | 8→4→2→1 merging tree | 05_merge_tree.jsx | 10 |
| 06 | Three sliders and two derived metrics | 06_degree_budget.jsx | 14 |
| 07 | Clause-to-dot-matrix diagram | 07_clause_deficit.jsx | 9 |
| 08 | Oscillatory paths and two conclusions | 08_current.jsx | 10 |
| 09 | Row/column partition of dots | 09_partition.jsx | 11 |
| 10 | Three fractional percentage progress bars | 10_cost.jsx | 7 |
| 11 | Triangle comparison with a common-resource vertex | 11_common_resource.jsx | 12 |
| 12 | Interactive domain and rank curve, endpoint point | 12_rank.jsx | 6 |
| 13 | Forked recurrence diagram | 13_recurrence.jsx | 10 |
| 14 | SAT/UNSAT gap bracket | 14_gap.jsx | 14 |
| 15 | Six-input convergence and two matrices | 15_collective.jsx | 13 |
| 16 | Eight inputs, grouped slack and shared annihilator | 16_annihilator.jsx | 13 |
| 17 | Segmented coverage bar, percentage legend | 17_coverage.jsx | 5 |
| | Total | 17 fixtures | 174 |

The counts are physical nonempty authored lines including declarations and opening/closing tags, not measured inference tokens or controlled agent success rates. Two fixtures needed coordinate-expression corrections during first compilation. Visual comparisons are qualitative: all 17 render; surrounding original prose and exact mathematical calculator behavior are not inferred from screenshots. The degree and rank examples are explicitly illustrative; their initial values and qualitative shapes reproduce the visual use cases, not a verified theorem. Existing sliders/plots/metrics handle the reactive forms. Exact pixel identity is not a goal, but legibility, concise authoring and native reflow are. The scene itself scales rather than reflows on a narrow window; dense diagrams may become too small. Short geometry still requires coordinates, and arbitrary graph layout, automatic connectors, a general collection-driven scene loop and automatic label avoidance are not provided. These are stronger candidates for the next authoring iteration than another list of bespoke chart widgets.

Authoring contract: common source normalization (`scene_authoring.rs`) generates canonical shape/label nodes and IDs before typed validation; it does not add a renderer or bypass limits. `SceneBlock` carries a label and box from one coordinate pair/size. Literal repeat removes count/limit duplication; `%` supports grids and modular indexing. Shapes with handlers need explicit IDs. Standard tones unify painted shapes, layout surfaces and outlines. Explicit zero insets/radius/start alignment are the compatibility escape for intentional edge-to-edge boxes.
