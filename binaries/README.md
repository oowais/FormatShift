# Bundled binaries

This folder holds the third-party binaries FormatShift drives as external
processes. **Nothing in this folder is committed** — run the fetch script:

```sh
sh binaries/fetch_binaries.sh
```

| Binary | Source | License |
| --- | --- | --- |
| `ffmpeg` / `ffprobe` | gyan.dev full build (Windows), BtbN static (Linux), evermeet.cx (macOS) | GPLv3 — see ../THIRD-PARTY.md |
| `realesrgan-ncnn-vulkan` | Added in Phase 5 (AI upscaler) | BSD-3-Clause |

At runtime the app looks for these binaries next to the executable, in the
working directory's `binaries/` folder, then on `PATH`.

The Windows build is pinned to `ffmpeg-2026-12-24-git-2e805fa820-full_build`
(SHA256 `1b191c8007a0e7613867774d8a245f74daca0fbf2e5450f7a7af464e06adcf08`).
It includes FFmpeg's native HEIF demuxer, which the HEIC/AVIF tools rely on.
