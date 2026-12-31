# Architecture — client boundary and swappable UI

Phase 6 decision record. Satisfies the issue #11 boundary criteria and
documents how the UI framework can be replaced later.

## Layers

```
┌──────────────────────────────────────────────┐
│ View crates        crates/app (GPUI today)   │  replaceable
│                   (egui / Flutter / … later) │
├──────────────────────────────────────────────┤
│ App model          crates/appmodel           │  stable contract
│                   (zero UI imports)          │
├──────────────────────────────────────────────┤
│ Core               crates/core               │  headless, portable (#11)
│                   registry · engine · tools  │
└──────────────────────────────────────────────┘
```

- **crates/core** — headless library: tool registry, option schemas,
  job engine, all conversion/editor/metadata/frames/upscale logic,
  cancellation, progress events, structured errors. Zero UI-framework
  dependencies; no window/widget types in its public API. Guarded in CI
  (`ci.yml` fails if a UI framework enters `cargo tree -p
  formatshift-core`).
- **crates/appmodel** — all client-side state and behavior: search and
  category filtering, tool selection, option defaults + overrides, job
  submission (single and multi-input), folding engine events into
  displayable job state. Depends only on core; no UI imports, guarded
  the same way. This crate is the **swappable-UI seam**.
- **View crates** — render the model and forward user intent into it.
  `crates/app` is the GPUI Kit view today (issue #20): all GPUI access
  goes through the `gpui_kit` facade (exact-pinned 1.2.0, one
  `gpui 0.3.0` runtime — guarded in CI). `gpui` remains a
  dev-dependency only, because gpui-macros attribute expansions emit
  `::gpui::` paths. Replacing the UI means writing a new view crate
  against appmodel + core; core and appmodel do not change.

## View layer today (issue #20)

- **Hosting**: `gpui_kit::application` + `open_window` wrap the view in
  Kit's `Root` (dialogs, sheets, notifications).
- **Shell**: Kit `ResizablePanelGroup` (sidebar / center / conditional
  inspector); panel widths live in a `ResizableState` entity observed
  by the view. Sidebar 48–280px with a 48px icon rail below 200px;
  inspector 320–480px, both persisted.
- **Navigation**: Kit `Sidebar` + `SidebarGroup` + `SidebarMenu`
  (keyboard contract included); Ctrl+B bubbles to a view handler.
- **Command palette**: Ctrl+K opens Kit `Command` in a modal overlay;
  entries build from the registry, grouped by category, with format
  keywords; Enter fires the SelectTool intent.
- **Format picker**: two Kit `Combobox` fields (From input formats → To
  valid outputs); the cascade and tool selection run in `subscribe_in`
  handlers in `AppView::new`.
- **Controls**: Kit `Button`, `Switch` (bool options write through
  `AppModel::set_option`), `Label`, `Kbd`, `Tooltip`. Kit `Badge` was
  evaluated and skipped (corner-overlay only, no inline fit).
- **Theming**: `ui::theme::apply_kit_theme` maps the semantic palette
  onto Kit's global `ThemeColor` at startup and on every theme toggle
  (Kit defaults to light mode). WCAG contrast tests cover our tokens;
  a headless test covers the mapping.
- **Tests**: headless `gpui::test` view tests (picker cascade, theme
  mapping, palette state) via `gpui-kit/test-support` as a
  dev-dependency; keyboard/focus/resize interaction is covered by
  Kit's own component tests plus manual review.

## Issue #11 boundary (desktop today, Android later)

Core's public API is UI-neutral and sufficient for an independent client
to drive the complete job lifecycle: `tools()`/`tools_by_category()`/
`find_tool()` for listing, `OptionSpec`/`option_default` for schemas,
`Engine::submit`/`submit_multi`/`cancel` for jobs, `EngineEvent` for
progress, structured `Error` for failures. Boundary DTOs (Tool,
OptionSpec, OptionValue, JobView-style state, EngineEvent) are plain
data — serializable for a future UniFFI/JNI/flutter_rust_bridge binding
(binding choice is deferred to the Android spike, per #11).

Platform assumptions that a mobile port must revisit (porting risks,
explicitly recorded per #11):

- **Process spawning:** FFmpeg/ffprobe/realesrgan run as desktop
  binaries via `std::process::Command` (binary discovery: env override
  → system PATH → per-user runtime dir, issue #17). Android may require
  ABI-specific shared libraries and JNI/library-based execution instead;
  the core boundary must not make that impossible. Today the spawning
  lives in `ffmpeg.rs` / `tools/upscale.rs` behind small function
  surfaces, which is where an Android executor would plug in.
- **Files and lifecycle:** inputs are ordinary filesystem paths today;
  Android needs content-URI/scoped-storage adapters, app-owned
  cache/output directories, and cancellation when the app is paused.
- **Device variability:** arm64-v8a packaging, download size, Vulkan
  availability — AI upscaling already reports a clear `Unsupported`
  error when no Vulkan device exists, which is the required fallback
  behavior on unsupported devices.
- **Distribution:** FFmpeg/ncnn build configurations and licensing need
  review before any Android release.

The desktop adapter preserves current behavior: runtime discovery
(env override → system PATH → per-user runtime dir, issue #17) and
process spawning exactly as shipped in phases 1–5.

## Revisit rule

GPUI stays unless the UI spike hits real blockers (per maintainer
instruction). The seam above means a switch never requires rewriting
core or appmodel — only a new view crate.
