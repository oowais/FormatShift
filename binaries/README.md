# Bundled binaries

This folder holds the third-party binaries FormatShift drives as external
processes. **Nothing in this folder is committed** — run the fetch script:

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
| Windows | gyan.dev full build (native HEIF demuxer for HEIC/AVIF) | `ffmpeg-2026-12-24-git-2e805fa820-full_build.7z` | `1b191c8007a0e7613867774d8a245f74daca0fbf2e5450f7a7af464e06adcf08` |
| Linux | BtbN/FFmpeg-Builds static | `autobuild-2026-12-29-12-42` / `ffmpeg-N-131092-gd54a7f7220-linux64-gpl.tar.xz` | `ff049ec81f3e142ef51dd0f7d3ee7d5ea1a98be3661f25cf4980dc0735963e2d` |
| macOS | evermeet.cx static | `ffmpeg-9.1.7z` / `ffprobe-9.1.7z` | `444c55d14be960e76a14c469228ba703fd9007b5e4cd1c90e03e8e88e0802877` / `ae9529fb2b21438548b7011bee2c1e3bb90c500d688d5d20f0a38407249cac86` |
| all | realesrgan-ncnn-vulkan | Added in Phase 5 (AI upscaler) | — |

At runtime the app looks for these binaries next to the executable, in the
working directory's `binaries/` folder, then on `PATH`.

Licenses: FFmpeg builds are GPLv3 — see ../THIRD-PARTY.md for compliance
notes. realesrgan-ncnn-vulkan is BSD-3-Clause.
