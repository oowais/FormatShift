# Interaction Contracts

Defined before component work (issue #20 item 7) so the GPUI Kit phase
(items 9–13) implements against a stable contract instead of inventing
behavior twice. Status marks: **implemented** / **planned** (with the
step or issue that delivers it).

## Actions

| Action | Trigger | Status |
| --- | --- | --- |
| `SelectTool` | click a tool card; sidebar Editors/Utilities rows; Enter/Space on the focused nav row | implemented |
| `SetCategory` | sidebar Convert rows (All tools, Video, Audio, Image, Documents) | implemented |
| `OpenSearch` | Ctrl+K | planned — command palette (Kit phase, item 12) |
| `CloseInspector` | Escape, or deselecting the tool | planned — palette / wiring iteration |
| `ChooseFiles` | drop zone click or drag-and-drop | planned — file-picking wiring iteration |
| `ChangeOutput` | output folder row in the inspector | planned — file-picking wiring iteration |
| `StartConversion` | Convert button (inspector sticky footer) | planned — job-submission wiring iteration |
| `PickFrom` / `PickTo` | convert picker comboboxes above the grid: left = input format (type-ahead), right = outputs valid for the left selection; selecting a pair selects the tool and opens the inspector | implemented |
| `CancelConversion` | job queue cancel button | planned — job queue view |

## Keyboard

| Key | Behavior | Status |
| --- | --- | --- |
| Up / Down | move the sidebar focus row | implemented |
| Home / End | jump to first / last nav row | implemented |
| Enter / Space | activate the focused nav row | implemented |
| Ctrl+B | toggle sidebar collapse | implemented |
| Tab | focus traversal (the sidebar nav container is a tab stop) | implemented |
| Ctrl+K | open search / command palette | planned — item 12 |
| Escape | close palette, inspector, or dialog | planned |
| typing in a picker field | filters its option list (opens it); Backspace edits | implemented |
| Up / Down / Enter / Escape in a picker field | move highlight / select option / close list | implemented |

Unhandled keys in the sidebar propagate, so they still reach other
controls.

## States

| State | Where visible today |
| --- | --- |
| hover | nav rows, tool cards, buttons, inspector resize handle |
| focus | sidebar focus-row ring (keyboard nav); grid card focus planned with the palette |
| selection | soft-blue nav rows and cards, blue left indicator on nav rows |
| disabled | Convert button (until job wiring); Settings icon button (tooltip "planned") |
| loading | runtime download progress dialog + sidebar percentage |
| error | runtime download error dialog with retry; readable core errors (job queue surfacing planned) |

## Accessible names

- Icon-only controls (collapsed rail marks, runtime status dots, the
  collapse button) carry tooltips naming the control and its state.
- GPUI integrates with the OS accessibility layer (accesskit); the Kit
  migration (item 12) must preserve accessible names for icon-only
  controls.

## Persistence

**Implemented** (issue #20 item 7). What: theme, sidebar collapse,
inspector width. When saved: theme toggle, collapse toggle (button or
Ctrl+B), inspector drag end. Best-effort — a failed save never blocks
the app, and a missing/malformed file falls back to defaults.

- Windows: `%APPDATA%\FormatShift\ui-prefs.toml`
- Linux: `$XDG_CONFIG_HOME/FormatShift/ui-prefs.toml` (or
  `~/.config/FormatShift/ui-prefs.toml`)
- macOS (dormant): `~/Library/Application Support/FormatShift/ui-prefs.toml`

Format: TOML-shaped key/value lines, lenient parser — unknown keys
ignored, invalid values fall back to defaults, inspector width clamped
to 320–480 on load. The I/O lives in `crates/appmodel` (UI-free) so a
future UI swap keeps the behavior.
