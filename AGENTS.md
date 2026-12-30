# FormatShift — AGENTS.md

Offline, open-source desktop file converter for Windows and Linux. Rust workspace:
`crates/core` (all conversion logic, no UI imports) and `crates/app` (desktop UI).

## Hard rules

- **Clean-room.** Never copy source code, assets, icons, or branding from any
  existing converter app. All code and design must be original.
- **Offline tools + built-in update + consented runtime download.**
  Conversion and editing make no network calls; user files are never
  uploaded. The only permitted network activity is: (1) the optional,
  disable-able built-in update check (issue #12), which must never run
  during an active job; and (2) the explicit, user-initiated one-time
  download of pinned runtime binaries (FFmpeg, realesrgan — issue #17):
  only after informed consent in the UI, cancellable, SHA256-verified
  fail-closed against committed pins, downloaded from the official
  upstream distributors, stored in the user data dir, and reused across
  app updates. No telemetry, no accounts.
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

## Engineering rules from phase 1-2 review (2026-12-30)

- **Structured errors.** Core APIs return a `thiserror`-based error enum. No
  string sentinels (e.g. `e == "cancelled"`); cancellation is a dedicated
  variant.
- **No panics in library code.** No `unwrap`/`expect` in non-test core
  code; handle poisoned locks and process-wait errors as normal errors.
  Tests may unwrap.
- **Pinned binaries only.** Every downloaded binary (FFmpeg, realesrgan, ...)
  is version-pinned with a committed SHA256 verified before use; never track
  `latest`. Provide a PowerShell fetch script for Windows alongside POSIX
  ones.
- **CI at every phase boundary.** `cargo test --workspace` runs green on
  Windows and Linux in GitHub Actions before a phase is committed. Skipped
  integration samples are reported explicitly, never silently.
- **Remux before re-encode.** Probe input codecs; if compatible with the
  target container, stream-copy (`-c copy`) instead of re-encoding.
- **Cancellation everywhere.** Long-running jobs (including image/PDF work)
  check cancellation between units of work, not only FFmpeg jobs.
