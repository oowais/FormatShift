# FormatShift

Free, open-source, **offline** desktop file converter for Windows and Linux.
Convert audio, video, images and documents, edit media, strip metadata, extract
frames, and upscale images with AI — everything runs locally, nothing is
uploaded, and originals are never modified.

> Status: early development. The tool registry (53 tools), the conversion
> engine (all 48 format converters), the three editors, the privacy cleaner,
> video-to-frames and the AI upscaler (2x/4x, offline via Vulkan) are
> implemented and covered by integration tests. The desktop app (GPUI Kit:
> sidebar, responsive grid, inspector, Ctrl+K command palette, cascading
> format picker, dark/light themes) is implemented, with the conversion
> flow wired end to end: file picking (click to browse or drag-and-drop),
> options, output destination, job progress, and runtime-consent gating.
> Packaging (Inno Setup, AppImage, portable ZIP) and the signed Windows
> auto-updater are done. Remaining: non-segmented option editors
> (sliders, text, time ranges, aspect), and periodic update checks.

## Build

Requires a stable Rust toolchain (`rustup`). On Windows, the MSVC target.
The desktop app crate (`formatshift-app`, GPUI view layer) requires
**Rust 1.101+**; core and appmodel build on older stable.

```powershell
cargo build --workspace
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all --check
```

Run the desktop app (GPUI Kit view, issue #20):

```powershell
cargo run -p formatshift-app
```

Linux system packages for building the GPUI view layer (CI installs
these automatically; see `.github/workflows/ci.yml`):

```sh
sudo apt-get install pkg-config libfontconfig1-dev libxkbcommon-dev \
  libxkbcommon-x11-dev libwayland-dev wayland-protocols libx11-dev \
  libx11-xcb-dev libxcb1-dev libxcb-render0-dev libxcb-shape0-dev \
  libxcb-xfixes0-dev libgbm-dev libasound2-dev libpulse-dev libudev-dev \
  libvulkan-dev
```

Print the full tool tree (console stub, pre-Phase-6 behavior):

```powershell
cargo run -p formatshift-app -- --tools
```

## Updates

Installed Windows builds check GitHub Releases for updates in the
background (disable-able in Settings) and show a small chip when a new
version exists; downloads are Ed25519-verified against a key pinned in
the app before install-on-restart, and never run during active
conversions. Portable ZIP and Linux builds update manually. No
telemetry — see [docs/update.md](docs/update.md).

## Repository layout

```
crates/core      # all conversion logic, no UI imports
crates/appmodel  # client state + behavior, no UI imports (swappable-UI seam)
crates/app       # desktop app (GPUI Kit view; depends on core + appmodel)
binaries/        # FFmpeg + realesrgan, fetched by script, never committed
docs/
samples/         # generated test samples (not committed)
```

## License

MIT for FormatShift's own code — see [LICENSE](LICENSE).
Third-party binaries (downloaded on first use with user consent) and
crates have their own licenses — see [THIRD-PARTY.md](THIRD-PARTY.md).
