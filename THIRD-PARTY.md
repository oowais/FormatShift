# Third-Party Components

FormatShift's own code is MIT-licensed (see [LICENSE](LICENSE)). The components
below are third-party and keep their own licenses. This file is completed as
each component is integrated.

## Bundled binaries (fetched by `binaries/fetch_binaries.sh`, not committed)

| Component | Purpose | License | Notes |
| --- | --- | --- | --- |
| FFmpeg / ffprobe | Audio/video conversion engine | GPLv3 (gyan.dev / BtbN builds) | Driven as an external binary via `std::process::Command`; no linking. License text and source-offer notes must ship with any distributed bundle. |
| realesrgan-ncnn-vulkan | AI image upscaler | BSD-3-Clause | Driven as an external binary; runs offline via Vulkan. |

## Rust crates (planned)

| Crate | Purpose | License |
| --- | --- | --- |
| `image` | Image decoding/encoding (PNG, JPG, WebP, AVIF, TIFF, BMP, ICO) | MIT OR Apache-2.0 |
| `kamadak-exif` | EXIF metadata reading | BSD-2-Clause |
| `resvg` / `usvg` | SVG rendering | MPL-2.0 |
| `psd` | PSD decoding | MIT OR Apache-2.0 |
| `printpdf` or `pdfium-render` | PDF assembly / rendering | MIT / Apache-2.0 |
| `libheif-rs` | HEIC/HEIF decoding | LGPL-3.0 (libheif) |

## Fonts (planned)

| Font | Purpose | License |
| --- | --- | --- |
| Lexend Deca | UI font (if bundled) | SIL OFL 1.1 |
| Maple Mono | Technical readouts (if bundled) | SIL OFL 1.1 |
