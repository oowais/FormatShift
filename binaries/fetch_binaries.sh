#!/usr/bin/env sh
# FormatShift binary fetch script (POSIX: Git Bash / WSL / Linux / macOS).
#
# Downloads the pinned FFmpeg/ffprobe builds into ./binaries (next to this
# script) and verifies their SHA256 before use. Every binary is
# version-pinned with a committed SHA256; "latest" URLs are never tracked.
# Windows users can also use binaries/fetch_binaries.ps1 (PowerShell).
#
# Downloaded archives are KEPT in ./binaries and re-verified on every run:
# if an archive is present and matches its pinned SHA256, the download is
# skipped. This makes re-runs (local dev, CI cache restores) instant while
# staying fail-closed — a corrupt or stale archive is re-downloaded, and a
# mismatch after download aborts.
#
# Usage:
#   sh binaries/fetch_binaries.sh

set -eu
cd "$(dirname "$0")"

# 7z is required to extract the pinned archives on every platform
# (FFmpeg packages and the realesrgan zips). Fail up front with an
# install hint instead of mid-script.
if ! command -v 7z >/dev/null 2>&1; then
  echo "ERROR: '7z' not found on PATH; it is required to extract the pinned archives." >&2
  case "$(uname -s)" in
    Darwin*)
      echo "Install it with: brew install p7zip" >&2
      ;;
    Linux*)
      if [ -r /etc/os-release ] && grep -qiE '^(ID|ID_LIKE)=.*(arch|cachyos|manjaro|endeavour)' /etc/os-release; then
        echo "Install it with: sudo pacman -S 7zip (older Arch systems may provide p7zip instead: sudo pacman -S p7zip)" >&2
      else
        echo "Install it with your distro's p7zip package (Debian/Ubuntu: 'sudo apt install p7zip-full'; Arch/CachyOS: 'sudo pacman -S 7zip')." >&2
      fi
      ;;
    *)
      echo "Install 7-Zip and make sure '7z' is on PATH (Windows users can use fetch_binaries.ps1 instead)." >&2
      ;;
  esac
  exit 1
fi

verify() {
  # verify <file> <expected-sha256>
  echo "Verifying SHA256 of $1"
  actual=$(sha256sum "$1" | cut -d' ' -f1)
  if [ "$actual" != "$2" ]; then
    echo "SHA256 MISMATCH for $1" >&2
    echo "  expected: $2" >&2
    echo "  actual:   $actual" >&2
    exit 1
  fi
}

fetch() {
  # fetch <url> <outfile> <expected-sha256>
  # Reuses a previously downloaded file when it verifies against the pinned
  # hash; otherwise downloads and verifies. Fails closed on mismatch.
  url="$1"; out="$2"; sha="$3"
  if [ -f "$out" ]; then
    actual=$(sha256sum "$out" | cut -d' ' -f1)
    if [ "$actual" = "$sha" ]; then
      echo "Using cached $out (SHA256 verified)"
      return 0
    fi
    echo "Cached $out failed verification, re-downloading" >&2
    rm -f "$out"
  fi
  echo "Downloading $out"
  curl -fL --retry 3 -o "$out" "$url"
  verify "$out" "$sha"
}

case "$(uname -s)" in
  MINGW*|MSYS*|CYGWIN*|Windows*)
    # gyan.dev full build (native HEIF demuxer for HEIC/AVIF), pinned.
    BASE="https://www.gyan.dev/ffmpeg/builds/packages"
    PKG="ffmpeg-2026-12-24-git-2e805fa820-full_build.7z"
    SHA="1b191c8007a0e7613867774d8a245f74daca0fbf2e5450f7a7af464e06adcf08"
    echo "FFmpeg (Windows, pinned $PKG)"
    fetch "$BASE/$PKG" "$PKG" "$SHA"
    7z x -y -oextract "$PKG" >/dev/null
    find extract -name 'ffmpeg.exe' -exec cp {} ./ffmpeg.exe \;
    find extract -name 'ffprobe.exe' -exec cp {} ./ffprobe.exe \;
    rm -rf extract
    [ -f ./ffmpeg.exe ] && [ -f ./ffprobe.exe ] || { echo "ERROR: ffmpeg/ffprobe missing after extracting $PKG" >&2; exit 1; }
    ;;
  Linux*)
    # BtbN/FFmpeg-Builds static build, pinned to a dated autobuild.
    BASE="https://github.com/FFmpeg-Builds/FFmpeg-Builds/releases/download/autobuild-2026-12-29-12-42"
    PKG="ffmpeg-N-131092-gd54a7f7220-linux64-gpl.tar.xz"
    SHA="ff049ec81f3e142ef51dd0f7d3ee7d5ea1a98be3661f25cf4980dc0735963e2d"
    echo "FFmpeg (Linux, pinned $PKG)"
    fetch "$BASE/$PKG" "$PKG" "$SHA"
    mkdir -p extract && tar -xJf "$PKG" -C extract
    # Binaries live in <top-dir>/bin/ inside the archive; search the whole
    # extraction at any depth so a layout change can never silently no-op.
    find extract -name ffmpeg -type f -exec cp {} ./ffmpeg \;
    find extract -name ffprobe -type f -exec cp {} ./ffprobe \;
    rm -rf extract
    [ -f ./ffmpeg ] && [ -f ./ffprobe ] || { echo "ERROR: ffmpeg/ffprobe missing after extracting $PKG" >&2; exit 1; }
    chmod +x ./ffmpeg ./ffprobe
    ;;
  Darwin*)
    # evermeet.cx static builds, pinned by version; SHA256 computed from the
    # pinned archives at pin time (evermeet publishes no hashes).
    BASE="https://evermeet.cx/ffmpeg"
    FFMPEG_PKG="ffmpeg-9.1.7z"
    FFMPEG_SHA="444c55d14be960e76a14c469228ba703fd9007b5e4cd1c90e03e8e88e0802877"
    FFPROBE_PKG="ffprobe-9.1.7z"
    FFPROBE_SHA="ae9529fb2b21438548b7011bee2c1e3bb90c500d688d5d20f0a38407249cac86"
    echo "FFmpeg (macOS, pinned 9.1)"
    fetch "$BASE/$FFMPEG_PKG" "$FFMPEG_PKG" "$FFMPEG_SHA"
    fetch "$BASE/$FFPROBE_PKG" "$FFPROBE_PKG" "$FFPROBE_SHA"
    7z x -y -oextract "$FFMPEG_PKG" >/dev/null
    7z x -y -oextract "$FFPROBE_PKG" >/dev/null
    find extract -name ffmpeg -exec cp {} ./ffmpeg \;
    find extract -name ffprobe -exec cp {} ./ffprobe \;
    rm -rf extract
    [ -f ./ffmpeg ] && [ -f ./ffprobe ] || { echo "ERROR: ffmpeg/ffprobe missing after extraction" >&2; exit 1; }
    chmod +x ./ffmpeg ./ffprobe
    ;;
  *)
    echo "unsupported OS: $(uname -s)" >&2
    exit 1
    ;;
esac

# --- AI upscaler: realesrgan-ncnn-vulkan (pinned v0.2.0, all platforms) ---
ESRGAN_BASE="https://github.com/xinntao/Real-ESRGAN-ncnn-vulkan/releases/download/v0.2.0"
case "$(uname -s)" in
  MINGW*|MSYS*|CYGWIN*|Windows*)
    ESRGAN_PKG="realesrgan-ncnn-vulkan-v0.2.0-windows.zip"
    ESRGAN_SHA="1bbbdb12d470af80b035c773682e144c6c2f6ece9210832a289af0a48ce3fa9a"
    ;;
  Linux*)
    ESRGAN_PKG="realesrgan-ncnn-vulkan-v0.2.0-ubuntu.zip"
    ESRGAN_SHA="d0e8e1cf954f5cde11be4745dd912cc3774bef36f71c5b1cb8f74c4112b6e919"
    ;;
  Darwin*)
    ESRGAN_PKG="realesrgan-ncnn-vulkan-v0.2.0-macos.zip"
    ESRGAN_SHA="f1cc31f13398126ddec25a186b9e50c7ab3e4f2bc011d0222331b43ce2037d3b"
    ;;
esac
echo "realesrgan-ncnn-vulkan (pinned v0.2.0)"
fetch "$ESRGAN_BASE/$ESRGAN_PKG" "$ESRGAN_PKG" "$ESRGAN_SHA"
7z x -y -oesrgan-extract "$ESRGAN_PKG" >/dev/null
find esrgan-extract -type f -name 'realesrgan-ncnn-vulkan*' -exec cp {} . \;
find esrgan-extract -type f -name 'vcomp*.dll' -exec cp {} . \; 2>/dev/null || true
rm -rf esrgan-extract
ls realesrgan-ncnn-vulkan* >/dev/null 2>&1 || { echo "ERROR: realesrgan-ncnn-vulkan binary missing after extraction" >&2; exit 1; }

# --- AI model weights (platform-independent) ---
# Provenance: mirrors of the canonical Real-ESRGAN ncnn weights. At pin
# time two independent mirrors (Hugging Face "edgetools/realesrgan" and the
# GitHub repo "hieutbui/realesrgan-ncnn-vulkan") agreed byte-for-byte; the
# SHA256 below is verified on every fetch. See ../THIRD-PARTY.md.
MODELS_BASE="https://huggingface.co/edgetools/realesrgan/resolve/main"
mkdir -p models
echo "AI model weights (pinned)"
fetch "$MODELS_BASE/realesrgan-x4plus.param" models/realesrgan-x4plus.param "35330ececcea33b6c397a72548e788d5d53becee4734c50b7fada36e89f10a86"
fetch "$MODELS_BASE/realesrgan-x4plus.bin" models/realesrgan-x4plus.bin "713ee713b0353afaa27976f0563a64a5043bd70b9bd8936c2e26e25ebcdbcddf"

echo "Done. FFmpeg binaries are in $(pwd)"
