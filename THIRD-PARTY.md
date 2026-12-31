# Third-Party Components

FormatShift's own code is MIT-licensed (see [LICENSE](LICENSE)). The components
below are third-party and keep their own licenses.

## Runtime binaries (NOT bundled in releases — issue #17)

Releases ship only the FormatShift executable. With explicit user
consent, the app downloads the components below **once** from their
official upstream distributors, verifies them against pinned SHA256
hashes, and stores them in the user's data folder (kept across app
updates). The same components are fetched by `binaries/fetch_binaries.sh`
for CI and development only (never committed).

**GPL conveyance model:** FormatShift never redistributes FFmpeg
binaries itself. The download happens directly from the original
distributors (gyan.dev / BtbN / evermeet.cx), which remain the GPL
conveyors — the app retrieves them "like a browser" would. Consequently
FormatShift ships no FFmpeg source offer; anyone wanting the
corresponding source obtains it from those distributors. If this ever
changes (e.g. self-hosting the binaries), GPLv3 corresponding-source
obligations would apply and this file must be updated.

| Component | Purpose | License | Notes |
| --- | --- | --- | --- |
| FFmpeg / ffprobe | Audio/video conversion engine; HEIC/AVIF/WebP image decode | GPLv3 (gyan.dev full build on Windows, BtbN on Linux) | Driven as an external binary via `std::process::Command`; no linking. Windows build pinned to `ffmpeg-2026-12-24-git-2e805fa820-full_build`, SHA256 `1b191c8007a0e7613867774d8a245f74daca0fbf2e5450f7a7af464e06adcf08`. HEIC/AVIF demux through the `mov` demuxer and decode via `hevc` / `av1` (libdav1d) — verified 2026-12-30; there is no native HEIF demuxer in the pinned build. |
| realesrgan-ncnn-vulkan | AI image upscaler (2x/4x, offline via Vulkan) | MIT (Copyright (c) 2021 Xintao Wang, per bundled LICENSE) | xinntao/Real-ESRGAN-ncnn-vulkan v0.2.0, pinned per-OS SHA256 in `binaries/README.md`. Driven as an external binary. Vulkan-only: no CPU mode exists in this binary. |
| Real-ESRGAN model weights (`realesrgan-x4plus.param`/`.bin`) | AI upscale model | BSD-3-Clause (Copyright (c) 2021 Xintao Wang, per xinntao/Real-ESRGAN LICENSE) | See provenance note below. |

## Rust crates (shipping)

| Crate | Purpose | License |
| --- | --- | --- |
| `image` | Image decoding/encoding (PNG, JPG, WebP, BMP, TIFF, ICO) | MIT OR Apache-2.0 |
| `resvg` / `usvg` | SVG rendering | Apache-2.0 OR MIT |
| `psd` | PSD decoding | MIT OR Apache-2.0 |
| `hayro` | PDF rendering (PDF → image), pure Rust | Apache-2.0 OR MIT |
| `flate2` | zlib compression for the PDF writer and PNG text chunks | MIT OR Apache-2.0 |
| `kamadak-exif` | EXIF reading (JPEG/PNG/WebP/HEIF containers) | BSD-2-Clause |

## Rust crates (dev-only, test sample generation)

| Crate | Purpose | License |
| --- | --- | --- |
| `heic-rs` | Generates HEIC test samples (pure-Rust HEIC codec) | MIT OR Apache-2.0 |

## Fonts (planned, Phase 6)

| Font | Purpose | License |
| --- | --- | --- |
| Lexend Deca | UI font (if bundled) | SIL OFL 1.1 |
| Maple Mono | Technical readouts (if bundled) | SIL OFL 1.1 |

## Model weights provenance (AI upscaler)

The canonical Real-ESRGAN ncnn weights have no official 2026 distribution
point (the original distributor removed the repository; the author's
releases do not bundle models). The pinned weights were obtained from two
independent mirrors — Hugging Face `edgetools/realesrgan` and GitHub
`hieutbui/realesrgan-ncnn-vulkan` (a preserved copy of the original
repository) — which agreed **byte-for-byte** at pin time (2026-12-30):

- `realesrgan-x4plus.param` SHA256 `35330ececcea33b6c397a72548e788d5d53becee4734c50b7fada36e89f10a86`
- `realesrgan-x4plus.bin` SHA256 `713ee713b0353afaa27976f0563a64a5043bd70b9bd8936c2e26e25ebcdbcddf`

The fetch scripts verify these hashes on every download, so a compromised
or changed mirror cannot silently substitute different weights. The weights
were additionally validated functionally: upscaling a known gradient
produces a smooth, plausible 2x image (test `upscale_output_is_plausible_not_noise`).

## GPUI (desktop view layer, via the GPUI Kit facade)

- `gpui` 0.3.0 (exact-pinned), Apache-2.0,
  Copyright Zed Industries, Inc. — https://github.com/zed-industries/gpui
- Reached only through `gpui-kit` (issue #20 item 13); kept as a
  dev-dependency of `crates/app` because gpui-macros attribute
  expansions emit `::gpui::` paths. One runtime, guarded in CI.
- Used only by `crates/app` (the replaceable view layer); `crates/core`
  and `crates/appmodel` remain UI-framework-free (guarded in CI).
- GPUI's transitive dependencies carry their own licenses (wgpu,
  accesskit, font-kit, etc.); see `cargo license`/dependency tree at
  release time. GPUI requires Rust 1.101+.

## GPUI Kit (issue #20 — adopted)

- `gpui-kit` 1.2.0 (exact-pinned), Apache-2.0 — https://github.com/longbridge/gpui-kit
- The app's only GPUI entry point (facade): default features (official
  GPUI backend; GPUI Fast NOT enabled), plus `test-support` as a
  dev-dependency for headless view tests.
- Pulls `gpui-base`/`gpui-component`/`gpui-kit-assets` 1.2.0 (same
  license) and the compile-time-only `gpui-pre-macros` proc-macro; no
  additional system libraries on Windows or Linux targets.
- Components in use: Root hosting, ResizablePanelGroup, Sidebar,
  Command, Combobox, Button, Switch, Label, Kbd, Tooltip, Input
  (inside Command/Combobox).

## Lucide icons (sidebar / picker iconography)

- Lucide — https://lucide.dev — ISC License, Copyright (c) 2026 Lucide
  Icons and Contributors.
- GPUI Kit bundles a default Lucide subset via `gpui-kit-assets`
  (its crate ships LICENSE-LUCIDE); those icons resolve as
  `icons/<name>.svg` through the app's asset source.
- FormatShift additionally vendors three Lucide SVGs (video, image,
  scissors) in `assets/icons/` with `assets/icons/LICENSE-lucide.txt`,
  served as `formatshift/icons/<name>.svg` by the composed asset source
  in `crates/app/src/ui/assets.rs`.
