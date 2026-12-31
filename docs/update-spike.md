# Windows auto-update spike (issue #12)

Status: evaluation complete, **implemented** (see "Outcome" at the
bottom). The original recommendation below is kept for the record.

Context: the build spec's section 10 listed auto-update servers as out of
scope. On 2026-12-30 the maintainer overrode that for **installed Windows
builds** (issue #12): an optional, disable-able update check against
GitHub Releases is in scope. Conversion and editing remain fully offline;
no telemetry or accounts are permitted under any option. Linux/macOS
update mechanisms are out of scope for this issue. Recorded in
`docs/decisions.md`.

Requirements drawn from the issue:

- Check without blocking startup; download in the background.
- Verify with HTTPS **and** a cryptographic signature pinned to a public
  key shipped with the app.
- Never interrupt an active job; install only on user-chosen restart.
- Failure keeps the current version working + manual download link.
- Visible setting + manual "Check for updates"; no analytics.
- Avoid inventing a custom update protocol or cryptographic scheme.
- Portable/ZIP builds documented as manual-update (or safe helper).

## Options evaluated

### WinSparkle — recommended for this issue's Windows scope

- Appcast XML feed (Sparkle format) — can be hosted as a release asset on
  GitHub Releases, no server of our own.
- Since 0.9, enclosures carry **EdDSA (Ed25519) signatures** verified
  against a public key embedded in the app — a native, exact match for
  "signature pinned to a public key shipped with the app". Signing is
  done offline with `winsparkle-tool`; the private key lives on a
  maintainer machine or in protected CI secrets, never in the repo.
- Defer-until-restart semantics via its API; no telemetry; MIT license.
- Windows-only — matches this issue's scope.
- Integration cost: it is a C library, so a Rust app needs a small FFI
  layer (the community `sparkle-updater` crate, MIT, wraps WinSparkle and
  Sparkle — its maintenance state must be verified during implementation)
  or a tiny helper process. It also wants a window handle (HWND) for its
  UI; GPUI native windows provide one on Windows. This FFI tradeoff is
  distinct from the media engine's "spawn binaries, no FFI" rule, which
  was scoped to FFmpeg robustness.

### Velopack — strategic alternative, not for this issue as written

- MIT, successor to Squirrel.Windows; delta updates; per-user installs
  without admin rights.
- The Rust SDK is now officially supported and cross-platform
  (Windows/macOS/Linux) — attractive long-term, and it can update Linux
  AppImages, which synergizes with issue #13.
- However, package verification is SHA-256 based and there is **no native
  pinned-public-key feed signature**; meeting this issue's signature
  requirement would need a custom signing layer — exactly the custom
  cryptographic scheme the issue says to avoid.

### MSIX — rejected for a free OSS project

- Windows performs check/download/verify natively via an `.appinstaller`
  file (zero custom protocol), but packages must be Authenticode-signed
  with a **paid code-signing certificate**, updates UX is OS-controlled,
  and broad file access needs the `runFullTrust` capability. Poor fit for
  a free, offline-first converter.

(Squirrel.Windows was also considered and dismissed: legacy, superseded
by Velopack.)

## Recommendation

Adopt **WinSparkle** for issue #12's Windows scope: it is the only
option that natively satisfies pinned-public-key (Ed25519) signatures
without custom crypto and without a paid certificate, and its appcast can
live on GitHub Releases. Revisit Velopack later if a single cross-platform
updater (Windows + Linux AppImage) is wanted, accepting a custom
feed-signing layer at that point.

## What remains (blocked on later phases)

- **Phase 6 (app UI):** settings toggle for update checks, manual
  "Check for updates" action, release-notes display, defer/restart UX,
  and the guarantee that active jobs are never interrupted.
- **Phase 7 (release CI):** versioned Windows installer, appcast
  publishing, offline/CI-secret signing-key handling, and the automated
  tests rejecting tampered, unsigned, corrupt, and wrong-version packages
  (written against the WinSparkle appcast format once adopted).
- **Repo rule amendment (applied 2026-12-30 with maintainer approval):**
  `AGENTS.md` now reads "Offline tools + built-in update" — conversion
  and editing make no network calls; the only permitted network activity
  is the optional, disable-able built-in update check (issue #12), which
  must never run during an active job; no telemetry, no accounts.

## Sources

- WinSparkle: https://winsparkle.org/ · https://github.com/vslavik/winsparkle
- sparkle-updater (Rust FFI crate): https://github.com/hankbao/sparkle-updater
- Velopack: https://velopack.io · https://docs.velopack.io · https://github.com/velopack/velopack
- MSIX: https://learn.microsoft.com/windows/msix/

## Outcome (implemented 2026-12-31)

The WinSparkle-FFI plan was dropped during implementation when the
authoritative docs showed a hard constraint: **WinSparkle always shows
its own native "update available" dialog** — even
`win_sparkle_check_update_without_ui()` is documented as "not
completely UI-less", and its callbacks are observational only. The
maintainer's chosen UX (a small in-app chip, no popup) is therefore not
achievable with WinSparkle driving the check.

The maintainer chose **Option B: a custom Rust client, no WinSparkle
DLL** — with the same standard appcast format and the same Ed25519
scheme, so no custom protocol or cryptography is invented:

- `core::update` parses the appcast, compares versions (downgrades
  rejected), filters platforms, fetches over HTTPS only, downloads with
  progress/cancellation, and verifies the Ed25519 enclosure signature
  fail-closed against the pinned public key. Test vectors are
  cross-validated against the official `winsparkle-tool`.
- `appmodel::update` holds the state machine (chip, download, ready,
  failed) with background tasks; the view renders the chip, update
  dialog and settings dialog. All updater network activity is gated on
  no active conversion jobs.
- CI still uses the official `winsparkle-tool` (pinned, SHA256-verified)
  to **sign** each release's installer; the private key lives only in
  the `UPDATE_SIGNING_KEY` Actions secret. The release cross-checks the
  signature against the app's pinned public key and aborts on mismatch.
- User-facing documentation: `docs/update.md`.
