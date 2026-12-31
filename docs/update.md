# Windows updates (issue #12)

Status: implemented. Windows only — Linux (AppImage) and the portable
ZIP update manually (see "Recovery and manual updates" below).

## What the user sees

- On startup (Windows only, enabled by default) the app checks for
  updates silently in the background; startup is never blocked. While
  the app stays open it re-checks every 6 hours (`UPDATE_CHECK_INTERVAL`
  in `crates/appmodel/src/update.rs`), and only when no update flow is
  in progress and no conversion is running.
- When a newer version exists, a **chip** appears in the sidebar footer
  ("Update 0.2.0"). Clicking it opens the update dialog: version,
  release-notes link, **Later** / **Download**.
- The download runs in the background with cancellable progress. The
  package is verified before it is accepted (below); then the dialog
  offers **Install & Restart**, which launches the installer and quits
  the app so the installer can replace it. The installer relaunches
  FormatShift when it finishes — including in the silent mode the
  updater uses (the Inno script deliberately omits `skipifsilent`).
- **Install, download and check are all disabled while a conversion job
  is running** — updates never interrupt active jobs (repo rule).
- Any failure keeps the current version fully working and offers
  **Retry** plus a link to the releases page for a manual download.
- The gear icon opens **Settings**: auto-check toggle (persisted),
  current version, live update status, and a manual **Check now**.

## Security model

- **Feed**: HTTPS only — plain-HTTP feed or download URLs are refused.
  The feed is the `appcast.xml` asset of a fixed rolling `appcast`
  release, served at
  `https://github.com/oowais/FormatShift/releases/download/appcast/appcast.xml`;
  responses are capped at 4 MiB. The rolling release (not
  `releases/latest`) is deliberate: `latest` 404'd the feed whenever the
  AppImage workflow published a release before the Windows workflow had
  uploaded its appcast (found on v0.1.6). The Windows workflow rolls the
  feed forward only after the versioned release is fully published, so
  the enclosure URL never 404s either.
- **Package**: every installer carries an **Ed25519 signature**
  (`sparkle:edSignature`, base64, over the installer bytes) in the
  standard Sparkle/WinSparkle appcast format. The app verifies it
  against the public key pinned in `crates/appmodel/src/update.rs`
  (`UPDATE_PUBLIC_KEY`) **before** the downloaded file appears under
  its final name; the partial `.part` file is deleted on any failure.
- **Fail-closed**: unsigned, tampered, corrupt, wrongly-keyed and
  wrong-version (equal/older) packages are all rejected — covered by
  unit tests whose vectors were generated and cross-validated with the
  official `winsparkle-tool` (the same tool CI signs with).
- **No custom cryptography**: the format and the Ed25519 scheme are the
  standard Sparkle ones. What is custom is only the *client* — implemented
  in Rust (`core::update`) instead of linking WinSparkle, because
  WinSparkle always shows its own native update dialog and cannot be
  made popup-free (see `docs/update-spike.md` for the evaluation).
- Downloads also enforce a safe file name (no path traversal) and the
  expected length when known.

## Key handling (maintainer only)

1. Generate the key pair locally:
   `powershell -File packaging/generate-update-key.ps1`
   (downloads the pinned, SHA256-verified WinSparkle 0.9.4 tools and
   runs `winsparkle-tool generate-key`).
2. The **private key** file (default
   `%USERPROFILE%\FormatShift-update-key-private.txt`, outside the repo;
   `*update-key-private*` is gitignored):
   - store its **contents** as the `UPDATE_SIGNING_KEY` GitHub Actions
     secret (repo Settings → Secrets and variables → Actions);
   - keep a backup in your password manager.
   - never commit it, never paste it into chat or issues.
3. The **public key** it prints is safe to share: pin it in
   `UPDATE_PUBLIC_KEY` in `crates/appmodel/src/update.rs`.

Losing the private key means future updates cannot be signed for
existing installs. Rotating keys requires shipping an app update
signed with the old key first (the app only trusts the pinned key).

## Release pipeline (CI)

`release-windows.yml` (tag pushes `v*`, tag must match the workspace
version):

1. Builds the release binary and compiles the Inno Setup installer.
2. **Sign installer and build appcast** (tag only):
   - refuses to run without the `UPDATE_SIGNING_KEY` secret;
   - downloads the pinned, SHA256-verified `winsparkle-tool` and signs
     `FormatShift-<ver>-Setup.exe` (private key written to a runner-temp
     file, deleted immediately after signing);
   - **cross-checks** the signature against the `UPDATE_PUBLIC_KEY`
     pinned in the app source — a secret/key mismatch aborts the
     release rather than publishing an update users cannot verify;
   - generates `appcast.xml` via `packaging/new-appcast.ps1`
     (version, release-notes link, enclosure URL + length,
     `sparkle:os="windows-x64"`, installer arguments
     `/SILENT /SP- /NOICONS`, `sparkle:edSignature`).
3. Publishes everything, including `appcast.xml`, as release assets.
4. **Update rolling appcast feed** (tag only): `gh release upload
   appcast appcast.xml --clobber` — overwrites the rolling feed only
   now that the versioned release (and its installer) exists. Fails
   loudly if the rolling release is missing.

To cut an update release: bump the workspace version, commit, tag
`v<version>`, push the tag. The previously released version's users
will see the chip on their next startup.

## Privacy

The only network activity is the optional update check: one GET of the
appcast (startup, periodic, or manual) and, after the user presses Download, one
GET of the installer — both to `github.com`, with a plain
`FormatShift-update-check` / `FormatShift-update-download` User-Agent.
No telemetry, no accounts, no analytics, no crash reporting. Conversion
and editing remain fully offline. Updater network activity never runs
during an active conversion job.

## Recovery and manual updates

- **Failed check/download**: the current version keeps working; Retry
  in the dialog, or download the installer manually from the
  [releases page](https://github.com/oowais/FormatShift/releases).
- **Portable ZIP**: manual update only — download the new ZIP and
  replace `formatshift.exe`. There is no built-in check for portable
  builds' zip variant; the installed (Inno) build is the one that
  receives signed updates.
- **Linux / AppImage**: manual update only — download the new AppImage
  from releases. The updater is compiled out off Windows
  (`cfg!(windows)` gate on checks; install is `#[cfg(windows)]`), so
  the chip never appears there.
- **Runtimes survive updates**: FFmpeg and the AI upscaler live in the
  per-user data directory (issue #17), not next to the exe, so they
  persist across app updates and re-installs.
- **Bad update**: re-download the previous installer from the releases
  page and run it; user settings and runtimes are unaffected.
