# Agent Chat — rich_ui

## Presentation protocol — v0.56
Use Markdown, GFM tables, fenced code and LaTeX: `$...$` inline, `$$...$$` display, or fenced `math` / `latex`. No HTML/JS/JAX execution. Mathematical layout is RaTeX, with native Rune rendering. mhchem is not enabled. Invalid math shows source.

## JSX language (preferred, v0.56)

```agent-ui
state count = 2;
state total = 0;
state show = true;
derive squared = count * count;

<Card title="Experiment">
  <Text tone="heading">Count: {count} · squared: {squared}</Text>
  <Slider bind={count} label="Count" min={0} max={10}
          onChange={(next, previous) => setTotal(total + next - previous)}/>
  <Button onClick={() => setCount(count + 1)} disabled={count >= 10}>Increment</Button>
  <Checkbox bind={show} label="Show details"/>
  {show ? <Text>Delta: {total}</Text> : <Text tone="muted">Hidden</Text>}
</Card>
```

The language is an independently designed, bounded declarative JSX-style language, **not an execution environment for JavaScript**. It and JSON are distinct frontends of a shared authoring IR and typed compiler; neither input format invokes the other. The root may be a component or one built-in view; declarations automatically create the document scope. Use `ui;` before a root when you want modern expression children without declarations. The earlier `<Document ...>` notation remains accepted. Attribute names accept camelCase or existing snake_case; object keys inside structured properties are still the documented component fields. For example, a direct layout attribute may be `minColumnWidth`, but inside a `For style={{...}}` object use `min_column_width`. Single and double quotes work, including Unicode escapes.

- `state name = literal;`: mutable number, string, boolean, homogeneous array or structural record (see typed values below). `derive name = expression;`: read-only expression, dependency-ordered. No arbitrary functions, JS execution, imports, timers or access to the host. Existing pure arithmetic, comparison, boolean, ternary and math functions remain available. Boolean operators in scalar expressions remain eager. `concat(a,b,... )` joins 2–16 display values (8192 UTF-8 bytes maximum); JSON uses `{"op":"concat","args":[...]}`. Prefer this over nested binary concatenations. `Text` supports expressions within text bodies in modern mode, e.g. `Size: {count * 2}`; alternatively `<Text value={count * 2}/>` in any tag document. In JSON use `{"type":"computed_text","value":...}`. Old `{{name}}` string interpolation is retained for legacy text bodies and literal attributes; do not mix it with expression children in one text node. Use quoted `text` for literal braces or exact text.
- `bind={count}` binds a writable control (`Slider`, `Checkbox`, `Switch`, `Select`, `Radio`, `Input`, `Disclosure`, etc. as appropriate). `onClick={() => setCount(count + 1)}` or `set(count, count+1)` performs a local assignment. Setter shorthand lowercases only the first character; use `set(show_all, value)` for snake_case, not `setShowAll`. Multiple `set...` calls in a braced handler are an **atomic batch** evaluated against the same pre-event values, not sequential JS statements. `reset()` resets the entire block. Button text bodies are allowed. `onChange={(next, previous) => ...}` (or `next => ...`) exposes typed new/previous values on Slider, Checkbox, Switch, Select, Radio, Input, Tabs, Carousel and Disclosure. Bound state is assigned automatically; do not set it again in the callback. Input publishes committed text changes, not IME preedit; edits are limited to 1024 UTF-8 bytes. Programmatic assignments and repeated selections of the same value do not synthesize change callbacks. Event names and component props are read-only; target names are checked by the common semantic compiler.
- Conditional child expressions: `{condition && <View/>}` or `{condition ? <View/> : <View/>}`; both branches are statically checked. Only one view per branch; use a container for multiple children. `<If when={condition}>...</If>` also works. No arbitrary function calls in child position.
- `collection runs = [{id:'A',values:{score:2}}];` declares a static dataset. For a mutable dataset declare `collection runs = {schema:{score:'number'},capacity:4,rows:[{id:'A',values:{score:2}}]};`. `<For each={runs} as="run"><Text>{run.id}: {run.score}</Text></For>` uses stable row IDs and lexical aliases. `as="item"` selects the unnamed row scope (`item.score`). Existing `Repeat`/`filter` work. `onClick={() => remove(runs, run.id)}`, `insert(runs, 'B', {score:3})`, `update(runs, run.id, {score:run.score+1})`, `move(runs,run.id[,before])`, `clear(runs)` are local collection actions. A braced Button click may mix assignments and multiple collection edits atomically; see the v0.58 transaction rules below.
- `component Name(prop1, prop2) { state ...; derive ...; <View>...</View> }` declares a reusable template before use. `<Name key="stable" prop1="value" prop2={expression}/>` instantiates it; no explicit `args` object. Inside the declaration bare local state/derived names and props resolve lexically. Explicit `local.name`, `param.name`, `global.name` remain available. `setName` targets the local state when declared; `set(global.name, value)` explicitly targets document state. Derived forward references are checked for cycles. Parameters are read-only. Direct tags require the declaration before use and a stable literal key; props must fit the receiving component fields. Dynamic props currently work in expression fields; literal-only fields still require a literal of the right type. Components are template definitions, not arbitrary functions; recursive definitions are rejected. Existing `Define`/`Component` are compatible. A component may receive ordinary child tags and named fills, as described below.

```agent-ui
collection runs = {schema:{score:'number'},capacity:4,rows:[{id:'A',values:{score:2}},{id:'B',values:{score:5}}]};
component Run() {
  state count = 0;
  derive result = run.score + count;
  <Card>
    <Text>{run.id}: {result}</Text>
    <Button onClick={() => setCount(count + 1)}>Increment</Button>
  </Card>
}
<For each={runs} as="run">
  <Run key="cell"/>
</For>
```

### Composition with child slots (v0.48)

```agent-ui
state count = 0;
component Panel(title) {
  <Card title={title}>
    <Row><Slot name="header"/></Row>
    <Slot/>
  </Card>
}
<Panel key="panel" title="Experiment">
  <Fill name="header">
    <Text>Current count: {count}</Text>
    <Button onClick={() => setCount(count + 1)}>Add</Button>
  </Fill>
  <Progress label="Count" value={count} max={10}/>
</Panel>
```

- Ordinary child tags fill `<Slot/>`; a direct `<Fill name="header">...</Fill>` fills `<Slot name="header"/>`. Missing optional slots contribute no nodes. Each slot is rendered at most once and content for undeclared slots is rejected. Named fills are not rendered on their own. At most eight slots per component; names are identifiers up to 16 characters.
- Children retain their **call-site** lexical state, props, row bindings and event targets. Inserting a slot splices its child nodes directly into the surrounding list (no additional Row/Column). Forwarding a slot to another component and explicitly nested instances of the same component are supported. Recursive template definitions remain invalid. A slot may be used within a repeat if the call site is already in that same repeat ancestry; moving its children across a new repeat boundary is deliberately rejected rather than implicitly duplicating or capturing state. Component keys must remain unique within the compiled instance path.
- JSON authoring uses `{"type":"slot"}` / `{"type":"slot","name":"header"}` in definitions and a `children` array on `{"type":"component","name":"Panel","id":"panel",...}`. Named content in that array uses `{"type":"fill","name":"header","children":[...]}`. Both frontends expand the same source representation. Slots and fills do not exist in the typed runtime AST, add no renderer or events, and obey existing ownership and complexity checks. See `tests/fixtures/v48_slots.jsx`.

Local values stay in the GUI. Only existing explicit user-triggered send/form/choice actions may publish a message. The old action-record syntax remains available for supported operations not yet covered by shorthand. Both formats enforce the same validation, ownership and normalized resource budgets. No general JS/JSX interoperability, array methods, arbitrary object property access, spread, dynamic component types, arbitrary host calls or async callbacks. Examples in `tests/fixtures/v47_events.jsx` and `v47_nested.jsx` are executable; the nested fixture compiles to exactly the same typed Node as `v46_nested.json`.

## JSON format and common component reference

For native interactive UI use a top-level fenced `agent-ui` document. Prefer the JSX language below; JSON remains an equal alternative. In the JSON format every node has `type`. State is optional at a document root. State values are numbers, booleans, strings, homogeneous arrays or structural records, and are local to each message/block, with changed values saved in the desktop SQLite database. References use `{"var":"name"}`. Expressions use `{"op":"mul","args":[{"var":"x"},2]}`. Operators: add, sub, mul, div, pow, min, max, abs, sqrt, sin, cos, log (natural), exp, eq, lt, le, gt, ge, and, or, not, concat. Unary operators take one argument, others two. `{{name}}` interpolates a state variable in supported display strings and send previews. Expressions are pure; no arbitrary code, filesystem, network or background tasks. Only an explicit user click on a `send` button, form submit or choice submit sends an ordinary user message to the current agent. Choice submission sends structured JSON rather than a free-text preview. All other interaction stays in the GUI.

```agent-ui
{"type":"document","state":{"n":4,"details":true,"mode":"Exact"},"children":[{"type":"card","title":"Local experiment","children":[{"type":"slider","var":"n","label":"Size","min":1,"max":16,"step":1},{"type":"row","children":[{"type":"value","label":"N","value":{"var":"n"}},{"type":"value","label":"N²","value":{"op":"pow","args":[{"var":"n"},2]}}]},{"type":"checkbox","var":"details","label":"Show details"},{"type":"if","condition":{"var":"details"},"then":[{"type":"text","text":"Selected size: {{n}}","tone":"muted"}]},{"type":"select","var":"mode","label":"Mode","options":["Exact","Fast"]},{"type":"button","label":"Apply","action":{"kind":"send","message":"Use size {{n}}, mode {{mode}}."}}]}]}
```

### Node reference
- `document`: `state` object, `children`; only at root. `column` / `row`: `children`, optional `gap`. `grid`: `columns` (1–4), `children`. `card`: optional `title`, `children`. `divider`: no other fields.
- `text`: `text`, optional `tone` (heading, muted, accent, success, warning). `markdown`: `text`. `math`: `tex` (raw TeX without delimiters).
- `value`: `label`, `value` expression, optional `unit`. `metrics`: `items` of `{label,value,unit?}`. `bars`: `title`, `items` of `{label,value}` (signed values). `line_chart`: `title`, `labels`, `series` of `{name,values}` where `values` is a numeric-vector expression (including the original array of numeric expressions); optional `height` (80–360). `table`: `columns`, `rows` of expression cells. `progress`: `label`,`value`, optional `max` (default 1).
- `slider`: `var`,`label`,`min`,`max`, optional `step` (default 1). `checkbox`: `var`,`label`. `select`: `var`,`label`,`options` (1–6 static strings/records, or a typed record-array expression; see v0.61). `input`: `var`,`label`, optional `placeholder`. `button`: `label`,`action` with `kind` = `set` (`var`,`value`), `reset` (no additional fields), or `send` (`message`). `if`: `condition` (boolean expression), `then` children, optional `otherwise` children.
- `scene`: `width`, `height`, `marks`. Marks: `{"kind":"line","from":[0,0],"to":[100,40],"width":2,"color":"#a6c3e8"}`, `rect` (`at`,`size`,`color?`), `circle` (`center`,`radius`,`color?`), `polyline` (`points`,`width?`,`color?`). Coordinates may be expressions; scene coordinates use top-left origin and units relative to width and height.

Caps: 32 KiB JSON per block (standalone diff reviews may use the existing 64 KiB message budget), 128 UI nodes, 12 layout nesting levels, 32 variables, 64 chart labels, 6 line series, 32 bars, 8 table columns and 40 rows, 128 marks. Invalid blocks show diagnostic and source. No automatic remote image fetch or filesystem reads. Explicitly clicked text links may open an HTTP(S) URL or reveal an absolute local path. Inline image data is supported. Old `metrics`, `bars`, and `table` blocks remain valid. Do not send credentials or secrets as state.

### Native composition and forms (v4)
- `section`: `title`, optional `description`, `children`. Unboxed section heading and content.
- `tabs`: `var` (string state), `tabs` list (1–6) of `{label,value,children}`. Unique stable values; only selected tab renders. Values remain in the block state on tab changes.
- `disclosure`: `var` (boolean state), `title`, `children`. Closed contents do not render.
- `radio`: `var` (string state), `label`, `options` (1–8 static strings/records, or a typed record-array expression; see v0.61).
- `switch`: `var` (boolean state), `label`, optional `description`.
- `form`: `title`, `submit_label`, `fields` (1–16 unique entries `{var,required?,min?,max?}`), `children`. Field names refer to visible state or derived values. `required` means nonblank string / true boolean, numeric values must be finite; `min` and `max` are inclusive numeric bounds. Submit disabled until valid; explicit button click sends a user message `Form submission:\n{"form":"...","values":{...}}` with only listed fields, not all state. Each declared field is evaluated independently; the preview shows exact available values and field-specific errors even when the form is invalid. UI fields may be composed from slider/radio/input/switch/etc. No automatic submission or hidden host actions.
- `donut`: `title`, `items` (1–8 `{label,value}`), nonnegative numeric values with positive total. Legend includes values and proportions.
- `parametric`: `title`, `domain:[t_min,t_max]`, `series` (1–5 `{name,x,y,color?}`), optional `x_label`,`y_label`,`height` (120–360). `t` sampled at 241 points, separate numeric axes auto-scale; invalid samples create gaps. Axes scale independently (not equal-aspect geometry). Same computation budget as plots.
- Additional expression ops: round, floor, ceil, tan (unary), atan2(y,x) (binary), if(condition,then,otherwise) (ternary; only selected branch evaluates).

Example form:
```agent-ui
{"type":"document","state":{"mode":"exact","budget":4,"confirm":false},"children":[{"type":"form","title":"Experiment setup","submit_label":"Send settings","fields":[{"var":"mode"},{"var":"budget","min":1,"max":16},{"var":"confirm","required":true}],"children":[{"type":"radio","var":"mode","label":"Method","options":[{"label":"Exact","value":"exact","description":"Deterministic"},{"label":"Approximate","value":"approx"}]},{"type":"slider","var":"budget","label":"Budget · {{budget}}","min":1,"max":16},{"type":"switch","var":"confirm","label":"Confirm selected settings"}]}]}
```

### Data-driven composition (v6)
A document can declare `derived` (map of name to expression, max 32) and `datasets` (map of name to arrays of `{id,values}`). Derived values are read-only and recomputed in dependency order after each user interaction. Unknown references and cycles reject the block; a runtime error is displayed without hiding the controls. State and derived names cannot overlap. `item_` is reserved for row scope; derived names cannot be `x`, `y`, `t`. All state mutations target declared `state`, not derived variables. No script execution or automatic actions.

- `data_table`: `dataset`, `columns` (1–8 `{field,label,unit?}`), optional `query`, `sort`, `selection` (names of distinct text state variables). Query filters displayed field values case-insensitively. Header click cycles ascending, descending, original order. Numeric columns sort numerically. Sort state uses `field:asc`, `field:desc`, or empty string; selection stores stable row ID, not array index. Selection may remain when the row is filtered out. State is local, not sent automatically.
- `repeat`: `dataset`, optional `filter` boolean expression, `children`. For each row, read `item_id` and `item_<field>` in expressions and string interpolation; row fields are read-only. Document state is shared; state declared by a reusable component inside repeat belongs to the stable row/component instance. Use `filter` equal to selected ID to show a detail view. Max 12 rows per repeat, up to three nested levels with noncolliding aliases and the weighted expansion limit; since v0.76, nested data tables charge the weighted expansion limit for their full declared row capacity × column count. An empty result displays a placeholder.
- `button` action `batch`: `values` object mapping writable variables to expressions. All RHS expressions evaluate against the same snapshot; any invalid assignment rejects the batch. Updates apply together on click. Example `{"kind":"batch","values":{"a":{"var":"b"},"b":{"var":"a"}}}` swaps a and b.
- `waterfall`: `title`, `items` (1–12 `{label,value}` signed numeric deltas), optional `unit`. Cumulative contributions start at zero and end with an automatically calculated total; positive/negative steps have different colors. Expressions can use derived state or row data in a repeat.
- `badge`: `text`, optional `tone` (neutral, info, success, warning, danger). `callout`: `title`, `children`, optional same `tone`. Presentation only; these are not trusted application status or approval indicators. Prefer restrained use.

Dataset constraints: 6 datasets, 80 rows each, 160 total rows, 12 fields per row, same schema and value types across rows, unique nonempty IDs, `id` reserved as row identity. Expanded UI maximum 256 nodes. Other limits unchanged. Local interactive state is persisted in the existing message/block snapshot.

Example linked table and selected detail:
```agent-ui
{"type":"document","state":{"query":"","sort":"","selected":"a","scale":2},"derived":{"budget":{"op":"mul","args":[{"var":"scale"},10]}},"datasets":{"runs":[{"id":"a","values":{"name":"Baseline","ms":12}},{"id":"b","values":{"name":"Candidate","ms":5}}]},"children":[{"type":"input","var":"query","label":"Search"},{"type":"data_table","dataset":"runs","columns":[{"field":"name","label":"Run"},{"field":"ms","label":"Latency","unit":" ms"}],"query":"query","sort":"sort","selection":"selected"},{"type":"repeat","dataset":"runs","filter":{"op":"eq","args":[{"var":"item_id"},{"var":"selected"}]},"children":[{"type":"text","text":"Selected: {{item_name}}","tone":"heading"},{"type":"value","label":"Latency","value":{"var":"item_ms"},"unit":" ms"},{"type":"button","label":"Inspect","action":{"kind":"send","message":"Inspect {{item_id}}."}}]},{"type":"slider","var":"scale","label":"Scale","min":1,"max":5},{"type":"value","label":"Budget","value":{"var":"budget"}}]}
```


## v0.8 — choice cards and local knowledge checks

Use `choice_cards` for a decision, not a series of independent action buttons. The entire card is selectable. Each option has `id` (stable ASCII letters/digits/underscore/hyphen, 1–64 chars), `title`, optional `description`, optional `image` (bounded embedded PNG/JPEG/WebP data URL, no HTTP or file URL), optional `disabled` (default false). Two to eight options per group, unique IDs. `layout` is `list` (default) or `grid` (two columns). Use matching image sizes across a grid. The spec has `id`, `title`, optional `description`, `binding`, `options` and optional `submit_label`. The `id` identifies the requested decision in the response. For single selection, bind a writable string variable; the initial value is empty or an enabled option ID. For multiple selection, bind each option ID to a distinct writable boolean variable and set `min` (default 1) and `max`. The renderer prevents adding choices beyond `max`; submission is disabled unless the count is within bounds. Disabled options cannot be selected. These ordinary state variables are available to conditions, derived expressions, charts and other controls. These components cannot be nested in `repeat`.

```agent-ui
{"type":"document","state":{"method":""},"children":[{"type":"choice_cards","spec":{"id":"method","title":"Choose an implementation","description":"Select one approach.","layout":"grid","binding":{"mode":"single","var":"method"},"options":[{"id":"exact","title":"Exact","description":"Preserve all invariants."},{"id":"approx","title":"Approximate","description":"Explore a bounded estimate."}],"submit_label":"Send choice"}},{"type":"text","text":"Selected: {{method}}","tone":"muted"}]}
```

```agent-ui
{"type":"document","state":{"latency":false,"memory":false,"allocations":false},"children":[{"type":"choice_cards","spec":{"id":"metrics","title":"Which metrics?","binding":{"mode":"multiple","vars":{"time":"latency","rss":"memory","alloc":"allocations"},"min":1,"max":2},"options":[{"id":"time","title":"Latency"},{"id":"rss","title":"Memory"},{"id":"alloc","title":"Allocations"}],"submit_label":"Send metrics"}}]}
```

On an explicit submit, the current chat receives an ordinary user message containing compact JSON: `{"kind":"choice_response","choice_id":"metrics","selected":["time","rss"]}`. `selected` is always an array of option IDs in the authored option order, even for single selection. A selection does not send anything by itself. Without `submit_label`, the component is purely local. The user bubble shows a readable summary; storage and MCP retain the exact JSON. A choice response is not proof of identity, authorization, or consent to a privileged operation. Acknowledgement and latest-only message semantics are unchanged.

`quiz` accepts a `spec` with `title` and 1–12 `questions`. Each question has a unique `id`, Markdown `prompt`, 2–8 `options` with the same card schema (no disabled options), `correct` (array of correct option IDs), optional `multiple` (default false) and optional Markdown `explanation`. A single-select question has exactly one correct ID. A multi-select question requires exact set equality. Navigation and scoring are local; check answers is available only after every question has an answer. After checking, answers are locked until retry, correct choices are highlighted, and explanations are displayed. No MCP message is emitted. Answers are in the document received by the client, not secret exam answers. Quiz state is per message/block/component path, locally persisted, with reset and cache lifecycle matching other visual state.

```agent-ui
{"type":"quiz","spec":{"title":"Rust check","questions":[{"id":"q1","prompt":"What does **RAII** tie resources to?","options":[{"id":"scope","title":"Object lifetime"},{"id":"time","title":"Wall-clock time"}],"correct":["scope"],"explanation":"The resource is released when its owner is destroyed."},{"id":"q2","prompt":"Which describe a mutex guard?","multiple":true,"options":[{"id":"exclusive","title":"Exclusive access"},{"id":"drop","title":"Unlock on drop"},{"id":"free","title":"Always lock-free"}],"correct":["exclusive","drop"],"explanation":"A guard enforces ownership of the lock and releases it on drop."}]}}
```

All prior presentation nodes and MCP tools remain supported. These new nodes obey the existing 32 KiB block limit, 64 KiB message limit, bounded raster decoding and no-network/no-execution contract.

## v0.12 — code, rich text and local simulation

Ordinary Markdown fenced code (`rust`, `python`, `json`, etc.) uses Rune's builtin syntax highlighter. Each standard code block has a language header, line count and exact source copy button. Inline backticks use a monospace style. No code is executed.

For colored text inside `agent-ui`, use `text` with `tone` (muted, info/blue, success/green, danger/red, warning/yellow, signed). `rich_text` has `runs: [{text, tone?, bold?, mono?}]` (max 64 runs). Runs interpolate declared variables and wrap in a single selectable text flow. `value`, each `metrics.items` entry and each `data_table.columns` entry accept optional `tone`. `table` accepts optional `tones` array of one tone or null per column. `signed` colors positive numbers green, negative red, zero neutral; it does not infer whether an increase is desirable. Units may be specified separately. Example:

```agent-ui
{"type":"rich_text","runs":[{"text":"Throughput "},{"text":"+10%","tone":"success","bold":true},{"text":" · latency "},{"text":"-10%","tone":"danger"}]}
```

A `graphics.spec.simulation` is an alternative to `timeline` (never both). It defines a bounded deterministic state machine; not a script, network or filesystem engine. `initial` holds up to 16 local typed variables named `sim_*` (not `sim_dt` or `sim_tick`). `step` maps state names to expressions evaluated against the pre-step snapshot. `rules` (up to 12) are ordered `{when, set}` transitions evaluated on the post-step state, each map is atomic. `stop_when` is an optional boolean condition. `controls` (up to 8) are `{label,set}` button transitions. Existing shapes' `on_click` can update simulation state only, and hit-testing uses the displayed geometry. No document selection in simulation mode. `hud` contains up to 6 interpolated text lines. `sim_dt=1/30`, `sim_tick` is the integer step count. Start/Pause/Restart are local; a run is bounded to 18,000 steps, 4 catch-up steps per tick, four concurrent scenes per app and a bounded expression cost. A hidden scene pauses. Simulation state is ephemeral, not persisted in chat history. No arbitrary callbacks, code, automatic MCP calls or external effects.

Message signing now lasts 3600 seconds from the signed request issuance, not from the last message. The initial Windows Hello challenge remains 120 seconds. `get_owner_message_signing_grant` also reports `expires_at` (null if inactive). The independent verifier must enforce its own trust and lifetime policy; update older verifiers with the new reference implementation before accepting a longer lease. Signatures attest origin only. Explicit action approval and platform requirements remain unchanged.

## v0.14 — practical code reports, navigation and admission

Use ordinary Markdown links `[documentation](https://example.com/docs)`. Bare absolute local paths are linked where recognizable. For paths containing spaces or Markdown punctuation, use inline code, e.g. `D:\My Project\src\main.rs`, or an explicit link `[main.rs](file:///D:/My%20Project/src/main.rs)`. Clicking a local file reveals it in the system file manager; it does not execute or open the file as a program. Relative paths lack a known workspace and are not navigable. Network/UNC and device paths are unsupported. Clicking is a user action, not an agent capability.

Group consecutive fenced code blocks into a compact file stack by providing each filename in the fence info string. Named files start collapsed and can independently expand or copy. No content is written to disk by a code block. For example:

````markdown
```rust file="src/main.rs"
fn main() { println!("hello"); }
```

```toml file="Cargo.toml"
[package]
name = "demo"
```
````

Call `validate_message` before `send_message` when composing a complex interactive report. Pass the entire intended Markdown, including top-level `agent-ui` fences. The same compiler runs at admission and in the desktop. It checks JSON/schema/limits, lexical scope, reference types, operations and assignments; errors include the fence line and relevant node path. This is static validation, not a proof of all possible runtime values or successful rendering. `send_message` with an invalid visual block fails without creating a message; fix the diagnostics and retry. Explicit `force:true` permits sending the message with visible diagnostic/source blocks; it does not bypass authentication, size limits or authorization. Ordinary Markdown/code is not executable.

The attachment icon is at the left of the composer; the signature status icon is at the right and its tooltip shows the remaining signing lease. Authorship is separate from approval.

## v0.26 — image comparison

Use `send_image` twice and retain the actual returned message IDs. The two existing messages must contain immutable image attachments in the same authenticated chat. Do not invent IDs, use local paths in the comparison block, or use URLs. Example (replace the IDs with the actual results):

```agent-ui
{"type":"image_comparison","spec":{"before_message_id":123,"after_message_id":124,"before_label":"Before","after_label":"After"}}
```

The block must be standalone. IDs are distinct positive signed 64-bit integers; labels are optional (defaults Before/After), at most 160 UTF-8 bytes. Up to four comparison blocks per message. `validate_message` checks references; `send_message` and `send_image` captions recheck ownership and existence before admission, even with `force=true`. Validation does not decode image pixels. No new attachment-reading API. The user opens a native Side by side or Wipe viewer, with synchronized normalized pan and zoom, draggable divider and reset. One pair is open locally at a time. Images of different shapes preserve aspect ratio, so this is not an automatic registration or pixel-diff algorithm. No agent callback is triggered by camera controls.



For icon names and scientific layout use scientific; for file trees, diffs and benchmarks use diff_review.


## Reactive collections (v0.42)

Existing `datasets: {name: [{id,values},...]}` stays read-only. For a mutable collection use `datasets: {name: {schema: {field: "number"|"text"|"boolean"|"number_vector"}, capacity: N, rows: [...]}}`. `rows` may be omitted or empty; the schema remains valid even when empty. Rows have unique stable IDs, up to 80 bytes, with `id` reserved outside `values`. Fields are strictly typed, including recursive structural type descriptors described below. `repeat` and `data_table` share current rows; a repeat can use optional `style` with the same layout properties as `box`. Stateless and stateful component templates may be instantiated inside a repeat; nested repeats use distinct aliases (see v0.46 below). Row variables `item_id` and `item_<field>` are read-only.

A button action `{"kind":"edit_collection","dataset":"runs","edit":{"op":"update","id":{"var":"item_id"},"values":{"score":{"op":"add","args":[{"var":"item_score"},1]}}}}` changes just one row. Other edits: `insert` (ID expression, complete field map; append), `remove` (ID expression), `move` (ID expression and optional `before` ID expression; omit to move to end), `clear` (no arguments). Operations are local, validated, atomic at collection level and cannot send messages or perform IO. Invalid runtime edits are disabled or rejected; duplicate IDs, type mismatches and capacity overflow never silently change rows. Existing `reset` resets collections too. Changes persist in the existing message/block visual-state record. Limits: 6 datasets, capacity up to 80, 160 total declared rows, repeat capacity up to 12, 256 expanded layout nodes; collection override bytes per message up to 16 KiB, within the existing visual state budget. No arbitrary JS, loops or unbounded arrays.

## Composable containers (v0.43)

- `{"type":"carousel","var":"page","slides":[{"label":"Summary","value":"summary","children":[{"type":"text","text":"Summary"}]},{"label":"Detail","value":"detail","children":[{"type":"value","label":"Score","value":{"var":"score"}}]}]}`. Declare writable text state `page` (initial value must name a slide) and numeric `score` in the document. One to six unique slides. Only selected page mounts; state remains message-scoped.
- `{"type":"popover","label":"Configure","placement":"bottom_start","children":[{"type":"slider","var":"score","label":"Score","min":0,"max":10}]}`. Opens on explicit press. Children are ordinary existing UI nodes with shared document state. Closes via Escape/outside press; open state is transient (not a saved document variable). Single overlay, nested popovers rejected. Placement values: `bottom_start`, `bottom_end`, `top_start`, `top_end`, `left`, `right`.
- `{"type":"tooltip","text":"{{score}} points","children":[{"type":"badge","text":"Score"}]}`. Native text tooltip on hover/focus (where focusable), supports interpolation. Not a rich hover-card.
- `{"type":"disclosure","var":"expanded","title":"Observations","indent":true,"children":[{"type":"text","text":"Detail"}]}`. Declare boolean `expanded`. Nest disclosures with distinct writable boolean bindings for arbitrary trees; this is a composable outline, not the virtualized FileTree.

All hidden children still undergo static validation and complexity checks. None of these containers sends anything to the agent unless an explicitly pressed existing send/form action does so.


### Scoped component state and typed control events (v0.44)
A reusable component with `state` may be instantiated inside `repeat` using the existing `component` node and explicit `id`. Its `{"local":"count"}` expression, `{"local_name":"enabled"}` binding and `{{local.count}}` interpolation refer to the current instance. Document state remains shared. Instance identity is scoped to the message/block, complete stable dataset/row ancestry and component path. Reorder and filtering preserve values, even when hidden; remove/clear discard the removed rows' state. Reinserting an ID starts from defaults. Static components retain their existing storage convention. Ordinary visual snapshots persist scoped overrides. A reset still resets the entire block. Local state supports up to 8 validated typed defaults per scope, 64 expanded local cells per block, within existing node and message-state budgets. Nested repeats and per-instance derived declarations are supported as described in v0.46 below.

Slider, checkbox, switch, select, radio, input, tabs, carousel and disclosure accept an optional `on_change` object mapping writable variable names to expressions. In a component use `"local.count"` as the assignment key for a local. `event_value` and `event_previous` are typed to the control binding and available only in the event expression. The automatic binding is not assigned again by the handler. Example: a checkbox with `"var":{"local_name":"enabled"}` and `"on_change":{"local.count":{"op":"add","args":[{"local":"count"},1]}}`. The complete assignment set is evaluated against current pre-event state, current lexical row values and document/local derived values; publish the binding and assignments together or reject the update. At most 16 additional assignments/edits, no IO, arbitrary code or implicit send. The explicit transaction form below supports collection operations as well. Input supports scoped persistence and the same atomic change events. Event payload names are reserved. See the executable fixture `tests/scoped_runtime_v44.py` for shared document counters and per-row controls.

### Legacy tag notation (v0.45 compatibility)

The same top-level `agent-ui` fence accepts a single tag tree as an alternative to JSON. This is Agent Chat's own bounded markup, not JavaScript/JSX execution. The first non-whitespace character `<` selects the tag parser; JSON remains unchanged. PascalCase tag names lower to existing snake_case `type` names. This section describes legacy attribute spelling; modern JSX also accepts camelCase attributes and dedicated declarations/handlers. Double-quoted strings use JSON escapes; `{...}` wraps a pure expression, scalar literal, array or object. Use quoted strings for labels, enum values and writable variable names; unquoted names in expressions refer to state/derived/row values. Objects inside attributes use a second pair of braces, e.g. `state={{n:4}}`. All existing JSON property structures (including graphics `spec`) can be represented as object/array literals. Do not mix markup with raw JS. Legacy examples use action records. Modern JSX supports the bounded callbacks documented above; no spreading, imports, arbitrary calls, eval or implicit side effects.

```agent-ui
<Document state={{n:4,details:true}} derived={{square:n*n}}>
  <Card title="Local experiment">
    <Slider var="n" label="Size" min={1} max={16}/>
    <Row>
      <Value label="N" value={n}/>
      <Value label="Squared" value={square}/>
    </Row>
    <Checkbox var="details" label="Show details"/>
    <If condition={details}>
      <Text tone="muted">Selected size: {{n}}</Text>
    </If>
    <Button label="Reset size" action={{kind:"set",var:"n",value:4}}/>
  </Card>
</Document>
```

- Child tags lower to `children`. `Text`, `Markdown`, `Math` can have literal trimmed text bodies (mapped to `text` or `tex`) instead of that attribute. Use a quoted attribute for exact whitespace or a literal `<`. Existing `{{name}}` string interpolation is unchanged; body text is not an expression.
- Operators: `+ - * / **`, `== != < <= > >=`, `&& || !`, ternary `condition ? yes : no`, parentheses, existing named expression functions. `+` is numeric, `concat` concatenates strings. `&&`/`||` use the existing eager boolean operators; ternary is lazy as existing `if`. Unary negation binds before exponentiation; use parentheses when ambiguous. This is not a general JS evaluator. Use literal objects/arrays for structured properties; expressions work only in fields that already accept them.
- `<If condition={...}>...children...</If>` maps to `then`; optional `<Then>...</Then>` and `<Otherwise>...</Otherwise>` are explicit branch slots. `<Tabs>` contains `<Tab label="..." value="...">...</Tab>`, `<Carousel>` contains `<Slide ...>...</Slide>`.
- At document root, `<Define name="Run" state={{count:0}}>...</Define>` defines a reusable component. Invoke with `<Component name="Run" id="run" args={{...}}/>`. Within a definition, `local.count` is a scoped reference, `bind("count")` a scoped writable binding, `param.name` a parameter reference; quoted `"local.count"` is an assignment key. `Repeat`, `on_change`, collection edits, and the same scope rules work unchanged.
- Common validation, reference ownership, expanded node limits and rendering remain the same. Both source and normalized source IR must fit 32 KiB for non-diff markup blocks, expanded IR <=64 KiB. Syntax errors include markup line/column where available. JSON remains a supported parallel input format.

### Nested lexical scopes (v0.46)

- `Repeat dataset="groups" alias="group"` (JSON `"alias":"group"`) exposes read-only `item_group_id` and `item_group_<field>`. Without `alias`, the existing `item_id` and `item_<field>` names are unchanged. Nested repeats must not shadow any outer row field; choose distinct aliases. Inner expressions can use both ancestor and current fields. Up to 3 levels, 12 rows per repeat, 256 weighted layout/derived units, 64 expanded local state cells; existing plot budget remains conservative. Datasets remain document-wide, not dynamically created per instance. Use a filter to select related rows.
- `Define` accepts `derived={{score:local.count+item_run_cost}}` (JSON `derived` maps names to existing pure expressions). Up to 8 per scope. Use `local.score` or `{{local.score}}` within the component; derived values are read-only and recompute from available ancestor fields, document state and local state/derived expressions. Dependencies are checked for unknown names and cycles; no variable shadowing. Definitions may also use parameters. Only mutable values are persisted. Static state storage and single-repeat keys remain compatible.
- Change callbacks, Set/Batch and collection-edit buttons evaluate against the latest lexical environment on activation. Each ancestor row must still exist. A removed row deletes mutable instance overrides and edits for all descendant scopes that reference that dataset/ID; reinsert starts from defaults. Local input editing supports the same typed `on_change` contract.
- Complete fixture: `tests/fixtures/v46_nested.ui` and equivalent JSON. No new host operations or arbitrary code.

## Numeric-vector expressions (v0.49)

```agent-ui
state samples = [2, 4, 6];
state index = 1;
derive average = mean(samples);
<Card title='Reactive samples'>
  <Value label='Mean' value={average}/>
  <LineChart title='Samples' labels={['A','B','C']} series={[{name:'Measured',values:samples}]} height={160}/>
  <Button onClick={() => setSamples(replace_at(samples, index, samples[index] + 2))}>Increase B</Button>
</Card>
```

- Numeric vectors contain 0–64 finite numbers (`abs <= 1e15`). State initializers are numeric array literals, including `[]`. Expressions may construct arrays such as `[n,n+1]`. The numeric fast path remains; general homogeneous arrays and records are supported as described in the v0.54 section. Heterogeneous arrays are rejected; structured literal arrays/objects in component properties remain supported as before.
- Pure operations and arities: `length(v)`, `sum(v)`, `mean(v)`, `at(v,i)`, `dot(a,b)`, `append(v,x)`, `replace_at(v,i,x)`, `remove_at(v,i)`, `slice(v,start,end)`. Indices are integer, zero-based; slice end exclusive. `sum([])=0`, mean of empty vector is an error. Dot requires equal lengths. Mutation-like operators create new values; assign with ordinary setters. A batch that fails evaluation does not change any target.
- JSX indexing `samples[i]` lowers to `at(samples,i)`; in JSON use `{"op":"at","args":[{"var":"samples"},0]}`. All named vector operators use the same JSON op/args contract. Arrays and refs use the common AST and dependency graph. Vector operations with linear work charge the existing graphics/plot/simulation expression-cost budgets.
- Numeric-vector state and collection fields (`number_vector`) are supported in the same scopes and persistence model as scalar values. Vectors may be displayed as values or text, or passed as expression props. Forms serialize submitted vectors as arrays. `line_chart.series[].values` accepts a vector-valued expression; the number of values must match the resolved label array, with mismatches reported rather than silently truncating. Pure `map`, `filter`, `reduce` and `sort_by` are supported below. No arbitrary JS execution or prototype/object method dispatch.

## Structural values and pure array combinators (v0.54)

```agent-ui
state runs = [record({name:'Baseline',ms:12}),record({name:'Candidate',ms:8})];
state limit = 10;
state saved = typed_array('text', []);
derive selected = filter(runs, row => row.ms <= limit);
derive ordered = sort_by(selected, row => row.ms);
derive times = map(runs, row => row.ms);
derive total = reduce(selected, 0, (acc,row) => acc + row.ms);
<Card title='Benchmark query'>
  <Value label='Qualified runs' value={length(selected)}/>
  <Value label='Total ms' value={total}/>
  <LineChart title='Latency' labels={['Baseline','Candidate']} series={[{name:'ms',values:times}]} height={160}/>
  <Button onClick={() => setSaved(map(ordered,row=>row.name))}>Save names</Button>
  <Value label='Saved names' value={saved}/>
</Card>
```

- `record({field:expr,...})` constructs a nonempty immutable record. The JSON expression and state literal representation is `{"record":{"field":...}}`. The explicit wrapper distinguishes data records from component schemas and `var`/`op` expressions; field names such as `type`, `param`, `var` are allowed. State initializers remain literal-only. Field names are 1–48 ASCII alphanumeric/underscore bytes; at most 16 fields. Fields have fixed types, independent of order. Access via `field(record,'field')`, `rows[0].field`, a lambda's `row.field`, a local/parameter's `row.field`, or explicit `global.recordName.field`. Existing row alias syntax is unchanged: use `field(stateName,'field')` for an unqualified document state record (bare `stateName.field` is still parsed as a row alias). `with_field(record,'field',value)` returns a new record with an existing field updated to the same type. Field keys in expressions must be literal strings. No dynamic field addition/deletion, heterogeneous arrays or implicit conversion.
- Arrays are homogeneous and can contain numbers, text, booleans, records or arrays of a single structural type. `[]` still means an empty numeric vector; `typed_array('text',[])` creates an empty text array. Explicit type descriptors: `'number'`, `'boolean'`, `'text'`, `'number_vector'`, `{array:'text'}`, `{record:{name:'text',ms:'number'}}`, recursively. `typed_array({record:{name:'text',ms:'number'}},[])` creates an empty record array. In JSON use `{"array_type":{"record":{"name":"text","ms":"number"}},"items":[]}`. The `array_type` is the element type, not the array type. Reactive dataset schemas accept those same descriptors for fields. Numeric arrays retain the compact numeric-vector storage and existing snapshot encoding.
- `length`, zero-based `at`/indexing, `append`, `replace_at`, `remove_at`, `slice` work on every array. `sum`, `mean`, `dot` remain numeric only. A compound assignment, collection edit or control event must preserve the complete declared structural type and passes through existing transaction/byte checks. Removing the last array item preserves its element type. Forms submit ordinary JSON objects and arrays; persistent state retains type metadata for nonnumeric arrays. No extra storage schema or renderer.
- `map(input, item => expression)` returns a homogeneous array of the statically inferred expression type, including when input is empty. `filter(input, item => booleanExpression)` preserves element type and order. `reduce(input, initial, (acc,item) => expression)` folds left to right with a stable accumulator type; empty input returns the seed. `sort_by(input, item => key)` sorts ascending by a number (total numeric order), text (case-sensitive lexicographic order), or boolean (`false` before `true`), evaluating each key once and preserving original order for equal keys. For descending numeric order use `sort_by(input,row=>-row.ms)`. Nested lambdas capture outer arguments and state; lexical parameters shadow bare variable names, use `global.name` for an explicit outer document variable. Arguments are pure expressions, not assignable state or first-class functions. No arbitrary JavaScript or mutable aliasing.
- JSON equivalent: `{"each":"map","input":{"var":"runs"},"params":["row"],"body":{"op":"field","args":[{"bound":"row"},"ms"]}}`. Use `"each":"filter"`, `"each":"sort_by"`, or `"each":"reduce"` with `"seed":0`, `"params":["acc","row"]`. `{"bound":"row"}` is a lexical argument reference; `{"var":"row"}` always references ordinary state. Both frontends compile to the same typed operations; type errors and unknown captures reject before publication. Type-correct runtime failures (e.g. divide by zero) fail the evaluation; no partial action commits.
- Bounds: 64 array entries, 16 fields per record, depth 6, 128 structural type nodes, 512 logical value nodes and 16 KiB logical value budget (including numeric cells, keys, strings and array type metadata). Existing state text and actual snapshot/message byte limits still apply. The shared expression work budget is 50,000 abstract units, conservatively charging each combinator for up to 64 evaluations; existing scene/plot/simulation budgets still apply. These are bounded UI query operations, not a general database or arbitrary code execution. `For` and `DataTable` also accept expression arrays of keyed records (see v0.55 below). Dynamic chart labels were added in v0.57; some reactive props remain open.

## Reactive layout and native transitions (v0.51)

Modern JSX `Box` accepts direct layout props (no mandatory `style` object). The two spellings are mutually exclusive. Empty boxes may be self-closing. JSON retains `{"type":"box","style":{...},"children":[]}` and legacy tags retain `style={{...}}`.

```agent-ui
state open = false;
<Card>
  <Button onClick={() => setOpen(!open)}>Toggle</Button>
  <Box widthPx={open ? 240 : 100} height={48}
       background={open ? "#397f79" : "#385b8f"}
       radius={open ? 24 : 6} opacity={open ? 0.6 : 1}
       offset={[open ? 32 : 0, 0]}
       transition={{durationMs:400,easing:"linear",paintSpringMs:400}}/>
</Card>
```

- `widthPx`, `height`, `radius`, `background`, `opacity`, `offset` accept typed expressions. Width/height 0–1024 points, radius 0–48, opacity 0–1, offset two numeric expressions in [-256,256] points. Background must resolve to a valid semantic color or hex. Offset changes the painted/hit-tested position, not sibling layout. Parent layout constraints still apply. Other style properties retain their existing semantics. Bad computed targets display a local layout error; they do not silently clamp or mutate the model.
- `transition` is a static specification; `durationMs` 16–2000, `easing` one of `linear`, `ease_in`, `ease_out` (default), `ease_in_out`. Native Rune animates frame, opacity and offset. `paintSpringMs` (optional, 16–2000) sets the critically damped native paint spring on the inner box and is inherited by descendants; it is a perceptual spring duration, **not an exact tween duration**. Without it, normal Rune paint motion applies. `duration_ms` and `paint_spring_ms` are canonical JSON/legacy style-object field names; modern direct JSX also accepts `durationMs` and `paintSpringMs` in the transition object.
- Target values update through normal local state/actions; intermediate frames belong only to Rune, do not persist or send messages, and do not trigger DSL change callbacks. Initial render, explicit instant/settle commits, and OS reduced-motion policy follow Rune. No arbitrary timers, animation engine, keyframe interpreter or additional agent tool. Graphics primitives retain their own existing timeline/simulation mechanisms; this transition applies to a Box (or Repeat's container style), not individual Canvas marks. Transitions do not promise identical animation in every scroll/layout context.


## Expression-driven rows and transparent fragments (v0.55)

```agent-ui
state runs=[record({id:'a',name:'Baseline',ms:12}),record({id:'b',name:'Candidate',ms:8})];
state threshold=15;
state selected='';
derive visible=sort_by(filter(runs,r=>r.ms<=threshold),r=>r.ms);
<Card title='Results'>
  <>
    <Slider bind={threshold} label='Threshold' min={0} max={20}/>
    <DataTable each={visible} capacity={2} columns={[{field:'name',label:'Name'},{field:'ms',label:'Latency',unit:' ms'}]} selection='selected'/>
  </>
  <For each={visible} capacity={2} as='run'>
    <Text>{run.name}: {run.ms}</Text>
  </For>
</Card>
```

- `each={expression}` with literal `capacity` uses an array of homogeneous records. `keyField='name'` optionally selects a different text field; the default is `id`. IDs must be unique nonempty text (up to 80 bytes, no control characters). The selected key is available as `run.id`; a different key field is also available under its original name, but then the record must not contain a separate `id` field. The default `id` is the row identity, not a table column. All fields are read-only in row scope. `For each={namedDataset}` without capacity retains the existing dataset semantics.
- JSON equivalent: `{"type":"repeat","source":{"items":{"var":"visible"},"capacity":2},"alias":"run","children":[{"type":"computed_text","value":{"var":"item_run_name"}}]}`. `data_table` accepts the same `source`; `key_field` is optional. `dataset` and `source` are alternative fields, not combined. Both frontends lower to the same RowSource and typed row schema. Expression capacity must be 1–64; For is additionally capped at 12 and obeys nested repeat and weighted expansion limits. Invalid runtime keys, duplicate keys, or overflow render a local error rather than truncated/misidentified rows. DataTable was prohibited inside repeat in v0.55; v0.76 supports bounded nested tables.
- Row-local component state follows the stable key within the repeat path, including reorder, filtering and restart. Expression sources are computed views, not mutable datasets: edit their underlying state with checked assignments, not collection edit commands. A temporarily absent key retains local state and returns with it; permanent absence does not reclaim state automatically, so reuse of a key refers to the same logical row. Existing local-state budgets and Reset remain effective. Event contexts for scoped controls and local assignment buttons re-evaluate the current expression rows, not their old index. Table selection remains an ordinary bound text ID and may stay selected while a row is filtered out.
- JSX `<>...</>` splices children into the surrounding list without an extra layout node; nested fragments, empty fragments in conditional branches, component bodies and document roots are supported. A root fragment lowers to a document child list. JSON already represents lists directly with `children`; no separate Fragment runtime node exists. Fragments do not bypass the existing component, node or expression limits.
- See `tests/fixtures/v55_query_rows.jsx` and `.json` for equivalent complete fixtures; `tests/query_rows_v55.py` exercises native clicks and persistence. No JavaScript or secondary renderer.

## v0.56 — visual composition and computed text
Direct `report.title` and nested member access resolve lexically in document variables, components and row aliases. Existing explicit field/global access remains available. Card/Section/Callout/Disclosure and chart titles, primary control labels, Form title/submit label, Section/Switch description and Input placeholder accept text expressions (JSON expression objects or JSX expression attributes) as well as existing interpolated strings. Expressions must type-check as text; not every nested label or property is yet dynamic.

Compose a coherent card, then group related metrics using `Metrics` or `Box direction="grid" minColumnWidth={150}`. `Value` is flat by default; add a Box surface only for a meaningful group. Use semantic soft surfaces (`success_soft`, `info_soft`, `warning_soft`, `danger_soft`) sparingly for status or important results. Rows center-align mixed children; compact buttons, badges and icons keep intrinsic width. Use one primary action and neutral secondary actions. Sliders expand to their parent and show the current value. Prefer adaptive grids and semantic typography to fixed widths and arbitrary font sizes. `tests/fixtures/v56_style.jsx` is a complete illustrative benchmark composition, not measured evidence.

## v0.57 — reactive chart labels and report composition

`LineChart labels={map(visible,r=>r.name)} series={[{name:caption,values:map(visible,r=>r.ms)}]}` uses the same typed expression arrays as For/DataTable. JSON accepts an expression object in `labels` (e.g. `{"var":"names"}`), or the existing literal list; each item may itself be a text expression. All resolved numeric series must have exactly the label count. A typed empty computed result displays a neutral no-data state; a mismatch is an error, never a zip/truncation. Existing static label lists retain the 1–64 count requirement. In v0.57 series count was static; v0.60 adds expression-driven series lists as described below. Nested Metric/Bar labels, LineChart/Plot/Parametric series names, and Plot/Parametric/Heatmap axis labels accept TextProp. Use a single shared filtered/sorted array for labels and each series to preserve alignment. Keep chart titles concise; do not wrap each chart in another Card unless grouping meaningful related elements. Horizontal Bars automatically share the same width across signed values, and long labels wrap above their track. Donut adapts the ring/legend arrangement; Form uses an explicit bounded submission preview, and still sends only on submit.


### Atomic local mutation events (v0.58)

```jsx
state total=0;
collection runs={schema:{score:'number'},capacity:4,rows:[{id:'a',values:{score:2}}]};
<For each={runs} as="run">
  <Button onClick={()=>{setTotal(total+run.score);update(runs,run.id,{score:run.score+1});move(runs,run.id);}}>Advance</Button>
</For>
```

A click may contain up to 16 total assignments and edits. The equivalent JSON `action` is `{ "kind":"transaction", "values":{"total":{"op":"add","args":[{"var":"total"},{"var":"item_run_score"}]}}, "edits":[{"dataset":"runs","edit":{"op":"update","id":{"var":"item_run_id"},"values":{"score":{"op":"add","args":[{"var":"item_run_score"},1]}}}},{"dataset":"runs","edit":{"op":"move","id":{"var":"item_run_id"}}}] }`. Legacy Set, Batch and EditCollection still work through the same candidate commit. The assignment RHS, IDs, field values and move destinations all read the same current pre-event lexical environment. Collection operations are then staged in their authored order; they do not see newly assigned scalar values in expressions. Every operation must succeed and the resulting whole-message snapshot must meet its bounds before any state is published. Reset and Send remain independent actions. Ordinary onChange also supports ordered collection edits starting with v0.59; the automatic binding is included in the same commit. Explicit removal invalidates row-local cells/edit buffers, even if the same key is reinserted in the same event. Writing a local cell (including the automatic binding) belonging to a removed row in that event is rejected. This is a local visual-state transaction, not arbitrary IO or a durable cross-process transaction: normal UI snapshot flush persists the complete message state. The runtime checks current row identity/filter, conditional branch visibility and Button disabled guard at mutation activation; stale tab/popover/other controls are not universally fenced.

Choice-card grid uses the native adaptive track layout with a 220 pt preferred minimum; narrow containers switch to a single column. Selected, success and danger states use the visual-message palette; footer actions wrap. Layout selection has no automatic outgoing message.


## v0.59 — mixed control events and coherent tables

Every ordinary `onChange` control (Slider, Checkbox, Switch, Select, Radio, Input, Tabs, Carousel, Disclosure) can combine assignments and collection edits in one handler:

```jsx
state threshold = 2;
state previous = 0;
collection runs = {schema:{ms:'number'},capacity:2,rows:[{id:'a',values:{ms:2}}]};
<Slider bind={threshold} label='Threshold' min={0} max={10} step={1}
  onChange={(next,old)=>{setPrevious(old);update(runs,'a',{ms:next});}}/>
```

JSON `on_change` may be a legacy assignment map or `{"kind":"transaction","values":{"previous":{"var":"event_previous"}},"edits":[{"dataset":"runs","edit":{"op":"update","id":"a","values":{"ms":{"var":"event_value"}}}}]}`. Explicit transactions require both `values` and `edits`; either may be empty. All operations use the current pre-event lexical state, with typed event values available in both expression families. There are at most 16 additional operations, plus the automatic binding. Never assign the bound variable explicitly. Edits are applied in authored order to the candidate but expressions do not read previous writes in the same handler. Errors, invalid row operations, budget overflow and writes to deleted row-local state reject the whole candidate. A repeated value and a programmatic update do not invoke change handlers. Reset, Send, simulation and special-purpose selection callbacks retain their own contracts. No external effects.

DataTable column labels and units and ordinary Table headers now accept text expressions. For example `columns={[{field:'ms',label:concat('Threshold ',threshold),unit:' ms'}]}` on a DataTable. Tab/Slide labels and Radio option labels/descriptions also use typed text props; option identities and navigation values remain literal. Numeric table tracks align right and use tabular digits, text tracks get a larger default share, and sort/selection/empty results have consistent visual treatment. Explicit `Table weights` still override defaults. Prefer meaningful short column labels and one related table over a panel for every cell.


### v0.60 — expression-driven visual item lists

`Metrics`, `Bars`, `Donut` and `LineChart` accept a typed array-of-records expression in the same property that previously required a static list. The static syntax is unchanged. For example:

```jsx
state runs = [record({label:'Baseline',value:12}),record({label:'Candidate',value:8})];
state threshold = 10;
derive visible = sort_by(filter(runs, r=>r.value<=threshold), r=>r.value);
<Column>
  <Slider bind={threshold} label='Threshold' min={0} max={20}/>
  <Metrics items={visible}/>
  <Bars title='Latency (ms)' items={visible}/>
  <Donut title='Share' items={visible}/>
</Column>
```

The common read-only projection validates the structural element type, including typed empty arrays. Metrics requires `label:text`, `value` of any displayable type, optionally `unit:text` (include a leading space if desired) and `tone:text` (one of the existing TextTone names). Bars and Donut require `label:text`, `value:number`; Donut still requires nonnegative slices and a positive total when nonempty. LineChart requires `name:text`, `values:array(number)` and exactly the same point count as the resolved labels. Additional record fields are allowed and ignored. `map` and `record` can adapt domain data without mutating it. JSON accepts e.g. `"items":{"var":"visible"}` or `"series":{"var":"visible"}`. For the complete independent sources see `tests/fixtures/v60_items.jsx` and `.json`.

Limits remain 12 metrics, 32 bars, 8 slices and 6 series; dynamic projections may contain zero elements. Dynamic projected label/value/unit/name text has a shared 16 KiB per-list limit. Use a typed array expression or a filter result for empty computed arrays; a bare empty legacy item list remains invalid. A wrong type is rejected by the common compiler; a runtime count/shape/tone error rejects the entire component projection with a local diagnostic. No silent truncation or arbitrary JS execution. Metric and donut dependency tracking includes the full item expression; Bars and LineChart retain their interactive native path. Hover samples for categorical charts are valid only when their projected data fingerprint matches. Ordering follows the projected array. In v0.63 categorical colors support stable identity (see below). No interactive component-local state is attached to these read-only chart items. Use `For` with stable keys for stateful repeated UI.


### v0.61 — keyed dynamic Radio and Select

Radio and Select use the same choice projection as the typed visual item lists. Both retain ordinary static options (strings or `{value,label,description?}` records), and both accept expressions returning a homogeneous record array. For example:

```jsx
state chosen = 'a';
state threshold = 20;
state runs = [record({value:'a',label:'Baseline',ms:12}),record({value:'b',label:'Candidate',ms:8})];
derive visible = sort_by(filter(runs, r=>r.ms<=threshold), r=>r.ms);
<Column>
  <Slider bind={threshold} label='Latency limit' min={0} max={20}/>
  <Radio bind={chosen} label='Implementation' options={visible}/>
  <Select bind={chosen} label='Quick selection' options={visible}/>
</Column>
```

JSON uses `"options":{"var":"visible"}`. Required fields are `value:text` (nonempty, unique stable ID, at most 1024 UTF-8 bytes) and `label:text` (nonblank); optional `description:text`. Additional fields are ignored. Dynamic lists allow 0–8 options for Radio and 0–6 for Select, with a combined 16 KiB projected text budget. Static lists require at least one option and a matching initial state. Invalid schema, duplicate IDs, blank labels or excess limits reject the projection instead of clipping it. Older valid static string/record syntax remains supported, but malformed legacy choices with duplicate/empty IDs or blank labels are rejected.

The bound state stores the ID, never the displayed label or index. Reordering and renaming an option do not change its selection. A filtered-out ID stays in state; no visible option is selected until it reappears or the user explicitly chooses another. An initially empty dynamic binding is allowed. Empty projections display a neutral empty state. There is no implicit default selection, clearing, or callback. Every click carries its originating ID, revalidates the current projected choices and lexical visibility, and then uses the existing atomic change transaction; an unavailable ID is rejected without writes. A reused ID denotes the same logical choice, not a distinct generation. An explicit onChange may change the option source, including hiding its selected ID. This is local UI state, not an automatic submission or an availability check for separately authored form fields.

Use concise labels for segmented Select, and Radio for long descriptions. The native segmented control uses stable per-option keys, full-width segments and help text; Radio displays descriptions inline. For a complete equivalent JSX/JSON example see `tests/fixtures/v61_choices.jsx` and `.json`.

### Reactive numerical properties (v0.62)

Slider `min`, `max`, `step`, Progress `max`, LineChart `height`, and Plot/Parametric/Heatmap `height` accept the ordinary typed numeric expression syntax. Plot and Parametric `domain` and Heatmap `xDomain` / `yDomain` accept numeric vector expressions of exactly two increasing finite bounds. JSON uses the same expression objects as elsewhere. Example:

```jsx
state sample = 8;
state limit = 10;
derive step = limit > 5 ? 1 : 0.5;
<Card title='Sampling'>
  <Button onClick={()=>setLimit(4)}>Narrow</Button>
  <Slider bind={sample} label='Sample' min={0} max={limit} step={step}/>
  <Progress label='Utilization' value={sample} max={limit}/>
  <Plot title='Sine wave' domain={[0-limit,limit]} series={[{name:'sin(x)',value:sin(x)}]}/>
</Card>
```

Changing a range never rewrites the saved binding or synthesizes an event. An out-of-range value is displayed exactly, the thumb is visually clamped, and the control shows an explanation. A new valid gesture can change the value. Changed slider bounds/step replace the native gesture target and stale callbacks revalidate the effective tuple before the ordinary atomic transaction. A handler can explicitly change its own range; the range is not a global invariant on stored state. Constant ranges still require a valid initial binding. Invalid computed properties reject the affected component with a local diagnostic. Slider endpoints are bounded to ±1e8, min < max, and range and step must be representable by the native f32 control; exact endpoints and decimal step values are reconstructed as f64 where possible, not arbitrary precision. Progress max must be positive. LineChart height is 80–360 pt, scientific plot height 120–360 pt; domains are within ±1e8 with span at least 1e-8. Numeric dependencies are included in the existing memoization plan; hover on scientific plots is scoped to the effective domain. Changing a reactive slider range may reset its native focus. Other literal-only geometry fields are unchanged. See `tests/fixtures/v62_numeric.jsx` and `.json`.


### Keyed chart colors and reactive layout geometry (v0.63)

Bars/Donut items and LineChart series accept optional text `id` and `color`, both in literal records and in computed array records. Explicit IDs must be unique within a projection, nonblank and at most 1024 bytes. Colors must be opaque `#RGB` or `#RRGGBB`. The same ID automatically maps to the same entry in a fixed 12-color palette across Bars, Donut and LineChart, including after reordering, filtering, renaming or restart. A dynamic list without IDs uses its resolved label/name as the color key; renaming an unkeyed item can change color, and repeated unkeyed names share a color. A literal list without IDs or colors preserves the old per-widget defaults. Explicit color overrides take precedence. Automatic color collisions are possible: provide distinct explicit colors when exact distinction is required, and keep text labels. `id` and `color` are now reserved typed fields in these three projections. Invalid metadata rejects the whole projection locally; it is not silently discarded. Static item metadata is literal; use a computed record array to calculate it. There is no new selection/state identity or palette allocation persisted to SQLite.

```jsx
state runs = [record({id:'a',label:'Baseline',name:'Baseline',value:12,values:[12,11]}),record({id:'b',label:'Candidate',name:'Candidate',value:8,values:[9,8]})];
derive ordered = sort_by(runs,r=>r.value);
<Column>
  <Bars title='Latency' items={ordered}/>
  <Donut title='Share' items={ordered}/>
  <LineChart title='Trials' labels={['T1','T2']} series={ordered}/>
</Column>
```

Box layout `gap`, `padding`, `minWidth`, `maxWidth`, `flex`, `columns`, `minColumnWidth` and `border={{color:edge,width:stroke}}` now accept the ordinary typed expressions as well as the existing literals. These join background, radius, widthPx, height, opacity and offset in the resolved layout snapshot. Existing flex semantics remain for direct Box children of a row-oriented Box. Row and Column `gap`, and Grid `columns`, are also reactive. Box gap/padding 0–40, dimensions 0–1024, flex 0.01–20, column count integer 1–8, minColumnWidth 80–600, border width 0–6. Shortcut gap 0–24, shortcut Grid columns integer 1–4. Out-of-range values and minWidth > maxWidth reject the affected layout locally (previous out-of-range shortcut gaps were clamped). Literal direction/alignment/width mode/wrap/clip and structural constraints remain unchanged. No state mutation during rendering. All reactive layout fields participate in type validation, expression budgets and memo dependencies. See `tests/fixtures/v63_colors.*` and `v63_layout.*` for complete independent JSX and JSON sources.

v0.64: decorated Box surfaces (background or border) default to 12 pt inset, 10 pt radius and, for fixed-height column Boxes, centered content with height-aware inset. Structural transparent Boxes keep zero inset and start alignment. Explicit `padding={0}`, `radius={0}`, or `justify="start"` override these defaults. Progress reports percentages to two decimal places. Direct SegmentBar props and literal Typography bodies are supported; see reference fixtures. The compact scene children in the graphics section are intended for free-form visual explanations without writing large geometry records.

### v0.73: table identity as a read-only column

`<DataTable each={runs} columns={[{field:'id',label:'Stage'},{field:'latency',label:'Latency',unit:' ms'}]}/>` displays the stable row identity directly, including search and sortable headers when bound. It works for named static/reactive datasets and expression row sources (`id` is the projected key, including a custom `keyField`). Do not duplicate the ID in values or schema; identity remains read-only. This composes with graphical state/collection transactions and `selection` on the same state variable. See graphics section for scene click transactions.

### v0.74: named datasets in ordinary expressions

A dataset declaration also exposes a read-only typed array of records with the canonical `id` and all declared value fields. JSX uses `audit` directly; JSON uses `{"var":"audit"}`. `derive visible=sort_by(filter(audit,r=>!r.reviewed),r=>r.value);` can feed charts (`items={visible}`), graphics (`SceneGroup each={visible} capacity={4} as="row" key={row.id}`), expression-driven For/DataTable, or Form fields. Use `map` to adapt record field names to a visual component. For direct named table/repeat reads use the original `each={audit}` without an explicit expression capacity. `id` is immutable row identity, not a stored value field. Dataset names must not collide with document state/derived declarations or reserved scope names. Do not assign to a dataset name: `insert/update/remove/move/clear` retain the one authoritative storage and ordered transactional commit. All expressions and derived values see the pre-event snapshot; new projection values invalidate dependent derived expressions and memoized render nodes on the next render. Only referenced datasets are projected. A typed empty collection remains an empty record array. Projection uses the ordinary structural array limits (64 items, 512 aggregate value nodes, 16 KiB compound value bound, nesting/type limits); a larger named table still works in its direct row-source mode. No truncation or duplicate persistent array. See the runnable `tests/fixtures/v74_dataset/unified.jsx`.

### v0.76 — scoped forms and nested data tables

Use ordinary `Form` and `DataTable` inside `For`, including component-local query, sort and selection state. For local bindings in the table use `query={bind('query')}`, `sort={bind('sorting')}`, `selection={bind('picked')}`; JSON uses `{"local_name":"picked"}` for a local binding. Form fields can use `{var:bind('picked'),required:true}` and read-only row aliases such as `{var:'item_run_id'}`. Nested table capacity multiplied by its column count and all enclosing repeat capacities is charged against the existing 256 expanded layout unit limit. Table clicks re-evaluate the current row scope, current filter, and stable selected ID. Sorting and selection use the same checked control commit as other controls. Forms re-resolve fields and title at submit; if they changed since the displayed preview or their row is no longer visible, the send is rejected. No automatic submit, new tool, or expanded execution authority. Runnable example: `tests/fixtures/v76_nested/review.jsx`.


### v0.78 — typed output fields, labels and exact form previews

A Form field accepts exactly one of `var` (existing bound variable name, including `bind('local')` in JSX) or `value` (ordinary typed expression). For a `value` field, specify `name`; for `var`, `name` optionally aliases the existing binding. Output keys must be unique within the form and match the existing 1–48 ASCII letter/digit/underscore field-name rule. `label` is an optional text prop (nonblank, up to 256 UTF-8 bytes when resolved); it is for preview and validation messages, not the outgoing key or extra payload. `required`, `min`, and `max` validate the projected value. Form children may be omitted for a read-only confirmation form. Example: `fields={[{name:'run_id',value:run.id,label:'Run ID'},{name:'score',value:run.score/3,label:'Normalized score'},{var:bind('note'),name:'note',label:'Review note',required:true}]}`. JSON uses ordinary expression objects in `value`; e.g. `{"name":"run_id","value":{"var":"row_id"},"label":"Run ID"}`.

The outgoing ordinary user message is `Form submission:` followed by the JSON object with `form` and `values`. Values are exact serialized JSON (including quotes, escapes, arrays and numeric precision), never the rounded generic display strings. Only declared fields are sent; no automatic send on a state change. The same projection generates the preview, validates fields and constructs the payload. A changed projected value, label, title or a no-longer-visible scope rejects the previous submit. A projection-specific button identity cancels a held submit when the preview changes. Long previews have a local scroll area up to 220pt high; ordinary small forms remain compact. Form field work counts toward the existing 256 expanded layout unit ceiling and expression/payload budgets. Legacy field syntax keeps its original keys. For a complete nested named/default-slot and collection-driven table/form example see `tests/fixtures/v78_forms/review.jsx`.


#### Reactive field validation (v0.79)

Add `checks:[{valid: expression, message: textProp}]` to a Form field (up to four checks per field). `valid` must be a boolean expression; true means valid. `message` must resolve to nonblank text, at most 256 UTF-8 bytes. Both use the same lexical scope as the field value, including derived expressions, row aliases, component locals, and named dataset snapshots. Example: `{name:'workers',value:workers,min:1,checks:[{valid:workers<=sum(map(pools,p=>p.free)),message:concat('Available workers: ',sum(map(pools,p=>p.free)))}]}`. JSON uses the same `checks`, `valid`, and `message` keys with ordinary typed expression objects. No implicit field alias, arbitrary validator code, I/O, or asynchronous validation. Checks and their messages count toward existing expression and expanded layout budgets. A rule evaluation error or invalid error message fails closed. All available values and issues are shown in the bounded field preview; the submit button is enabled only for an exact valid projection. Issues are attached to the preview's named field, not duplicated beside arbitrary input controls. For staged editing, place existing Tabs/Carousel inside a Form and share ordinary state across pages; this does not add wizard navigation gates or hidden state. The final explicit submit is revalidated against current scope and current datasets, even if a changed constraint does not appear in the outgoing payload. See `tests/fixtures/v79_validation/deployment.jsx`.


#### Conditional fields and repeated sections (v0.80)

Add `when: boolean-expression` to a field, for example `{name:'reason',value:reason,label:'Reason',when:advanced,required:true}`. JSON equivalent: `{"name":"reason","value":{"var":"reason"},"when":{"var":"advanced"},"required":true}`. If the condition is false, the field is omitted entirely from preview, validation and payload; it is not included as null, false or an empty string. The existing backing state is not cleared. Label, value and checks are not evaluated for an inactive field (static checks and dataset dependency discovery still apply). If the condition itself cannot evaluate, the form displays an inclusion error and cannot submit. An entirely inactive form also cannot submit. All 1–16 declared fields and their conditions/checks count toward the existing limits. Even disjoint conditions cannot reuse the same output name.

Use the same boolean in `<If when={advanced}>…</If>` around the related editing controls; Form does not implicitly infer a relation between its projected fields and arbitrary children. For repeated groups, use one named dataset, optionally a derived row array with a computed validity flag, `For` with a stable key, and a projected array of records in an ordinary field. E.g. `derive active=filter(rows,r=>r.enabled);` with `{name:'allocations',value:map(active,r=>record({id:r.id,units:r.units})),when:includeRows,required:true,checks:[{valid:length(filter(active,r=>r.invalid))==0,message:'Repair invalid allocations'}]}`. Render row feedback from the same derived `invalid` flag; use `update` on the named dataset, not an assignment to the derived array. A required array rejects zero entries; ordinary non-required arrays may be empty. No dynamic output-key synthesis, automatic per-row input binding, independent group state or custom form iteration engine. The active field set, labels and exact JSON are included in preview identity; a change cancels a held submit. Existing structural array, row capacity, layout and expression limits apply. See `tests/fixtures/v80_conditional/allocation.jsx` for a complete executable example.


#### Explicit field feedback (v0.81)

Use `<FieldFeedback field='note'><Input bind={note} label='Review note'/></FieldFeedback>` inside the Form that declares `name:'note'`. JSON equivalent: `{"type":"field_feedback","field":"note","children":[{"type":"input","var":"note","label":"Review note"}]}`. Exactly one direct Input, Checkbox, Switch, Slider, Radio or Select is required after expansion. A component slot may supply the wrapper/control, subject to existing slot and repeat restrictions. The field key is literal and resolved against the nearest Form after component expansion; unknown keys and out-of-form wrappers reject validation. The wrapper only presents the existing report; it does not bind state, hide controls, create another validator or change submission. Inactive fields have no feedback. Text inputs receive a visual invalid border and native accessibility invalid/description; other supported controls currently receive adjacent messages only. The preview retains all issues. A repeated form has its own report, but placing a wrapper in a repeat under one shared form shows the same named aggregate field report; this is not per-row validation of an array field unless the explicit `rowId` extension below is used. See `tests/fixtures/v81_feedback/review.jsx`.


#### Keyed record feedback (v0.82)

For an array of records with a canonical text `id`, add `row_checks:[{valid:form_row.note!='',message:concat(form_row.label,' needs a note')}]` to the field declaration. `row_checks` is the same spelling in JSX field object literals and JSON. `form_row` is a read-only record in the validation expressions and messages; do not reuse that name for component locals, parameters or outer declarations. Its schema is inferred from the submitted field's array element type. Rules cannot refer to projected-away properties through `form_row`. Ordinary enclosing variables remain readable. JSON uses expressions such as `{"op":"field","args":[{"var":"form_row"},"note"]}`. At most four row checks per field, in addition to the existing four field-wide checks, and all checks are charged against the existing computation and expanded layout limits (row work conservatively weighted by the 64-item array bound). Runtime IDs must be unique nonempty text, at most 80 bytes without control characters; invalid or duplicate IDs fail closed even if every predicate would pass. A required empty array still fails at field level.

Use `<FieldFeedback field='reviews' rowId={run.id}><Input bind={note} label='Note'/></FieldFeedback>` within the nearest Form, for a field declaring row checks. `row_id` in JSON accepts a text expression. The wrapper only reads existing report issues keyed by the exact ID. Without `rowId` the wrapper shows field-wide issues; with it the wrapper shows that record's issues only. The preview always includes all issues, including field-wide errors. An absent/filtered/inactive row has no row issue. Reordering cannot transfer feedback to a different ID. A single record can have multiple errors; all attach to the same record, not to individual columns. The wrapper does not edit the dataset, synchronize a control's local state automatically, hide the control or rerun validation. No validation state is stored in SQLite. See `tests/fixtures/v82_row_checks/review.jsx`.


### v0.83 — local derived dependencies

Use ordinary component `derive` for computed row-local data; there is no memo syntax or second state model. The same dependency evaluation cache used at document level now applies to rendered lexical instances. A stable keyed path preserves cached computations across reorder, and only actual dependency changes require reevaluation. Hidden instances may be recomputed on reappearance; cached values are not persisted. Events still resolve fresh current state and row identity before any mutation. See `tests/fixtures/v83_scope_cache/review.jsx`.
