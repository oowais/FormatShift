# FormatShift — AGENTS.md

Offline, open-source desktop file converter for Windows and Linux. Rust workspace:
`crates/core` (all conversion logic, no UI imports) and `crates/app` (desktop UI).

## Hard rules

- **Clean-room.** Never copy source code, assets, icons, or branding from any
  existing converter app. All code and design must be original.
- **Offline only.** No network calls in the app itself, no telemetry, no accounts.
- **Originals are never modified.** All output goes to a user-chosen folder;
  never overwrite an input file; append `-1`, `-2`, ... on name collisions.
- **Never commit, push, or merge without explicit user approval.**
- No Mistral attribution in commit messages.

## Workflow

- The build spec (provided by the user) defines 7 phases; work phase by phase
  and commit at each phase boundary (only with approval).
- Run `cargo test --workspace` before every commit; keep tests green on
  Windows and Linux.
- Use PowerShell syntax for any commands given to the user on Windows.

## Architecture constraints

- All 53 tools are declarative definitions in `crates/core/src/registry.rs`;
  the UI is generated from the registry. Adding a converter = adding a definition.
- FFmpeg is driven as a bundled binary via `std::process::Command` — no FFI bindings.
- `crates/core` must not depend on any UI crate.
- Errors surface as readable messages, never panics.
