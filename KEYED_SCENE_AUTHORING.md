# Keyed scene authoring — v0.67.0

The owner wants compact, natural scientific UI with native interaction. v0.66 made repeated mixed scene subtrees data-driven but read-only. This iteration removes that restriction for explicitly keyed repeats and also corrects the stale state evaluation path of ordinary graphics. No new renderer, interpreter, storage schema, or Rune dependency revision.

## Authoring

```jsx
state bits=[1,0,1,1,0,1,0,0,1];
<Graphics centered={true}>
  <SceneGroup each={bits} capacity={9} as="bit" indexAs="i" key={i} columns={3} cellSize={[56,44]}>
    <SceneBlock id="bit" fill={bit==1 ? '#173a34' : '#20252d'} onClick={()=>setBits(replace_at(bits,i,1-bit))}>{bit}</SceneBlock>
  </SceneGroup>
</Graphics>
```

This is six physical lines; adding the metric and reset control gives the complete ten-line native fixture `tests/fixtures/v67_keys/matrix.jsx`. It has no manually authored position, canvas dimensions, or generated per-cell event handlers. The numeric key is appropriate because matrix positions are identities. For records that can move, use `key={item.id}`, not their array positions. `interactive.jsx` contains a filterable, sortable set of three record-driven cells and three state assignments in a single click.

## Common typed identity and event pipeline

- `GroupRepeat.key` is optional and lexical: source in outer scope, key in per-item scope. Static type is text or number; runtime accepts nonempty text (≤80 UTF-8 bytes) or integral numbers in safe range subject to existing numeric expression bounds. Sibling keys are checked even for invisible items. Nested groups have independent sibling scopes. All repeated ancestors of interactive shapes require a key. Unkeyed groups are still read-only. Declared capacity products and computation budgets remain authoritative; key evaluation is charged per possible instance. Key dependencies are included in pure scene memoization, with lexical aliases excluded.
- `SceneLeaves` supplies the group key path, resolved transform and current lexical values to each shape. Authored shape IDs remain globally unique per Graphics. Type-tagged, length-delimited ancestry plus optional primitive-repeat index gives a stable, opaque instance selection ID. Old non-grouped selection IDs remain unchanged. The user-facing row ID can be stored in an ordinary state variable instead of parsing opaque selection IDs.
- `project_shapes` resolves shape geometry, transforms, paint, visibility and hit geometry once for a given projection. Both native rendering and current-event revalidation call it. Existing topmost interactive-target semantics remain (noninteractive shapes do not consume picking); no new vector backend.
- The ordinary scene path no longer evaluates handler RHS during rendering. On primary pointer-down Rune records the interactive ID (not the updates); release must hit the same ID in the rendered scene and in a new projection using `ControlEventContext.current`, including derived values and lexical guards. Changes to values while the same identity remains under the pointer use current values. A moved/replaced/hidden target cannot accidentally activate a different record. State assignments and optional selection are committed together through the existing checked mutation path; errors leave state unchanged. A transient press capture is removed on release, reset, visibility loss or message pruning. No persistent gesture state. Simulation events retain their existing specialized path.

## Evidence and limits

- 230 headless and 302 desktop tests passed, with 2/4 ignored; locked offline Linux build PASS. New headless tests assert exact JSX/JSON AST equality, nested identity and key validation, and compile both fixtures. Desktop tests assert length-delimited IDs, current-record values, stale geometry rejection, key memo dependencies, and a real Rune Runtime held-pointer reorder. The first targeted invalid-literal fixture was corrected because the normal expression engine rejects that oversized literal before group projection. A full desktop compilation was interrupted by a command timeout; the final repeat completed successfully.
- `tests/ui_gallery_v67.py`: disposable real MCP and native Rune/X11. Physical clicks on record cells, actual Reverse/Filter/Show all controls, final selected ID a with total 24 and three clicks, exact SQLite state after restart. Matrix: two physical cell clicks change bits `[1,0,1,1,0,1,0,0,1]` → `[1,1,1,1,0,1,0,0,1]` → `[1,1,1,1,0,1,0,0,0]`; final state restored after restart. Both fixtures captured at 1400 and 720px. No user DB/project opened.
- Held pointer reorder is verified in Rune Runtime, not repeated using an OS-level concurrent state injection. Native ordinary clicks separately verified. No claim of independent first-pass model generation, actual token/time savings, performance improvement, Windows or Sol acceptance for this feature. No responsive grid reflow or text-aware diagram sizing yet. Graphic clicks support state assignments (including typed arrays) but not the ordinary controls' collection edit steps; no per-instance mutable local scene state, per-shape keyboard focus, reactive topology or cross-group links. Selection key reuse intentionally represents the same identity.
