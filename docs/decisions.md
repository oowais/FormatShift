# Design Decisions

Deviations from the original build spec, with reasons. The spec is the
baseline; this file records where implementation reality required a choice.

## Phase 2 — conversion engine

### HEIC/AVIF decode via bundled FFmpeg, not `libheif-rs`

The spec proposed `libheif` (via `libheif-rs`) for HEIC. On Windows that
means a native libheif build (vcpkg/cmake toolchain), which conflicts with
the spec's own "spawn binaries, no FFI" robustness goal. FFmpeg's native
HEIF demuxer (in current git master builds) decodes both HEIC and AVIF, so
the bundled FFmpeg binary covers it. The pinned Windows build
(`ffmpeg-2026-12-24-git-2e805fa820-full_build`) was verified to decode
HEIC and AVIF and to encode AVIF.

Consequence: HEIC/AVIF tools require the bundled FFmpeg (the fetch script
provides it); a bare system FFmpeg without the HEIF demuxer produces a
readable error message.

### Lossy WebP encode via bundled FFmpeg

The `image` crate only encodes lossless WebP. Lossy WebP (with the quality
slider) goes through the bundled FFmpeg's `libwebp` encoder. WebP *decode*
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
app decodes them with the bundled FFmpeg. `heic-rs` is a dev-dependency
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
folder so the bundled `models/` directory resolves; cancellation kills the
child and removes partial output.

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

## Phase 7 — Windows installer: Velopack, not NSIS

The first Windows release used NSIS; the maintainer rejected its
old-style wizard UI. Velopack was chosen instead: one-click per-user
install (no admin prompt, `%LocalAppData%\FormatShift\current`), modern
splash screen, shortcuts, and — important for issue #12 — a built-in
update feed (`releases.win.json` + `.nupkg` packages) attached to each
GitHub release. Velopack likely **absorbs the updater role** that the
#12 spike assigned to WinSparkle; revisit `docs/update-spike.md` when
implementing #12 and prefer the Velopack updater API if it fits.

Distribution caveat: with GitHub Releases, users must download **both**
`Setup.exe` and the `.nupkg` into the same folder before running Setup.
Install instructions to that effect are prepended to every release body
(`packaging/release-notes-header.md`). The vpk CLI is pinned
(1.3.39-g8d2844f) and SHA256-verified in the workflow, per the repo's
pinned-binaries rule. `vpk pack --skipVeloAppCheck` is required because
FormatShift is a plain Rust app without the VelopackApp builder.
