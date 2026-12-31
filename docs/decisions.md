# Design Decisions

Deviations from the original build spec, with reasons. The spec is the
baseline; this file records where implementation reality required a choice.

## Phase 2 — conversion engine

### HEIC/AVIF decode via runtime FFmpeg, not `libheif-rs`

The spec proposed `libheif` (via `libheif-rs`) for HEIC. On Windows that
means a native libheif build (vcpkg/cmake toolchain), which conflicts with
the spec's own "spawn binaries, no FFI" robustness goal. FFmpeg covers
HEIC/AVIF decode, so the runtime FFmpeg binary handles it. The pinned
Windows build (`ffmpeg-2026-12-24-git-2e805fa820-full_build`) was verified
to decode HEIC and AVIF and to encode AVIF.

Correction (verified 2026-12-30 by running `ffmpeg -i` on real samples):
the pinned build has **no `heif` demuxer** — an earlier version of this
note claimed a "native HEIF demuxer", which was wrong. HEIC/AVIF files
demux through the **`mov` demuxer** (`mov,mp4,m4a,3gp,3g2,mj2`) and decode
with the **`hevc`** decoder (HEIC) / **`av1` via libdav1d** (AVIF).
`binaries/README.md` already documented this correctly.

Consequence: HEIC/AVIF tools require a runtime FFmpeg with `hevc`/`av1`
decode capability (capability-checked per tool, issue #17); a runtime
without those decoders produces a readable error message.

### Lossy WebP encode via runtime FFmpeg

The `image` crate only encodes lossless WebP. Lossy WebP (with the quality
slider) goes through the runtime FFmpeg's `libwebp` encoder. WebP *decode*
stays in the pure-Rust `image` crate.

### PDF: original writer + `hayro`, not `printpdf`/`pdfium-render`

- Image → PDF uses a small hand-rolled PDF writer (`tools/pdf.rs`): JPEG
  passthrough via `/DCTDecode`, other images as zlib-compressed RGB via
  `/FlateDecode`. No PDF library dependency, full control over output.
- PDF → image uses `hayro` (pure-Rust PDF rasterizer) instead of
  `pdfium-render`, which would require bundling a native libpdfium binary.

### HEIC test samples via `heic-rs` (dev-dependency only)

FFmpeg cannot *encode* HEIC (no HEIF muxer for HEVC), so integration tests
generate HEIC samples with the pure-Rust `heic-rs` encoder, then verify the
app decodes them with the runtime FFmpeg. `heic-rs` is a dev-dependency
only; it never ships in the app.

### `ToolKind` extended with `Image` and `Document`

The spec listed five kinds (Ffmpeg, Editor, Metadata, Frames, Upscale).
Image converters use Rust codecs (not FFmpeg args) and document converters
use the PDF writer/renderer, so two kinds were added. `OptionSpec::AspectRatio`
also gained `id`/`label`/`ratios` fields (the spec sketch only had `modes`)
so option values can be keyed and rendered generically.

### Job engine: plain threads + channels

The spec allowed "tokio or plain threads + channels"; plain `std::thread` +
`mpsc` was chosen to keep the dependency tree small. Cancellation polls a
shared flag every 50 ms and kills the child process.

## Phase 4 — privacy cleaner and video-to-frames

### HEIC lossless strip is not available yet (warns instead)

The spec lists HEIC among the strip formats but also requires warning before
proceeding when a lossless strip is not possible. FFmpeg has no HEIC muxer
(only AVIF), and hand-rolling HEIF `iloc` box surgery is error-prone, so
HEIC strip currently returns a readable "not supported, file not modified"
warning. Inspection works (kamadak-exif reads HEIF containers natively).
AVIF strip works via FFmpeg remux (`-c copy`): EXIF/XMP are separate HEIF
items, not streams, so the remux drops them while copying image data.

### Metadata inspection via kamadak-exif 0.6

kamadak-exif 0.6 reads EXIF directly from JPEG, PNG, WebP and HEIF
containers, so inspection needs no per-format EXIF plumbing. PNG text
chunks (tEXt/iTXt/zTXt) and XMP presence are detected with small
hand-rolled parsers. MP4/MOV tags come from ffprobe.

### Lossless strippers are hand-rolled and byte-verified

JPG (segment rewrite), PNG (chunk filter) and WebP (RIFF chunk filter with
VP8X flag clearing) strippers are original implementations; tests prove
losslessness by byte-comparing scan data / IDAT / image chunks and decoded
pixels before and after.

## Hardening pass — engineering rules from the phase 1-2 review

Implemented as its own commit after the reviewer added rules to AGENTS.md:

- **Structured errors**: all core APIs return `error::Error` (thiserror
  enum); cancellation is `Error::Cancelled`, never a string sentinel.
- **No panics in library code**: poisoned locks are recovered
  (`into_inner`), process-wait and pipe errors are returned, `demultiply`
  returns a Result. Verified by grep: zero `unwrap`/`expect` outside
  `#[cfg(test)]`.
- **Pinned binaries**: Linux pinned to BtbN `autobuild-2026-12-29-12-42`
  (SHA256 committed), macOS to evermeet 9.1 (SHA256 computed from the
  pinned archives, committed); added `fetch_binaries.ps1` for Windows.
  Scripts fail closed on hash mismatch.
- **CI**: `.github/workflows/ci.yml` runs `cargo test --workspace` on
  windows-latest and ubuntu-latest, fetching pinned FFmpeg first.
- **Remux before re-encode**: `ffprobe` stream probing +
  `convert::plan_remux` decide stream-copy vs re-encode per tool; proven by
  a test comparing stream MD5s (remux identical, re-encode different).
  `mp4-to-avi` is excluded (its purpose is legacy re-encoding).
- **Cancellation everywhere**: image, document, editor, metadata and frames
  jobs check the cancel flag between units of work (pages, frames,
  decode/encode steps), not only FFmpeg jobs.

## Phase 5 — AI upscaler

### Model weights verified across two independent mirrors

The canonical Real-ESRGAN ncnn weights have no official 2026 distribution
point. The pinned weights were downloaded from two independent mirrors
(Hugging Face `edgetools/realesrgan` and GitHub
`hieutbui/realesrgan-ncnn-vulkan`, a preserved copy of the original repo)
and agreed byte-for-byte; the SHA256 is verified on every fetch. A
functional test (smooth gradient stays smooth after 2x) guards against
plausible-but-wrong weights. Full provenance notes in THIRD-PARTY.md.

### Vulkan-only: no CPU fallback

The spec asked for a CPU fallback with a notice when no Vulkan device is
present. realesrgan-ncnn-vulkan has no CPU mode, so the driver returns a
readable "needs a Vulkan-capable GPU" error instead. A CPU build could be
added later if one becomes available.

### Upscale runs last in the image resizer

Order in the image resizer: decode → scale/aspect → AI upscale (2x/4x) →
encode. The driver sets the child's working directory to the binary's
folder so the `models/` directory next to the binary resolves; cancellation
kills the child and removes partial output.

## Phase 6/7 planning — optional update checks (issue #12)

The spec's section 10 listed auto-update servers as out of scope. On
2026-12-30 the maintainer overrode that for installed Windows builds:
an optional, disable-able update check against GitHub Releases is now in
scope. Conversion and editing remain fully offline; no telemetry or
accounts are permitted. The framework evaluation and recommendation
(WinSparkle) live in `docs/update-spike.md`. The `AGENTS.md` rule was
amended with maintainer approval on 2026-12-30 to "Offline tools +
built-in update" (conversion/editing offline; only the optional,
disable-able update check may use the network; no telemetry).

## Phase 7 — Windows installer: Inno Setup 7, not NSIS or Velopack

NSIS was tried first and rejected by the maintainer (old-style wizard
UI). Velopack was evaluated next (one-click per-user install plus a
built-in update feed) but rejected: its GitHub-Releases distribution
model requires users to download **both** `Setup.exe` and the `.nupkg`
into the same folder before installing, which the maintainer found
unacceptable. Final choice: **Inno Setup 7.1.1** (pinned, SHA256-verified
in CI, silent-installed on the runner) with the modern wizard style,
per-user install (`PrivilegesRequired=lowest`,
`%LocalAppData%\FormatShift` — no admin prompt), a single `Setup.exe`
download, plus a portable ZIP. Consequence for issue #12: the installer
comes with no update feed, so the update spike's WinSparkle
recommendation stands (or revisit a Velopack updater-only integration
later).

## Issue #17 — runtimes downloaded on first use, not bundled

The spec had FFmpeg and realesrgan-ncnn-vulkan bundled into installers.
The maintainer reversed this (2026-12-30): releases ship **only the app
EXE** (~166MB installer → a few MB); the runtimes are downloaded once,
with explicit user consent, on first use. Rationale: the app has a
handful of users, so a one-time download is acceptable, and not
redistributing FFmpeg keeps GPL conveyance with the original
distributors.

Design:

- **Resolution order** (`core::runtime`): `FORMATSHIFT_FFMPEG_DIR` /
  `FORMATSHIFT_UPSCALER_DIR` env override → system PATH → per-user
  runtime dir (`%LocalAppData%\FormatShift\runtime` on Windows,
  `~/.local/share/FormatShift/runtime` on Linux). The old walk-up from
  the executable (bundled dir) was removed. Downloaded binaries persist
  in the user data dir across app updates.
- **Per-tool capability probing**: each tool declares required
  demuxers/decoders/encoders/muxers/filters; the engine resolves a
  runtime per job and fails with a readable `RuntimeRequired` error
  listing what is missing. Probe results are cached per (path, version).
- **Download manager** (`core::dl`): pinned upstream URLs + SHA256
  consts (gyan.dev full_build.7z on Windows, BtbN tar.xz on Linux,
  evermeet on macOS; realesrgan zip + model weights from the
  HuggingFace/GitHub mirrors). Fail-closed hash verification, `.part`
  + rename atomic install, cancellation between 64KB chunks, archive
  extraction in-process (sevenz-rust2 / lzma-rust2 / zip / tar — no
  external tools). TLS via ureq + rustls **ring** provider (aws-lc
  needs cmake, avoided).
- **Consent UX** (appmodel + GPUI view): sidebar runtime status card;
  overlay dialog with Confirm (what/where/why) → Progress (cancellable,
  percent) → Error (readable message + retry). No network access
  happens without the user pressing Download.
- **Legal model**: the app downloads from the original distributors
  "like a browser"; gyan.dev/BtbN/evermeet remain the GPL conveyors of
  FFmpeg, so FormatShift never conveys FFmpeg binaries itself and ships
  no FFmpeg source offer. See THIRD-PARTY.md.
- **CI/dev still use the fetch scripts** in `binaries/` via the env
  overrides; release workflows no longer fetch or stage binaries.

## Issue #20 — UI redesign on GPUI Kit

The UI was rebuilt (blue semantic tokens, graphite dark palette chosen
by the maintainer over a deep-navy candidate, responsive shell) and then
migrated component-by-component onto **GPUI Kit 1.2.0** (exact-pinned,
official GPUI 0.3.0 backend; GPUI Fast not enabled). Decisions of note:

- **Facade-only dependency**: all view code imports `gpui_kit::*`; the
  direct `gpui`/`gpui_platform` dependencies were removed. `gpui` stays
  as a dev-dependency because gpui-macros attribute expansions
  (`#[gpui_kit::test]`) emit `::gpui::` paths — same exact version, so
  CI guards a single `gpui v0.3.0` runtime.
- **Kit theme vs our tokens**: Kit defaults to light mode, which painted
  a white resize divider on the dark UI. `apply_kit_theme` switches
  Kit's mode and maps our semantic palette onto `ThemeColor` at startup
  and on every toggle; mode loads replace colors, so overrides go in a
  second `Theme::update`.
- **Panel-owned widths**: Kit Sidebar's own collapse animation conflicts
  with resizable-panel widths, so the sidebar uses a non-pixel width
  (skipping the animation wrapper) and collapse is driven through the
  panel state — 48px rail (Kit's `COLLAPSED_WIDTH`), drag release below
  200px snaps to the rail.
- **Badge evaluated, not adopted**: Kit `Badge` is a corner-overlay
  notification badge; our count badges and status dots are inline row
  elements, so no migration without breaking layout.
- **Placeholders marked as coming**: the inspector drop zone and output
  destination are visible but unwired (maintainer choice); real file
  picking and job submission are a separate iteration. `AppModel`
  already exposes `submit`/`set_output_dir` for that wiring.

## Issue #12 — Windows updater (custom chip client)

- **Custom Rust client, no WinSparkle DLL** (maintainer choice after the
  spike): WinSparkle always shows its own native update dialog and
  cannot be made popup-free, which conflicts with the wanted in-app
  chip. The client speaks the *standard* Sparkle appcast format and
  *standard* Ed25519 enclosure signatures — no custom protocol or
  crypto; `winsparkle-tool` remains the reference implementation and
  signs releases in CI. See `docs/update-spike.md` "Outcome".
- **Fail-closed verification**: HTTPS-only feed/download, Ed25519
  verified against the pinned `UPDATE_PUBLIC_KEY` before the file gets
  its final name, length and file-name checks, downgrade and
  wrong-platform rejection. Test vectors cross-validated with the
  official tool.
- **Key custody**: private key generated locally by the maintainer
  (`packaging/generate-update-key.ps1`), stored only as the
  `UPDATE_SIGNING_KEY` Actions secret; only the public key is committed.
  CI aborts a release on missing secret or secret/pubkey mismatch.
- **Job-gated network activity**: check, download and install are all
  no-ops while a conversion job runs (repo rule); install additionally
  requires a verified package and quits the app so the installer can
  replace it.
- **Windows only**; portable ZIP and Linux update manually, documented
  in `docs/update.md`.
