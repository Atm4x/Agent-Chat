# Agent Chat — graphics


For managed replies, use `managed_send_message.jsx` with a raw `Document` root. Underlying JSON DSL examples below are reference shapes, not a sendable body; for spec-based components use JSX such as `<Document><Graphics spec={...}/></Document>` with the actual spec object. Wrap standalone JSX view snippets in a Document, keeping state declarations before it.

### Continuous visualization and images (v3)
- `plot`: `title`, `domain:[x_min,x_max]`, `series` (1–5 entries), optional `x_label`, `y_label`, `height` (120–360). Each series has `name`, `value` expression, optional `band:[lower_expr,upper_expr]`, `color` hex, `points` boolean (sampled dots instead of a line). The variable `x` is bound locally to 121 evenly spaced samples; state variables remain accessible. Nonfinite/invalid samples create gaps. Axes auto-scale from the visible data, and hover reads the nearest sample. Bands are descriptive, not automatically statistical confidence intervals.
- `heatmap`: `title`, `x_domain`, `y_domain`, `value` expression evaluated at cell centers with local `x`,`y`, optional `x_label`, `y_label`, `resolution` (8–40, default 32), `height` (120–360). A numeric color ramp shows relative values; invalid cells are blank. The color range is automatically recomputed.
- `image`: `source` = base64 data URL with exact prefix `data:image/png;base64,`, `data:image/jpeg;base64,` or `data:image/webp;base64,`, optional `alt`, `caption`, `height` (80–420). Markdown `![alt](data:image/png;base64,...)` also works. Encoded URL max 24000 characters, source dimensions <=1024 per side, 1 MP, <=4 MiB decode allocation; previews are downscaled to 768px and still-frame only. No URLs or local paths are opened.
- Plot computation is capped at 250000 expression-node evaluations per document. `x` and `y` are local sampling variables; do not use them for interactive state in plot/heatmap expressions.
- Send actions show an explicit outgoing message preview, with a send indicator on the button. Buttons support optional `tone` (primary, secondary, quiet) and `disabled` (boolean expression). Rows containing only buttons are compact, wrap when needed, and start-align with the surrounding content. For deliberate end alignment use a Box with direction="row" and justify="end".

Example function plot:
```agent-ui
{"type":"document","state":{"a":2},"children":[{"type":"slider","var":"a","label":"Amplitude","min":0,"max":4,"step":0.1},{"type":"plot","title":"Harmonic response","domain":[-6,6],"x_label":"Time","y_label":"Amplitude","series":[{"name":"Sine","value":{"op":"mul","args":[{"var":"a"},{"op":"sin","args":[{"var":"x"}]}]}},{"name":"Cosine","value":{"op":"cos","args":[{"var":"x"}]}}]}]}
```

## v0.9 — Reusable components and spatial visualization
A document can include `components` (up to 8 definitions). Each definition has `parameters` (up to 8 unique names), optional scalar `state` (up to 8 entries), and `children`. Invoke it with `{"type":"component","name":"Counter","id":"left","args":{"label":"Queue A"}}`. IDs must be unique within the expanded scope; use stable IDs. Names and IDs use ASCII alphanumeric/underscore, 1–16 characters. The argument object must match the declared parameters exactly. Definitions cannot recurse; at most 12 instances, nesting up to four, and existing document budgets still apply after expansion. Instances cannot be placed inside `repeat` templates. `{"param":"label"}` substitutes a JSON argument, `{"local":"n"}` reads a local state expression, `{"local_name":"n"}` supplies a writable variable name, and `{{local.n}}` interpolates local state in text. The `__cmp_` prefix is reserved.

```agent-ui
{"type":"document","components":{"Counter":{"parameters":["label"],"state":{"n":2},"children":[{"type":"value","label":{"param":"label"},"value":{"local":"n"}},{"type":"button","label":"Increment","action":{"kind":"set","var":{"local_name":"n"},"value":{"op":"add","args":[{"local":"n"},1]}}}]}},"children":[{"type":"grid","columns":2,"children":[{"type":"component","name":"Counter","id":"left","args":{"label":"Queue A"}},{"type":"component","name":"Counter","id":"right","args":{"label":"Queue B"}}]}]}
```

`flowchart` takes `spec:{title,nodes,edges,selection?}`. Nodes have unique `id`, `label` (max 36 characters), optional `detail`; edges have `from` and `to` node IDs. The graph must be a DAG, at most 24 nodes and 64 edges, eight layers and six nodes per layer. `selection` names writable string state initialized to an empty string or a node ID. Clicking nodes changes that variable and displays the selected details; no network calls. Layout scrolls horizontally when necessary.

`surface3d` takes `spec:{title,x_domain,y_domain,value,azimuth,elevation,resolution?,height?}`. Domains are increasing finite numeric pairs; `value` is evaluated at sampled x,y coordinates. `azimuth` and `elevation` are numeric expressions in degrees; elevation is clamped to 10–85 degrees. Resolution 8–32 per axis (default 23); height 180–420 (default 300). The native orthographic surface is depth sorted and color-scaled by sampled z; invalid samples create gaps. Attach ordinary sliders to the camera expressions to enable interaction. It is not a general 3D engine. Existing evaluation budgets apply.

State overrides and quiz answers are saved locally, scoped to the immutable message and block. Do not use widget state for secrets. Restoring widget state is not a send or an approval.

## v0.10 — vector graphics and local animation

Prefer `graphics` when a visualization is not a standard chart. It takes `spec:{width,height,title?,selection?,timeline?,shapes}`. Width 64–1024, height 64–600, up to 64 shapes. Coordinates use a top-left origin. `selection` names a declared writable string state. Each shape has a unique `id`, `geometry`, optional `fill`/`stroke` hex-color expressions (at least one; literal hex strings remain valid), `stroke_width` (0.5–20), optional `translate:[expr,expr]`, `rotation` (radians), uniform `scale` (0.01–20), boolean `visible`, `selectable`, and `on_click` (legacy assignment map or a bounded transaction of at most 8 state assignments / collection edits). Transforms are evaluated scale, then rotation about the origin, then translation. `selectable:true` stores the shape ID in `selection` on click. `on_click` atomically commits state and permitted collection edits from the current revalidated target's values; it cannot send messages or invoke tools. Simulations retain local-state-only events. When multiple interactive shapes overlap, the last authored hit wins. Stroke and fill hit-testing share the evaluated geometry; fill uses even-odd rule.

Geometry variants: `circle` (`center`, `radius`), `rect` (`at`,`size`), `polyline` / `polygon` (`points`, 2/3–128), `path` (`start`, `segments`, `closed?`). A path contains 1–16 segment objects: `line` (`to`), `quad` (`control`,`to`), `cubic` (`control1`,`control2`,`to`). All points are pairs of numeric expressions; curves are sampled to bounded polylines. Open geometry must use stroke, not fill. Raw SVG markup, scripts, external resources and HTML are not accepted. The JSON, expression and graphics computation budgets still apply; graphics cannot be placed inside `repeat`.

Optional `timeline:{duration,looping?}` declares a local clock (0.25–30 seconds). It binds read-only `scene_time` (seconds) and `scene_progress` (0–1) within the graphics expressions. The user explicitly starts, pauses or resets playback. Up to four timelines can play at once. Neither clock advancement nor shape selection sends a message. The animation clock and graph viewport are transient, not stored in history.

```agent-ui
{"type":"document","state":{"picked":"","count":0},"children":[{"type":"graphics","spec":{"width":500,"height":180,"title":"Orbit","selection":"picked","timeline":{"duration":6,"looping":true},"shapes":[{"id":"orbit","geometry":{"kind":"circle","center":[250,90],"radius":65},"stroke":"#334453"},{"id":"planet","geometry":{"kind":"circle","center":[0,0],"radius":14},"translate":[{"op":"add","args":[250,{"op":"mul","args":[65,{"op":"cos","args":[{"var":"scene_time"}]}]}]},{"op":"add","args":[90,{"op":"mul","args":[65,{"op":"sin","args":[{"var":"scene_time"}]}]}]}],"fill":"#87b6ee","selectable":true,"on_click":{"count":{"op":"add","args":[{"var":"count"},1]}}}]}},{"type":"text","text":"Selected: {{picked}} · Clicks: {{count}}"}]}
```

Existing `plot` graphs support horizontal zoom (buttons, Ctrl+wheel/trackpad pinch), pan (drag or arrows), and reset. The function is resampled on the visible X interval and Y is auto-scaled; the authored domain is the initial view, not a hard data bound. Normal scrolling remains available. Camera state is independent for each message/block/node.

## v0.13 — local keyboard input, repeated shapes and incremental derived values

Use `graphics.spec.simulation.keyboard` (optional array of up to nine distinct bindings). Each binding is `{ "key": "right", "press": { ... } }`. `press` is an optional atomic map of updates to already declared simulation state, just like `controls[].set`. Valid keys are `left`, `right`, `up`, `down`, `space`, `w`, `a`, `s`, `d` (physical WASD positions, independent of keyboard layout). Declaring a key exposes a read-only boolean `sim_key_<key>` to the simulation step, rules, stop condition, HUD interpolation, shape expressions and local event updates. Do not declare or write these reserved flags in `initial`. A binding runs its `press` map once on initial key-down while the scene is running; repeat events do not retrigger it. Held state is cleared on release, focus loss, pause, or hidden scene. The player starts the simulation and clicks the canvas to focus it. Keyboard handlers must not require global shortcuts or interfere with the chat composer. No key events are sent through MCP.

For motion, multiply a speed by `sim_dt` and conditionally apply it with `if` on a held key. Operators are binary except unary math operators and ternary `if`; nest calls rather than providing a variable number of operands. For example, the expression `{"op":"if","args":[{"var":"sim_key_right"},6,0]}` yields 6 while the Right key is held. `press` is useful for single actions such as selecting or firing. Prefer held input for movement and edge input for discrete actions. Invalid operator arities in simulation, graphics and derived expressions are rejected at parse time.

Each graphics primitive may have `repeat: {"count": <numeric expression>, "limit": <integer 1..128>}`. Count is evaluated in the scene scope and must be an integer from zero through the declared limit. Within that primitive's geometry, transform, visibility, color and click update expressions, use `{"var":"shape_index"}` for the zero-based instance index. Each generated hit target has an ID `base_id#0`, `base_id#1`, etc.; author-provided primitive IDs must not contain `#`. A click in simulation mode can write a declared local scalar from `shape_index`; outside simulation mode use ordinary writable document state. This variable is reserved and never persists outside the primitive instance. A count of zero renders no instances. The declared maximum total expanded shape count is 128 (up to 64 authored primitives); per-primitive limits also weight the existing expression/rendering budget. Do not rely on arbitrary spawn loops, unbounded collections, dynamic files, or executing code. Repetition describes rendering a family indexed by a bounded integer, not independently mutable entity arrays. A scene can encode the state of a small number of objects via ordinary local scalars.

Example: a keyboard-controlled scene with three targets and a one-shot action. Click Play, click the canvas, then use Right/Left and Space. Space reduces the number of targets by one and increments the pulse count; this is a demonstration of local input and reactive instancing, not a physical collision model.

```agent-ui
{"type":"graphics","spec":{"width":500,"height":180,"title":"Keyboard input example","simulation":{"initial":{"sim_x":100,"sim_targets":3,"sim_pulses":0},"keyboard":[{"key":"left"},{"key":"right"},{"key":"space","press":{"sim_targets":{"op":"max","args":[0,{"op":"sub","args":[{"var":"sim_targets"},1]}]},"sim_pulses":{"op":"add","args":[{"var":"sim_pulses"},1]}}}],"step":{"sim_x":{"op":"min","args":[480,{"op":"max","args":[20,{"op":"add","args":[{"var":"sim_x"},{"op":"sub","args":[{"op":"if","args":[{"var":"sim_key_right"},5,0]},{"op":"if","args":[{"var":"sim_key_left"},5,0]}]}]}]}]}},"hud":["Targets: {{sim_targets}} · Pulses: {{sim_pulses}}"]},"shapes":[{"id":"target","repeat":{"count":{"var":"sim_targets"},"limit":3},"geometry":{"kind":"circle","center":[{"op":"add","args":[80,{"op":"mul","args":[90,{"var":"shape_index"}]}]},45],"radius":14},"fill":"#e4bf87"},{"id":"player","geometry":{"kind":"rect","at":[{"op":"sub","args":[{"var":"sim_x"},16]},140],"size":[32,14]},"fill":"#87b6ee"}]}}
```

Document `derived` syntax is unchanged. The runtime now caches evaluated results and errors per compiled visual block. Dependencies are determined during compilation; results are invalidated only if dependency values change. Cycles, unknown dependencies, and invalid arities are rejected. This does not expose a new command, change the existing per-message state persistence, grant capabilities, or promise incremental rendering of all UI nodes. Game state remains ephemeral.


## v0.38 — reactive paint and indexed labels

`fill` and `stroke` now accept the same text-valued expressions as other reactive fields, e.g. `{"op":"if","args":[{"op":"eq","args":[{"var":"shape_index"},{"var":"selected"}]},"#0b827e","#191c20"]}`. Geometry colors still require valid hex strings at evaluation; literal invalid colors and non-text expressions fail static validation. A dynamic expression can still fail at runtime if its actual value is not a valid color. Use one repeated family instead of duplicating selected/unselected shapes. Each shape's declared repeat limit can be up to 128, but the original total expanded-shape limit 128 and computation budget remain; this is not a larger scene budget.

Scene labels accept the same bounded `repeat:{count,limit}` (max 48 expanded labels per scene), with the read-only zero-based `shape_index` available to position, size, visibility, value and color expressions. Each label has exactly one of `text` (interpolated literal), `value` (scalar expression displayed as text), `tex` (literal LaTeX). `color` accepts a text-valued expression returning a layout semantic color or hex. Repeat count is evaluated before adding the local index; the index cannot escape its instance. Each label family is charged at declared capacity. Labels remain passive overlays; shape hit targets own clicks. For a concrete interactive 6×6 selector example, see `tests/reactive_graphics_v38.py` in source. No new widget, tool, host action or execution permission is involved.

## Hierarchical scene coordinates and JSX scene tags (v0.53)

A scene contains an ordered list of shape, label, and group nodes. Each group accepts `translate:[expr,expr]`, `rotation` in radians, positive uniform `scale` (0.01–20 per level), boolean `visible`, and nested nodes. Local geometry is transformed by the leaf, then by its enclosing groups, from the innermost toward the scene. The renderer composes each group's similarity transform once per scene evaluation. Parent visibility suppresses the complete subtree, including picking. The compiler still validates hidden branches. Transforms use ordinary scene expressions (including timeline/simulation variables), not a new local state or time system. A group's expressions cannot use the per-leaf `shape_index`.

Every shape retains its globally unique ID and existing `repeat`, paint, selection and click assignments. Paint and hit-testing consume the same transformed vertices. Stroke widths, dashes and selection outlines remain in scene units, as in previous versions; they are not scaled by transforms. Geometry is painted in depth-first authored order; any shape can precede or follow a sibling group. Picking tests the same geometry in reverse order among interactive shapes, so later interactive shapes win overlapping hits. Noninteractive geometry does not intercept clicks. All text/LaTeX labels are passive overlays above the geometry, in their own depth-first order. Group labels are upright annotations: the center of the label rectangle is transformed, while the rectangle and font size stay unchanged; labels that do not fit entirely within the scene are hidden. Existing ungrouped labels retain the strict fit check. No rotated glyphs or per-group clipping/opacity yet.

Preferred JSX authoring uses direct scene properties, `SceneGroup`, `SceneShape`, and `SceneLabel`:

```agent-ui
state turned = false;
state clicks = 0;
<Card>
  <Button onClick={() => setTurned(!turned)}>Rotate</Button>
  <Graphics width={360} height={260}>
    <SceneGroup translate={[100,80]} rotation={turned ? 1.57 : 0}>
      <SceneShape id="arm" geometry={{kind:"rect",at:[0,-6],size:[85,12]}} fill="#628cae"/>
      <SceneGroup translate={[85,0]}>
        <SceneShape id="tip" geometry={{kind:"circle",center:[0,0],radius:13}} fill="#0b827e"
                    onClick={() => setClicks(clicks+1)}/>
        <SceneLabel at={[-30,-42]} size={[60,24]} value={clicks}/>
      </SceneGroup>
    </SceneGroup>
  </Graphics>
</Card>
```

Scene tags are structural children of `Graphics`/`SceneGroup`; `SceneShape` and `SceneLabel` are leaves. In direct JSX, shapes and groups can be freely interleaved. `SceneLabel` also accepts `text`, `tex`, `value` or a text body. `SceneShape.onClick` accepts bounded assignments to declared state and, since v0.73, collection edits in the same atomic transaction; never arbitrary scripts. `Graphics spec={...}` remains supported; do not mix it with direct properties/children. JSON can use `nodes`, an ordered array of objects tagged with `type: "shape"`, `"label"` or `"group"`. Each object uses the existing shape/label/group fields directly. A group can contain its own `nodes`. Use ordered `nodes` in new JSON. Saved documents with separate `shapes`, `labels`, and `groups` arrays render in shapes, labels, groups order at each level. Do not mix `nodes` with any of those arrays at the same level, even empty arrays; likewise do not mix direct JSX scene children and explicit arrays. See `tests/fixtures/v53_ordered_scene.jsx` and `.json` for equivalent ordered documents, and `v52_groups.*` for legacy parity. Bounds: at most 32 nonempty groups, six group levels, existing global 64 authored/128 expanded shapes, 48 expanded labels, and computation budget. Group repetition was not available at v0.53 (see v0.66 below). No nonuniform scaling, arbitrary affine matrices, arbitrary SVG, network or tool access. Since v0.75, ordinary untimed Graphics may be nested inside layout For/Repeat, including components with local state. Timelines and simulations remain excluded from layout Repeat.


### Ordered scene JSON example

```json
{"type":"graphics","spec":{"width":300,"height":180,"nodes":[
  {"type":"shape","id":"background","geometry":{"kind":"rect","at":[5,5],"size":[290,170]},"fill":"#233c62"},
  {"type":"group","translate":[50,30],"nodes":[
    {"type":"shape","id":"assembly","geometry":{"kind":"rect","at":[0,0],"size":[180,110]},"fill":"#257b83"}
  ]},
  {"type":"shape","id":"foreground","geometry":{"kind":"circle","center":[140,80],"radius":18},"fill":"#e35b62"}
]}}
```

Pure graphics with no selection, selectable shapes, click events, simulation, timeline or LaTeX labels can reuse the existing native memoized subtree. The compiler tracks actual geometry, paint, transform, repeat, visibility and text dependencies. Changing any referenced value rebuilds the scene; an unrelated state change can reuse it. This is not a GPU draw cache or a guarantee that every unchanged subtree skips all native layout/triangulation. No author syntax changes are required to use this optimization.

### Compact scientific diagrams (v0.64)

Write direct geometry children, not nested geometry records for every ordinary diagram:

```jsx
ui;
<Graphics width={620} height={200} centered={true}>
  <SceneLine repeat={4} from={[65+shape_index*163,65]} to={[310,115]} tone="info"/>
  <SceneBlock repeat={4} at={[8+shape_index*163,10]} size={[114,54]}>Q{shape_index+1}</SceneBlock>
  <SceneBlock at={[150,115]} size={[320,58]} tone="success">Combined result</SceneBlock>
</Graphics>
```

`SceneBlock` combines a rounded rectangle and centered text; `at` is the top-left, `size` the extent. Use a text body (including interpolation), `text`, `value` or `tex`, `tone` (neutral/info/success/warning/danger), optional `fontSize`, `inset`, `radius`, explicit fill/stroke, and usual geometry visibility/repetition. `SceneRect` uses `at`/`size` and optional radius; `SceneCircle` uses `center`/`radius`; `SceneLine` uses `from`/`to`; `SceneCurve` uses `from`/`to` and either one `control` or `control1`/`control2`; `ScenePolyline` and `ScenePolygon` use `points`. Standard strokeWidth, dash and arrowEnd are retained. For plain shapes choose tone or explicit paint, not both. Ordinary short shapes have deterministic generated IDs; explicit IDs are required for interactive shapes. `repeat={64}` is a bounded literal count, and `shape_index` is the zero-based iteration index; `%` is numeric remainder. Existing dynamic repeat count/limit objects remain available. Free-coordinate shapes do not route around obstacles automatically. Use SceneGroup for repeated compositions and the connected DAG mode below for ordinary diagrams. The existing shape/label/geometry, expression and expansion limits still apply. The shared source normalizer supports corresponding JSON ordered node types `block`, `rect`, `circle`, `line`, `curve`, `polyline`, `polygon` with snake_case property names. Both frontends lower to the original validated scene model. Fixed-scene SceneLabel fonts and insets scale down with native scene width. Adaptive tile scenes and dimensionless text DAGs can instead reflow their geometry. See `tests/fixtures/v64_reference` for all 17 native examples.


### Connected spatial composition (v0.65)

Prefer semantic connections to manual coordinates:

```jsx
ui;
<Graphics layout="dag" centered={true}>
  <SceneBlock id="inputs" repeat={8}>d=1</SceneBlock>
  <SceneBlock id="pairs" repeat={4} tone="info">Pair</SceneBlock>
  <SceneBlock id="result" tone="success">Result</SceneBlock>
  <SceneConnect from="inputs" to="pairs"/>
  <SceneConnect from="pairs" to="result"/>
</Graphics>
```

`layout="dag"` accepts only named `SceneBlock`, `SceneRect`, and `SceneConnect` children. The shared topological rank pass (also used by Flowchart) determines rows from edges. Families are ranked as nodes; forward references and disconnected nodes are supported. Cycles, duplicate edges, unknown IDs, and missing IDs reject. Order within one rank follows declaration order. The nominal canvas defaults to width 620 and a height fitted to the rows. Since v0.71, omit both dimensions for a content-aware plain-text DAG: Rune measures actual live labels, allocates bounded preferred widths (up to 300pt per family), wraps text without shrinking sparse scenes, and centers each family independently in its rank. Bottom-to-top links leave the source rank vertically and enter the target vertically; skip-level links get exterior lanes and separate horizontal channels in rank gaps. This avoids traversing other blocks, but does not minimize every edge crossing. Explicit cardinal/center side overrides remain straight, and either literal canvas dimension, LaTeX labels, explicit layers, timeline/simulation or unsupported visibility/anchor intent retain fixed geometry. Since v0.77, dimensionless plain-text DAGs keep the fitted scene at native scale inside a local two-axis scroll viewport (at most 440pt high). The viewport reveals the current keyboard target. Explicit/fixed scenes retain the prior scaling behavior. The 1024×600 canvas limit and local overflow diagnostics remain. No sizing or coordinates on ranked children. If you need precise row ordering or cyclic links, omit `layout="dag"` and put blocks in explicit `SceneLayer` children, with optional literal `height` (24–300, default 48) and horizontal `gap` (0–64, default 12). Row widths are computed; each block is at most 300 scene units wide. The compiler rejects non-fitting rows or canvases instead of overlapping them. Layer children are blocks/rects with literal repeat counts. Both modes allow existing typed label/paint expressions. Literal repeat=1 is valid. The existing shape, label, cost, and document budgets remain in force.

`SceneConnect from="a" to="b"` connects facing cardinal sides by default, drawing behind the scene. For explicit anchors use `from="a.right" to="b.left"`; `.top`, `.bottom`, `.left`, `.right`, `.center` are supported. Exact ID matches take precedence over suffix parsing. Each connection emits `max(n,m)` lines between its two families of sizes n and m, mapped in consecutive balanced groups (`floor(i*n/max)`, `floor(i*m/max)`). All links incident to the same member and side share an ordered port allocation: ports follow the opposite endpoints and occupy the straight span of the rounded rectangle. A fully rounded side/circle or explicit `.center` has no straight span, so coincident ports are possible. Use `arrowEnd={false}` to remove the default arrow; tone, stroke, strokeWidth, dash and explicit link ID are optional. `SceneConnect` may also connect unrepeated literal-geometry SceneBlock/SceneRect/SceneCircle siblings without using layers. Anchor references are scoped to one Graphics or SceneGroup coordinate system. Transformed/conditionally visible shapes and arbitrary expression-driven or manually repeated geometry are not anchor targets. A group can transform its entire scene and its local links together. Fixed-scene named links are straight-line underlays. In dimensionless plain-text DAGs the typed rank plan instead reserves channels for default bottom-to-top links. Arbitrary obstacle routing and global crossing minimization are not provided. Explicit SceneLine/Curve/Polyline remain available. Spatial composition is validated before rendering; content-aware DAGs retain a compiler-derived typed plan for fitting the same geometry and event projection, without a second renderer or runtime.

Equivalent JSON uses `spec.layout: "dag"`, `nodes: [{"type":"block","id":"a","text":"A"}, {"type":"block","id":"b","text":"B"}, {"type":"connect","from":"a","to":"b"}]`. A manual layer is `{"type":"layer","nodes":[...]}`; `arrow_end`, `stroke_width` use snake_case. See `tests/fixtures/v65_layout` for native acceptance examples.

## v0.66 — collection-driven spatial groups and cell defaults

Prefer one repeated mixed subtree over parallel leaf repeats and index arithmetic:

```agent-ui
state bits=[1,0,1,1,0,1,0,1,1];
<Graphics centered={true} flow={false}>
  <SceneGroup each={bits} capacity={9} as="bit" columns={3} cellSize={[54,42]} gap={6}>
    <SceneBlock fill={bit==1 ? '#173a34' : '#20252d'}>{bit}</SceneBlock>
    <SceneCircle center={[44,9]} radius={3} fill={bit==1 ? '#58bf96' : '#586576'}/>
  </SceneGroup>
</Graphics>
```

- `SceneGroup each={arrayExpression} capacity={N}` evaluates one homogeneous array per enclosing group instance; numeric, text, boolean, record, and nested array items use the existing typed expression system. `capacity` is a literal integer 1–64. `repeat={N}` is a shorthand for literal numeric indices `0..N-1` and capacity N; do not combine it with `each` or an explicit capacity. Empty computed arrays are valid, excess elements cause a local error rather than clipping. `as="name"` (default `scene_item`) and `indexAs="i"` (default `scene_index`) are read-only bindings for the group's transform, visibility and descendants. The source expression is evaluated in the enclosing scope, before these names are bound. Use distinct names for nested groups and avoid collision with outer state, component locals/parameters, reserved expression/scene names.
- Optional regular grid: `columns={3} cellSize={[w,h]} gap={8}` (gap defaults to 8). Cell slots are row-major; explicit group translation is an additional per-item local transform. Direct `SceneBlock`, `SceneRect` and `SceneLabel` children with **both** `at` and `size` omitted occupy the cell; a direct `SceneCircle` with omitted `center` is centered in its cell (radius still explicit). Explicit geometry remains unchanged. This works for mixed motifs and nested groups, including static same-scope `SceneConnect` endpoints. A single untransformed root grid can omit Graphics width and height: the canvas reserves the declared capacity, with centered 12pt minimum margins. It will not shrink or reflow when filtered. For mixed free geometry or transformed root groups, specify canvas dimensions. Cell bounds are not clipping regions or text-aware measurements.
- JSON equivalent: `{"type":"group","each":{"var":"bits"},"capacity":9,"alias":"bit","index_alias":"scene_index","grid":{"columns":3,"cell":[54,42],"gap":6},"nodes":[...]}`. Flat `columns`/`cell_size`/`gap` and literal `repeat` are also accepted in JSON. Both frontends lower to the same AST.
- Unkeyed repeated group descendants are read-only graphics. Keyed descendants can use `selectable` and `onClick`/`on_click` as described in v0.67 below. No simulation or per-instance mutable state. Ordinary external controls can change the source array or other dependencies. Static IDs in repeated motifs identify authored leaves for same-scope connectors; keyed instances combine them with their full ancestor key path. Nested repeats multiply declared capacities against the existing 128 expanded shape/48 expanded label/50k scene computation limits and a 128 expanded group-instance budget. The authored group/depth limits remain. Links do not cross group boundaries. Use ordinary `For` and controls when per-row events or component-local state are required. See `tests/fixtures/v66_groups` for matrix, reactive partitions, nested decomposition, repeated connectors, and point grid examples.

### v0.67 — keyed interactive groups

```jsx
state bits=[1,0,1,1,0,1,0,0,1];
<Graphics centered={true} flow={false}>
  <SceneGroup each={bits} capacity={9} as="bit" indexAs="i" key={i} columns={3} cellSize={[56,44]}>
    <SceneBlock id="bit" fill={bit==1 ? '#173a34' : '#20252d'} onClick={()=>setBits(replace_at(bits,i,1-bit))}>{bit}</SceneBlock>
  </SceneGroup>
</Graphics>
```

For records use `key={item.id}`. Use indices only when positions are themselves the stable identities (e.g. fixed matrix cells), not when sorting or filtering arbitrary records. `key` is a typed expression evaluated in the local item scope, also accepted in JSON as an expression under `key`. It must be nonempty text at most 80 UTF-8 bytes, or an integral number within the safe integer range (the normal expression numeric bounds also apply). Duplicate keys reject the entire projection, including hidden siblings. Nested keys may repeat across different parent instances, but not within one sibling projection. Every repeated ancestor of an interactive shape must supply a key. The shape ID is still explicit; the combined opaque selection ID is stable across reorders. Use ordinary assignments for user-facing/business IDs. Existing ungrouped shape IDs and `shape_index` selection IDs are preserved. Native pointer-down records a target; pointer-up must hit the same target identity in the rendered and currently projected scene. Current state/derived expressions, lexical guards, geometry and row fields are resolved before an atomic batch commit. No values are assigned on pointer-down. Click assignments remain pure and may update typed arrays via `replace_at`, `map` etc.; collection-edit handlers, dynamic topology/anchors, keyboard focus per shape and mutable local scene-instance state remain unsupported. Simulation event semantics are unchanged. See `tests/fixtures/v67_keys`.


### v0.69 — automatic adaptive tile grids and cohesive layout

A dimensionless Graphics with one untransformed root repeated SceneGroup whose sole direct child is an implicit SceneBlock (no at/size or shape repeat) defaults to adaptive flow. This applies to both JSX and JSON, literal group repeat and computed each. For this template, omit columns and cellSize for a maximum of six columns and preferred 132×52pt cells with 8pt gap; either parameter may still be set independently. Explicit `flow={false}` preserves a fixed grid: specify its columns and cellSize for mathematical matrices, including matrices of single implicit blocks. Explicit canvas dimensions, DAGs, mixed/free geometry and transforms are not automatically reflowed. For other eligible regular root grids use `flow={true}` and explicit grid parameters; omit canvas dimensions. An explicit centered flag still controls alignment. Flow accepts one untransformed root repeated SceneGroup with columns, cellSize and optional gap; columns is the maximum columns, cell width is the preferred minimum. The renderer fits the actual count to its available width, wraps rows, and uses spare width up to twice the preferred width (at most 256pt unless the preferred width itself is larger), with the content-aware exception below. Empty arrays show a compact neutral message. Omit centered for ordinary card content: use it only for standalone symmetric diagrams. Ordinary static Graphics are transparent by default; `transparent={false}` explicitly restores a backdrop; timelines and simulations retain their previous backdrop defaults.

```jsx
state rows=[record({id:'a',label:'Alpha'}),record({id:'b',label:'Beta'})];
state picked='';
<Graphics>
  <SceneGroup each={rows} capacity={2} as="item" key={item.id}>
    <SceneBlock id="cell" tone="info" onClick={()=>setPicked(item.id)}>{item.label}</SceneBlock>
  </SceneGroup>
</Graphics>
```

The root grid's implicit block/rect/label frames fill their fitted cell. Implicit circle centers follow the cell; radius and explicitly authored geometry do not stretch. Read-only `scene_cell_width` and `scene_cell_height` are available in grid descendants; do not use them in instance keys. Nested grids keep their own regular geometry. Static connector anchors require explicit literal geometry when using flexible cells; no dynamic routing. Authored coordinate scenes and compound flow grids retain the 1024×600 bounds. Canonical implicit plain-text tiles can fit up to 1024×4096pt at runtime (v0.72), within the existing expanded shape/label/collection limits. They use the conversation scroll, not a nested scrollbar, and pack columns by width rather than forcing extra columns to satisfy a height limit. Multi-row text tile grids fill the available content width; sparse single rows retain compact track caps. Very narrow containers or compound grids can still scale. Capacity is a validation bound, not an upfront reservation; live projections outside their applicable canvas bounds produce a local error, not silent truncation. Clicks reproject the current data with the current fitted frame and reject changes in target identity, scene extent or physical viewport during a held gesture. See `tests/fixtures/v69_flow/benchmark.jsx` and `tests/ui_gallery_v69.py`.


### v0.70 — content-aware sizing by default

The same implicit single-block flow template needs no new property for text sizing. Rune measures the actual projected plain-text labels with the same font size, weight, line height and wrap policy as the renderer. The preferred track width grows toward intrinsic text width, bounded by the previous preferred track cap; spare space can widen tracks further for long labels (up to 512pt unless the authored preferred width is already larger). Rows independently grow from their preferred height, and long words can break at glyph boundaries rather than being clipped. Treat `cellSize` as preferred width/height in this flow mode. The same row geometry is used for painting and current-event hit validation. Reactive text or available width changes cause reflow without manual coordinates. Fixed geometry, compound scenes, math labels, and labels referencing cell width or height are not intrinsically measured. Canonical text tiles have the fitted-height exception described above; excessively tall/wide projections still show a recoverable local diagnostic. Use `flow={false}` with explicit dimensions for fixed matrices. See the 16-line inspection fixture in `tests/fixtures/v70_intrinsic/inspection.jsx` (illustrative data, not verified project results).

## v0.72 — bounded dense tile flow and event budgets
Plain-text implicit single-block flow templates have a 4096pt fitted height cap, not a new authored canvas size or a larger shape/label quota. Multi-row grids use all available track width. The ordinary chat scroll reaches lower tiles; fixed and compound geometry remain bounded to 600pt. A shape click evaluates only the selected handler. The aggregate handler work is capped at 50,000 independently of the 50,000 scene rendering work limit; handler evaluation is not multiplied by capacity. Existing individual expression and transaction checks apply. No new syntax. See `tests/fixtures/v72_audit/checklist.jsx` and `tests/ui_gallery_v72.py`.

### v0.73: collection transactions from a graphic target

Use the same bounded state/collection transaction as a Button. A SceneBlock/SceneShape `onClick={()=>{setChosen(item.id);update(audit,item.id,{status:'Reviewed'});}}` evaluates assignments and edits in the fresh hit target's lexical scope, then commits them together. A single `update`, `insert`, `remove`, `move` or `clear` is valid too. JSON retains the old assignment-map form, and accepts `on_click:{"kind":"transaction","values":{},"edits":[{"dataset":"audit","edit":{"op":"remove","id":{"var":"item_id"}}}]}`. All existing stable-key, current-hit, type, 8-operation and 50,000-work limits apply to the whole handler; a missing row or invalid collection edit rolls back the entire event, including selection. Scene-local simulations still accept only assignments to simulation state. No host action or message submission is allowed from a graphic handler. Since v0.74, a named dataset can be read directly as an immutable typed array of records with canonical `id` and schema fields. Use `each={audit}` or a filtered/sorted derived projection, and edit the original collection in the handler. See `tests/fixtures/v74_dataset/unified.jsx`.


## Scoped graphics in ordinary layout (v0.75)
Use the same `Graphics` inside a keyed layout `For`, including inside a component instance. Geometry, labels and click expressions see the current row, document state and component locals. A click may atomically update the current dataset row, component state and global state. Row keys survive reorder and filtering; stale removed targets are rejected. The ordinary repeat render budget still accounts for every scene instance. Simulations and timelines remain disallowed inside layout repeats. See `tests/fixtures/v75_scoped/review.jsx`.


## v0.77 — keyboard targets and accessible graphics

No new JSX or JSON syntax is required. Ordinary interactive Graphics (including timed scenes, excluding simulation-local game events) exposes one native tab stop per scene: arrow keys cycle visible, painted interactive shapes in authored order, Home/End jump, Enter/Space activate once per non-repeat key press, Tab moves out. A gold outline distinguishes keyboard focus from DSL selection. Mouse hit testing remains geometric and topmost-first. Target identity includes the current keyed group instance and repeated leaf index. If the current target disappears, Enter/Space do not retarget another shape; choose a current target with the arrows. Focus is transient UI state, not persisted in visual data.

Rune AccessKit custom actions expose individual visible interactive shapes, with names derived from the resolved plain-text SceneBlock label when available, otherwise the shape instance ID. This is native custom-action accessibility, not a separate tab stop or independent accessible child per shape. Each action goes through the same fresh lexical scope and transaction validation as mouse activation. Use explicit stable IDs and keys as before. No arbitrary callbacks, host actions or extra permissions are introduced.

For dense content-aware DAGs, prefer dimensionless `layout="dag"` when geometry should remain readable: the canvas is fitted as before but horizontally/vertically scrollable at native font size rather than shrunk to fit the chat. Maximum fitted height remains 600pt; oversize authoring still diagnoses. Explicit/fixed diagrams and simulations retain existing layout/input. See `tests/fixtures/v77_keyboard/dense.jsx`.
