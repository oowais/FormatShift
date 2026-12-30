# FormatShift

Free, open-source, **offline** desktop file converter for Windows and Linux.
Convert audio, video, images and documents, edit media, strip metadata, extract
frames, and upscale images with AI — everything runs locally, nothing is
uploaded, and originals are never modified.

> Status: early development. The tool registry (53 tools), the conversion
> engine (all 48 format converters), the three editors, the privacy cleaner,
> video-to-frames and the AI upscaler (2x/4x, offline via Vulkan) are
> implemented and covered by integration tests. The desktop UI comes next
> (Phase 6), then packaging (Phase 7).

## Build

Requires a stable Rust toolchain (`rustup`). On Windows, the MSVC target.

```powershell
cargo build --workspace
cargo test --workspace
```

Print the full tool tree (debug binary):

```powershell
cargo run -p formatshift-app
```

## Repository layout

```
crates/core   # all conversion logic, no UI imports
crates/app    # desktop app (depends on core)
binaries/     # FFmpeg + realesrgan, fetched by script, never committed
docs/
samples/      # generated test samples (not committed)
```

## License

MIT for FormatShift's own code — see [LICENSE](LICENSE).
Bundled third-party binaries and crates have their own licenses — see
[THIRD-PARTY.md](THIRD-PARTY.md).
