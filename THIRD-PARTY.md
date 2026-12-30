# Third-Party Components

FormatShift's own code is MIT-licensed (see [LICENSE](LICENSE)). The components
below are third-party and keep their own licenses.

## Bundled binaries (fetched by `binaries/fetch_binaries.sh`, not committed)

| Component | Purpose | License | Notes |
| --- | --- | --- | --- |
| FFmpeg / ffprobe | Audio/video conversion engine; HEIC/AVIF/WebP image decode | GPLv3 (gyan.dev full build on Windows, BtbN on Linux) | Driven as an external binary via `std::process::Command`; no linking. Windows build pinned to `ffmpeg-2026-12-24-git-2e805fa820-full_build`, SHA256 `1b191c8007a0e7613867774d8a245f74daca0fbf2e5450f7a7af464e06adcf08`. Uses FFmpeg's native HEIF demuxer for HEIC/AVIF. License text and source-offer notes must ship with any distributed bundle. |
| realesrgan-ncnn-vulkan | AI image upscaler (Phase 5) | BSD-3-Clause | Driven as an external binary; runs offline via Vulkan. |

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
