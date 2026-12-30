# Media runtime binaries

This folder holds the third-party binaries used by CI, integration tests
and release packaging. **Nothing in this folder is committed** — run the
fetch script:

```powershell
powershell -File binaries/fetch_binaries.ps1   # Windows
```

```sh
sh binaries/fetch_binaries.sh                  # Git Bash / WSL / Linux / macOS
```

Every binary is **version-pinned with a committed SHA256**, verified before
use; `latest` URLs are never tracked.

| Platform | Source | Pinned build | SHA256 |
| --- | --- | --- | --- |
| Windows | gyan.dev full build (HEIC/AVIF decode via the `mov` demuxer + `hevc`/`av1` decoders) | `ffmpeg-2026-12-24-git-2e805fa820-full_build.7z` | `1b191c8007a0e7613867774d8a245f74daca0fbf2e5450f7a7af464e06adcf08` |
| Linux | BtbN/FFmpeg-Builds static | `autobuild-2026-12-29-12-42` / `ffmpeg-N-131092-gd54a7f7220-linux64-gpl.tar.xz` | `ff049ec81f3e142ef51dd0f7d3ee7d5ea1a98be3661f25cf4980dc0735963e2d` |
| macOS | evermeet.cx static | `ffmpeg-9.1.7z` / `ffprobe-9.1.7z` | `444c55d14be960e76a14c469228ba703fd9007b5e4cd1c90e03e8e88e0802877` / `ae9529fb2b21438548b7011bee2c1e3bb90c500d688d5d20f0a38407249cac86` |
| Windows | realesrgan-ncnn-vulkan (xinntao) | `v0.2.0-windows.zip` | `1bbbdb12d470af80b035c773682e144c6c2f6ece9210832a289af0a48ce3fa9a` |
| Linux | realesrgan-ncnn-vulkan (xinntao) | `v0.2.0-ubuntu.zip` | `d0e8e1cf954f5cde11be4745dd912cc3774bef36f71c5b1cb8f74c4112b6e919` |
| macOS | realesrgan-ncnn-vulkan (xinntao) | `v0.2.0-macos.zip` | `f1cc31f13398126ddec25a186b9e50c7ab3e4f2bc011d0222331b43ce2037d3b` |
| all | Real-ESRGAN x4plus weights | `models/realesrgan-x4plus.param` | `35330ececcea33b6c397a72548e788d5d53becee4734c50b7fada36e89f10a86` |
| all | Real-ESRGAN x4plus weights | `models/realesrgan-x4plus.bin` | `713ee713b0353afaa27976f0563a64a5043bd70b9bd8936c2e26e25ebcdbcddf` |

Model weights provenance: mirrored from two independent sources that agreed
byte-for-byte at pin time — see ../THIRD-PARTY.md ("Model weights
provenance"). The upscaler binary resolves `models/` relative to its own
directory, which is why the fetch scripts place both side by side.

At runtime the app itself never reads this folder: it resolves FFmpeg from
the `FORMATSHIFT_FFMPEG_DIR` override, then the system `PATH`, then its
per-user runtime folder (see `crates/core/src/runtime.rs`, issue #17).
Point the integration tests at this folder:

```powershell
$env:FORMATSHIFT_FFMPEG_DIR = "$PWD\binaries"; cargo test --workspace
```

```sh
FORMATSHIFT_FFMPEG_DIR="$PWD/binaries" cargo test --workspace
```

Licenses: FFmpeg builds are GPLv3, realesrgan-ncnn-vulkan is MIT, the
Real-ESRGAN weights are BSD-3-Clause — see ../THIRD-PARTY.md for compliance
notes.
