# Intelligent UI for Agent Chat

## Quick start

**When layout or visuals make a substantial answer clearer, author the whole
reply as one JSX `Document`.** Think in a single article: give the conclusion,
then place prose, section headings, tables, charts and diagrams in reading
order, next to the claims they explain. The Document is already the page; do
not wrap the whole answer in a Card or Callout. Use those locally only when
something really needs emphasis. Keep short answers, progress updates and
explanations that only need text in a Document with Text or Markdown nodes.

- Send `managed_send_message` with the raw `jsx` argument shown below.
  Pass the same assignment, request ID and other
  reply fields as usual. The body is always `jsx`; use Text or Markdown inside Document for short replies.
- Use `Markdown` for formatted prose, links, code or formulas within the
  document. Use `<Math>…</Math>` for a standalone equation; use native views
  for graphics and interactive controls. Put the key
  result in readable prose as well as an accessible label where appropriate;
  copying a visual reply extracts its readable content, not widget state.
- Optional: use `managed_preview_ui` with that same raw `jsx` to inspect a native PNG for dense layouts. The preview is static at the requested dimensions, has no chat resources, and counts elided labels. Preview reports actual source/lowered/expanded size, layout node count, and evaluation cost against production limits.
- The answer call validates the document before saving it. No separate preview,
  duplicate Markdown answer or extra render call is required. If validation
  fails, fix the diagnostic or simplify to a Document with Text or Markdown.
- Historical messages with top-level `agent-ui` fences still render. New replies
  must use raw JSX, not a fenced body. Immutable Markdown attachments use `document={name, markdown}`;
  it is separate from the reply body.

### A compact threshold comparison

The example shows the exact `jsx` argument in the tool's JSON payload.
Add your normal assignment and request fields alongside it. The `ui;` prefix enables the current JSX dialect.

```json
{
  "jsx": "ui;\n<Document><Markdown text=\"**The candidate passes.**\"/><Section title=\"Comparison\"><Metrics items={[{label:'Previous', value:1.04}, {label:'Candidate', value:1.14}, {label:'Pass threshold', value:1.125}]}/></Section></Document>"
}
```

### A standalone equation in the answer

```jsx
ui;
<Document>
  <Text>The average error decreases as the sample grows.</Text>
  <Math>
    \begin{aligned}
    \bar{x} &= \frac{1}{n}\sum_{i=1}^{n} x_i \\
    \mathrm{SE}(\bar{x}) &= \frac{s}{\sqrt{n}}
    \end{aligned}
  </Math>
  <Text>Quadrupling the sample size halves the standard error.</Text>
</Document>
```

The body is literal TeX: single backslashes, braces, ampersands and
comparison signs are not JSX expressions or escapes. The JSON wire still
requires JSON escapes for backslashes and newlines. Interior newlines are
preserved (CRLF becomes LF); surrounding whitespace is trimmed. The exact
`</Math>` token terminates the body, so it cannot appear literally inside it.
Do not add `$`, `$$`, or a `tex` attribute around the body. The block is
centered and spaced separately from prose; use Markdown for inline math.
A wide formula fits within the available width without breaking individual
operators or fractions. For long expressions, author explicit independent
rows with `\\` (each centered), or use `aligned` to align at a marker such
as `&=` while centering the whole group.

Agent Chat JSX is **bounded declarative markup**, not React, a browser or
JavaScript execution. For vector diagrams use native `Graphics`, not raw
SVG/XML; inline raster images support PNG, JPEG and WebP. What-if controls and
simulations run locally with bounded state and rules. They cannot call tools,
read files, fetch network resources, launch commands, or create background
work. User-facing labels and badges are not trusted application status or
authorization. Keep credentials, private keys and tokens out of text, state,
forms and attachments.

## Language and local interaction

- One built-in view, component, or fragment (`<>…</>`) per JSX block.
  Declarations create the document scope. For modern expression children without
  declarations, begin with `ui;`. JSX attributes may be camelCase; object keys
  in component properties follow the documented schema (`row_checks`,
  `min_column_width` in a legacy `style` object). Use quoted literal attributes
  for exact text and literal braces.
- Standard semicolon-terminated JSX character references decode once in literal
  text and quoted attributes: `R&amp;D` and `R&D` both display `R&D`, and
  `&lt;Tag&gt;` displays literal `<Tag>`, not a child tag. Named references
  and decimal/hex Unicode references are supported; unknown references remain
  literal. `&amp;amp;` displays `&amp;`. Expression string literals are not
  entity-decoded; Markdown and Math payloads retain their own escaping rules.
- `state name = literal;` is writable; `derive name = expression;` is
  read-only and dependency-ordered. Unknown references, type mismatches and
  cycles are rejected. `<Text>Value: {expr}</Text>` and `<Text value={expr}/>`
  display computed values. Some literal text fields also support `{{name}}`;
  do not mix that syntax with expression children in the same text node.
  `concat(a,b,...)` joins display values; `+` is numeric, not concatenation.
- Bind writable controls with `bind={name}`: Slider uses a number; Checkbox,
  Switch and Disclosure use a boolean; Input, Radio, Select, Tabs and Carousel
  use text. Input callbacks see committed text, not IME pre-edit.
- Use `{condition && <View/>}`, `{condition ? <A/> : <B/>}`, or
  `<If when={condition}>…</If>`. Use a container or fragment for multiple
  children. Both branches, inactive tabs, and hidden form controls still
  undergo static checks. Scalar `&&` and `||` are eager; use a ternary when
  you need to avoid evaluating one branch.
- `onClick={() => setCount(count + 1)}` updates local state; use
  `set(show_all, true)` for a snake_case name. `reset()` resets the block.
  `onChange={(next, previous) => ...}` exposes typed values while the control
  supplies its own binding update; do not assign that binding twice.
  Programmatic updates and reselecting the same value do not invoke onChange.
- A braced handler can batch at most 16 additional assignments and collection
  edits. All expressions read the same pre-event values. Edits are then applied
  in their written order to a candidate. The binding update and all edits
  commit together or none do. `reset()` and explicit send are separate actions.
  Local state is scoped to the message/block and is saved by the desktop;
  intermediate animation frames and open popovers are not part of that state.
- An explicit click on a `Button` with
  `action={{kind:'send',message:'Use size {{count}}.'}}`, a Form submit, or a
  configured choice submit can send an **ordinary user message**. Merely
  changing a control, viewing a plot, or grading a Quiz sends nothing. Never
  present a widget as a way to approve privileged work.

### A local what-if

This example changes the candidate ratio, not the underlying experiment. It
runs no command and sends no message.

```agent-ui
state ratio = 1.10;
derive meets = ratio >= 1.125;
<Card title="What if the candidate changes?">
  <Slider bind={ratio} label="Candidate ratio" min={1} max={1.25} step={0.005}/>
  <Value label="Pass threshold" value={1.125}/>
  <Text>{meets ? 'Meets the threshold' : 'Below the threshold'}</Text>
</Card>
```

JSON below describes the underlying DSL for historical documents and JSX spec objects, not a separate reply format. For all new replies use raw JSX with one Document root.
Use `type` for a node, root `document` for `state`/`derived`/`datasets`,
`{"var":"count"}` for a reference, and `{"op":"mul","args":[...]}` for a pure
expression. JSON uses snake_case field names. Structured actions use
`{"kind":"set","var":"count","value":...}`, `batch`, `edit_collection`,
`transaction`, `reset` or `send`. JSON `on_change` can use a checked assignment
map or `{"kind":"transaction","values":{...},"edits":[...]}`; `event_value` and
`event_previous` are the event-only references. Older tag and JSON syntax are
still rendered in existing history. For new replies, use a raw JSX Document. Standalone JSX snippets below illustrate components; wrap their view in Document and retain any state/derive declarations before it.

```agent-ui
{
  "type": "document",
  "state": {"count": 2},
  "children": [
    {"type": "slider", "var": "count", "label": "Count", "min": 0, "max": 10},
    {"type": "value", "label": "Squared",
     "value": {"op": "mul", "args": [{"var": "count"}, {"var": "count"}]}}
  ]
}
```

## Layout and components

| Want to show | Use |
| --- | --- |
| A visual report | Start with one unboxed `Document`. Put prose, visuals, and `Section` headings directly in its flow. Use `Card` only for an individual block that needs a frame. |
| A responsive set of tiles | `Metrics` or `Box direction="grid" minColumnWidth={150}`. Use a soft status surface such as `success_soft`, `info_soft`, `warning_soft` or `danger_soft` only when grouping adds meaning. Flat `Value` nodes do not need individual frames. |
| Text and math | `Text`, `Markdown text`, `<Math>…</Math>` for a standalone formula, `RichText` for styled runs, `Typography` for report hierarchy, `Badge`/`Callout` for presentation. `signed` colors numbers by sign, not by whether the change is good. |
| Group or progressively disclose | `Tabs bind={page}` with `Tab label value`, `Carousel bind={page}` with `Slide label value`, or `Disclosure bind={open} title`. Use stable IDs matching the initial page; only the active/open body displays. |
| Short help or a small settings overlay | `Tooltip text` wraps ordinary children; `Popover label placement` opens on click and closes on Escape or an outside press. Do not nest popovers. |
| Input or a decision | `Slider`, `Input`, `Checkbox`, `Switch`, `Radio` for descriptions, `Select` for short labels, `Button` for one clear primary action, `ChoiceCards` for an explicit choice, `Form` for a payload. |
| Visual detail | `Progress label value max`, `Metrics`, `Table`/`DataTable`, `Bars`, `Donut`, `Waterfall`, `LineChart`. Use `graphics` and `scientific` for plots, vector scenes, icons, and richer visuals. |

### Put structure beside the explanation

For a dependency or architecture relationship, label what is connected rather
than drawing decorative icons. For example, the input O fans out to four
independent branches:

```agent-ui
ui;
<Graphics layout="dag">
  <SceneBlock id="origin" tone="info">O</SceneBlock>
  <SceneBlock id="a1">A1</SceneBlock>
  <SceneBlock id="a2">A2</SceneBlock>
  <SceneBlock id="a3">A3</SceneBlock>
  <SceneBlock id="a4">A4</SceneBlock>
  <SceneConnect from="origin" to="a1"/>
  <SceneConnect from="origin" to="a2"/>
  <SceneConnect from="origin" to="a3"/>
  <SceneConnect from="origin" to="a4"/>
</Graphics>
```

Use `read_chat_skill({"section":"graphics"})` for grids, free-form vector
scenes, time-varying visuals, and bounded local simulations. Use actual node
labels and edges, not a guessed architecture.

A modern JSX `Box` accepts direct style props or a `style` object, not both.
Spacing, size, grid columns, min/max width, flex, border, radius, background,
opacity and offset can be typed expressions where supported. Row/Column `gap`
and Grid `columns` can also be reactive. Declaring a responsive grid is usually
better than fixing every tile width. A Box's static
`transition={{durationMs:220,easing:'ease_in_out'}}` animates supported frame,
opacity and offset changes through Rune; `paintSpringMs` optionally tunes the
native paint spring, not an exact timeline. Offset moves the drawing and hit
target, not sibling layout. No agent timer or repeated messages are needed.

`component Panel(title) { ... }` defines a nonrecursive template before use.
Instantiate it as `<Panel key="stable" title={expr}/>`. Local state and derived
values belong to that instance, including its full stable row ancestry.
Properties are read-only; use `global.name` to reach outer document state
explicitly if needed. Ordinary children fill `<Slot/>`; a direct
`<Fill name="header">…</Fill>` fills `<Slot name="header"/>`. Slot content
keeps its caller's lexical bindings. Slots are optional, cannot be rendered
twice, and cannot move children across a new repeat boundary. Up to eight
slots per component. Stable literal component keys must be distinct in each
compiled instance path; one literal key inside a keyed For is correct.

```agent-ui
state show = true;
component Panel(title) {
  <Card title={title}>
    <Row><Slot name="header"/></Row>
    <Slot/>
  </Card>
}
<Panel key="summary" title="Local summary">
  <Fill name="header"><Checkbox bind={show} label="Show explanation"/></Fill>
  <If when={show}><Markdown text="**Local only:** this control does not send."/></If>
</Panel>
```

## Data, tables and charts

Use a literal `Table columns rows` for small static grids, `DataTable` for
searchable/sortable records, and `For` for a repeated custom layout. The
following values are illustrative; replace them with actual observations
before calling a report measured.

```agent-ui
state ceiling = 20;
state picked = "";
collection runs = [
  {id:'base', values:{label:'Baseline', value:12}},
  {id:'next', values:{label:'Candidate', value:8}}
];
derive visible = sort_by(filter(runs, row => row.value <= ceiling), row => row.value);
<Card title="Illustrative latency">
  <Slider bind={ceiling} label="Maximum latency (ms)" min={0} max={20}/>
  <Bars title="Latency (ms)" items={visible}/>
  <DataTable each={visible} capacity={2} selection="picked"
    columns={[{field:'label',label:'Run'},{field:'value',label:'Latency',unit:' ms'}]}/>
  <Text>Selected ID: {picked}</Text>
</Card>
```

- A `collection name = [{id,values},...];` is read-only. For a mutable
  collection use `collection name = {schema:{score:'number'},capacity:4,rows:[...]};`
  (rows may be empty). The schema is fixed, and `id` is reserved outside
  `values`. Mutate with `insert(name,id,values)`, `update(name,id,values)`,
  `remove(name,id)`, `move(name,id[,beforeId])`, or `clear(name)` in a local
  handler. Use stable unique IDs instead of row indices.
- For a named collection, use `each={runs}` without capacity. It is also
  available as a read-only typed array of records in expressions. For a
  computed array, use `each={visible} capacity={N}` with a literal bound and
  text `id` (or `keyField="value"` for a different key; do not also include
  `id`). The bound key is exposed as `row.id` and can be a DataTable column.
  Invalid/duplicate IDs or overflow are diagnosed, never truncated.
- `<For each={runs} as="run">…</For>` gives a read-only row alias; use
  different aliases in nested repeats. Query row fields with `run.label`.
  DataTable `columns` are `{field,label,unit?}` records; `query`, `sort` and
  `selection` may name distinct writable text values. Inside a component,
  use `selection={bind('picked')}` for a local. Selection stores the ID;
  filtering does not silently clear or replace it. Sorting, selection and
  checked clicks use current rows, not display indices. Reordering keeps
  keyed component state; removing a mutable row clears its local state.
- Construct typed expression data with `record({id:'a',score:4})` and
  homogeneous arrays, not JavaScript object methods. Records have a fixed
  schema; `with_field(record,'field',value)` updates a same-type field in a
  new value. Use `record.field`, `rows[0].field` or `field(record,'field')`.
  `[]` is an empty numeric vector; use `typed_array('text',[])` or a nested
  type descriptor for other empty arrays. Pure helpers include `length`,
  `at`, `append`, `replace_at`, `remove_at`, `slice` (end exclusive), and
  numeric `sum`, `mean` and `dot`. `map`, `filter`, `reduce` and stable
  ascending `sort_by` use bounded lexical lambda expressions.
  JSON record wrapper: `{"record":{"id":"a","score":4}}`;
  JSON array combinator example:
  `{"each":"map","input":{"var":"rows"},"params":["r"],"body":{"op":"field","args":[{"bound":"r"},"score"]}}`.
- `Radio`/`Select` accept literal options or a typed record array with
  unique text `value` IDs, text `label`, and optional `description`.
  The bound value is the ID; filtered-out choices are retained until the
  user picks another, and a delayed click revalidates the visible list.

Charts accept a literal list or a typed record-array expression:

| Component | Input |
| --- | --- |
| `Metrics items` | `{label, value, unit?, tone?}`; value can be any displayable type. |
| `Bars items` | `{label, value:number, id?, color?}`; signed bars share one comparison scale. |
| `Donut items` | Same shape as Bars; the values must be nonnegative and total positive when nonempty. |
| `LineChart series` | `{name, values:number[], id?, color?}`; every series must match `labels` exactly. Derive labels and values from the same ordered rows. |
| `Waterfall items` | Literal `{label,value:number}` deltas; the final total is computed. |

One computed list can feed several compatible charts/tables; use `map` to
project the right fields rather than duplicating data. Typed empty chart
projections show a neutral no-data state. Stable chart IDs keep palette
assignments across reorder/filtering; an explicit opaque hex color overrides
the palette, which may collide. Do not use color as the only identifier.
Slider range/step, Progress max, plot heights, and scientific domains can be
typed expressions. Bounds are finite and increasing; a changed slider range
does not silently rewrite the saved value.

## Forms, decisions and quizzes

Define the exact outgoing payload as `fields`. The user sees the serialized
values and chooses to submit. No render, input change, or preview can submit.
When successful, the chat receives an ordinary message starting
`Form submission:` with a JSON object containing `form` and `values`.

```agent-ui
state detailed = false;
state note = "";
<Form title="Review" submitLabel="Send review" fields={[
  {name:'mode', value:detailed ? 'detailed' : 'short', label:'Mode'},
  {name:'note', value:note, label:'Review note', when:detailed, required:true}
]}>
  <Checkbox bind={detailed} label="Include a note"/>
  <If when={detailed}>
    <FieldFeedback field="note"><Input bind={note} label="Review note"/></FieldFeedback>
  </If>
</Form>
```

- Use unique stable `name` keys (letters, digits, underscore), `label` for
  readable preview text, and either `value` (a typed expression) or `var`
  (existing binding, optionally aliased by `name`). `required`, `min` and
  `max` validate the projected value. Optional
  `checks:[{valid:booleanExpr,message:textExpr}]` add bounded field rules.
- `when` omits the field from preview and payload without erasing its source
  state. Use the same condition around the editor; the Form does not infer a
  relationship to arbitrary children. A failed condition, invalid field,
  entirely inactive form, or changed/stale preview cannot submit.
- For a repeated group, project one typed array field from the same collection
  used by a keyed For. `row_checks:[{valid:form_row.note!='',message:'Write a note'}]`
  validates the **submitted** records, keyed by their unique text `id`.
  `<FieldFeedback field="reviews" rowId={run.id}>…</FieldFeedback>` displays
  that row's issues; without `rowId` it shows field-wide issues. A wrapper
  must be inside the declaring Form with exactly one direct Input, Checkbox,
  Switch, Slider, Radio, or Select. It does not create another validator.
- `ChoiceCards` groups 2–8 options for one decision. `spec` has `id`,
  `title`, `binding`, `options`, optional `description`, `layout`
  (`list`/`grid`) and `submit_label`. Single selection binds a writable text
  `var`; multiple uses `mode:"multiple"`, distinct boolean `vars` per option
  and `min`/`max`. Options use stable `id`, `title` and optional description,
  disabled and embedded image. With `submit_label` an explicit submit sends
  `{"kind":"choice_response","choice_id":"...","selected":["..."]}` in authored
  option order. Without it, the choice is local. Do not nest ChoiceCards in For.
- `Quiz` is for local practice, not secret assessment. `spec` has a title
  and 1–12 questions; each has `id`, Markdown `prompt`, 2–8 enabled
  `options`, exact `correct` IDs, optional `multiple` and `explanation`.
  Answers are in the visual source; grading does not send a chat message.

```agent-ui
{
  "type": "document",
  "state": {"mode": ""},
  "children": [{
    "type": "choice_cards",
    "spec": {
      "id": "review_depth", "title": "How much detail?",
      "binding": {"mode": "single", "var": "mode"},
      "options": [
        {"id": "brief", "title": "Brief"},
        {"id": "full", "title": "Full review"}
      ],
      "submit_label": "Send choice"
    }
  }]
}
```

## Plain reports, references and other skills

- Markdown supports GFM tables, ordinary highlighted code fences, and
  LaTeX (`$...$` inline; `$$...$$` or a `math` fence for display). Invalid
  math shows source. No HTML/JS/JAX execution. Add `file="src/main.rs"` to a
  normal code fence's info string to group consecutive named snippets into
  a collapsible stack with exact-source Copy. This does not write a file.
- A user click can follow an HTTP(S) link or reveal an existing absolute
  local path in the file manager, independent of project selection. For
  paths with spaces, use a Markdown destination such as
  `[Report](file:///C:/Work/report%20one.md)`. Relative links resolve only
  against a known current conversation workspace (selected project or
  actual managed workspace); they are never guessed from a tool's cwd.
  Use `[Report](artifact:<id>)` for a stored artifact (or its returned
  `agent-chat-artifact://<id>` URI): it opens a preview of the registered
  snapshot in the current chat, not a local path. UNC/device paths,
  automatic navigation and remote image fetch are unsupported.
- If the report is long, use an actual Markdown attachment on the supported
  route. Keep the outcome visible in plain text and avoid giant visual
  payloads. Do not fabricate a file, an image ID, a measurement or source data.
- `diff_ref` and `image_comparison` take actual authorized same-chat
  handles and must be standalone blocks. `managed_send_message` does not
  reuse these handles; use plain Markdown, a bounded inline review, or
  supported managed attachment tools instead. Do not reopen an old session
  to bypass that boundary.

Read these other sections directly by calling `read_chat_skill` with the
appropriate `section`; no repository or filesystem access is needed:

| Section | Covers |
| --- | --- |
| `graphics` | Plot, Heatmap and Parametric; vector/scene groups, accessible targets, spatial layouts, timeline and bounded local simulation. |
| `scientific` | Technical report layout, scientific labels, typography, segment bars, and native icons. |
| `diff_review` | File trees, inline diffs, benchmarks, and the inline review format. |
| `images` | Inline images, immutable attachments and same-chat comparison where supported. |
| `managed_pool` | Managed assignment, replies and attachments; source identity and permissions. |

## Validation and practical limits

- Message text: at most **64 KiB**. A normal visual block: at most **32 KiB**
  of source (also the lowered JSX budget), **128** nodes, depth **12**.
  Expanded content has additional size and work bounds. A standalone inline
  diff can use the message byte budget; this does not increase other limits.
- Up to **32** document state variables; individual text inputs are bounded
  to **1,024 UTF-8 bytes**. Structural expression arrays hold up to **64**
  entries with type, nesting, and byte limits. Named collections are also
  bounded: up to **6** datasets, **80** rows of capacity per dataset,
  **160** total, and **12** value fields per row. An oversized dataset may
  work as a direct table source but not as a projected expression array.
- Up to **12** rendered rows per For, **3** nested repeat levels, and a
  shared expanded layout budget (**256** weighted units). Nested tables
  charge their row capacity × column count. Keep keyed IDs short. An
  ordinary Table has up to **8** columns and **40** rows; a Form has
  **1–16** declared fields; Tabs/Carousel support up to **6** pages.
- Chart caps: **12** metrics, **32** bars, **8** donut slices, **12**
  waterfall deltas, **6** line series and **64** categorical labels.
  Labels, input options, plots and simulations have separate bounds.
- Static acceptance checks syntax, scope, types and bounds; it does not
  guarantee that all future user inputs can compute a valid projection.
  A type-correct runtime error (for example division by zero or a bad
  range) must surface locally instead of committing half an edit.
  See diagnostics and simplify instead of retrying the same invalid reply.
