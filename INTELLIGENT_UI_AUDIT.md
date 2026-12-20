# Intelligent UI audit — v0.37 baseline / v0.38 changes

Scope: actual v0.37 sources, not a feature wishlist or comparison against another private UI. Audit on 2026-12-08. No external runtime, new widget family, Rune modification, or permission change.

## Existing functionality (do not duplicate)

| Source | Existing implementation | Decision |
|---|---|---|
| `src/dsl.rs`, `src/semantic.rs`, `src/data_ui.rs`, `src/components.rs` | Typed scalar expressions, derived dependency DAG, local state, atomic batches, data filtering/sorting, conditional branches, repeat, bounded reusable component expansion | Reuse |
| `src/layout_model.rs`, `src/layout_ui.rs`, `src/presentation.rs`, `src/choice_ui.rs` | Flexible row/column/grid boxes, typography, icons, tabs, disclosures, forms, choice cards, quiz, sliders, inputs, semantic colors | Reuse; no additional form framework |
| `src/plot.rs`, `src/spatial_model.rs`, `src/spatial_ui.rs`, `src/graphics.rs` | Function plots, bands, parametric curves, heatmap, 3D surfaces, DAG flowchart, camera controls, vector geometry, click actions, animation and local simulation | Reuse |
| `src/workspace_model.rs`, `src/workspace_ui.rs`, `src/presentation.rs` | Benchmark paired values, directional verdict and percent delta, tables, bar/line/donut/waterfall charts, test-report compositions | Reuse; no bespoke benchmark/test widget |
| `src/graphics_model.rs`, `src/graphics.rs`, `tests/matrix_v33.py`, `tests/report_v25.py` | Rounded rectangles, dashed/arrow paths, passive text/TeX overlay labels; real static 6x6 matrix and report examples | Reuse |

## Concrete gaps and decisions

1. `Primitive.fill/stroke` were `Option<String>`, and label color was `String`, so reactive palette changes required duplicated shapes with visibility expressions or selected outline. Implemented the existing Expr type, requiring text statically and legal color at evaluation. Literal hex continues to work. Label semantic colors retained; geometry hex only. Static invalid literals reject; dynamic invalid color shows a render error, not arbitrary fallback. No new execution surface.
2. Shape repeat supported a zero-based instance index, but scene labels had no repeat and could only interpolate existing variables. Implemented shared bounded repeat with indexed `value` and color expressions. `text`, `tex`, `value` mutually exclusive. Lifted per-family shape limit from 32 to 128, not the existing 128 expanded shape total. Labels at most 48 expanded, computation weighted by declared capacities. The original 64 authored-shape/48 authored-label limits, 50k graphics budget and 250k aggregate computation budget remain.
3. `Presentation::render` caches compiled documents and `DerivedPlan` but traverses the visual tree on render; `graphics::render` reconstructs shape geometry/labels/hit regions. The v0.35 history-projection optimization is separate. A real frame/profile bottleneck was not established for interactive SDK documents. Defer incremental subtree caching or renderer replacement until measured. No new FPS claim.
4. `LineChart` binds categorical labels to explicit series; `datasets` supply table/repeat rows but not a general large data-backed plot. Limits: 64 line labels, 6 datasets/160 total rows, 32 KiB generic visual block and 64 KiB message. Nonuniform sample spacing/log axes/large data artifacts may warrant dedicated work for measured R&D needs. Do not silently relax bounds or add unbounded array/loop types.
5. Transform composition is per primitive (uniform scale/rotation/translation); no hierarchical transform groups or generic SVG import. Not a blocker for supplied examples. Defer.
6. Canvas hit regions have pointer actions, not per-shape keyboard/accessible controls; labels are passive overlays. Improve when a concrete accessibility/keyboard interaction is requested; ordinary forms and buttons already exist.

## Evidence

Compact JSON serialized with Python `ensure_ascii=False,separators=(',',':')`: prior static matrix 8799 bytes, new interactive 3481 bytes (~60.4% smaller). 48 actual shapes and 12 labels in both; new payload describes 3 shape and 2 label families. The interactive example is a one-hot selector illustration, not proof of the mathematical statement. Native X11 MCP validation and click test checks state and active tile pixels; row, column and cell click each update local state, no outbound message. Headless type/scope/budget tests cover missing variables, wrong scalar types, invalid literal/dynamic paints, count/limit, exclusive label content and total expansion. See `evidence/v38`. Not token or FPS measurements. No Windows/Sol verification.

## Roadmap after this narrow iteration

Do not devote another release to speculative SDK widget expansion. Prioritize actual Windows/WSL process control and platform acceptance, and real Sol MCP steering/reconnect/60s wait, image response and clipboard support. Next local-runtime options: incremental live output reads and measured GUI frame costs; full-file diff context when genuine snapshots are available. No redundant rg wrappers, invented inference states or separate orchestration runtime.
