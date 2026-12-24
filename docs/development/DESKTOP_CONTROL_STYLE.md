# Desktop button style

Production desktop controls use `src/ui/action_style.rs`. These are desktop chrome styles, not an instruction to restyle diagrams or interactive documents.

| Family | Component / policy |
|---|---|
| Neutral and primary text actions | `text_button`: agent launch/session actions, settings/Codex MCP, project actions and artifacts export. |
| Destructive confirmation | `danger_surface`, `danger_button`: applied at the actual confirmation, not inherited by neighboring actions. Danger items in contextual menus keep Rune Kit's native menu role and danger treatment. |
| Header, toolbar and icon-only | `toolbar_button` via `Icon::button*`: shared hit target, radius, hover and press. Header active background and focus remain explicit. |
| Choices and toggles | `choice_button` and `ChromeControl::chrome_choice`: real checkbox, combo or option semantics; the owner retains selection and disabled policy. |
| Timeline, composer, search, history, sidebar, pass and file rows | `ChromeControl` plus named hover skins. Existing layout, labels, focus, selection and click routing are retained. Apply a filled surface only when a control needs one, not automatically to every hit target. |
| Authorization prompt | `owner_confirmation`: preserves the deliberately larger trusted local control geometry. |
| Plan | `inline_disclosure` and compact action/confirmation surfaces; fixed single-line criteria with explicit expansion of the individual description. |

Disabled behavior remains Rune's native `.disabled(../..)` and the existing feature permissions. Do not simulate it by recoloring a still-interactive control. Preserve the observed focus and keyboard contract when migrating a control.

Exclusions: embedded Rich UI buttons/forms/quizzes and visual actions keep their renderer and Rune Kit skins; user-generated diagrams, links, markdown, text inputs, scrollbars, native window/file dialogs and platform credential prompts are not application buttons. Tab/menu selection uses built-in Rune/Rune Kit controls, not a bespoke button with an invented role.
