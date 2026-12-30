#!/usr/bin/env sh
# FormatShift binary fetch script (POSIX: Git Bash / WSL / Linux / macOS).
#
# Downloads the pinned FFmpeg/ffprobe builds into ./binaries (next to this
# script) and verifies their SHA256 before use. Every binary is
# version-pinned with a committed SHA256; "latest" URLs are never tracked.
# Windows users can also use binaries/fetch_binaries.ps1 (PowerShell).
#
# Usage:
#   sh binaries/fetch_binaries.sh

set -eu
cd "$(dirname "$0")"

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

case "$(uname -s)" in
  MINGW*|MSYS*|CYGWIN*|Windows*)
    # gyan.dev full build (native HEIF demuxer for HEIC/AVIF), pinned.
    BASE="https://www.gyan.dev/ffmpeg/builds/packages"
    PKG="ffmpeg-2026-12-24-git-2e805fa820-full_build.7z"
    SHA="1b191c8007a0e7613867774d8a245f74daca0fbf2e5450f7a7af464e06adcf08"
    echo "Downloading FFmpeg (Windows, pinned $PKG)"
    curl -fL --retry 3 -o "$PKG" "$BASE/$PKG"
    verify "$PKG" "$SHA"
    7z x -y -oextract "$PKG" >/dev/null
    find extract -name 'ffmpeg.exe' -exec cp {} ./ffmpeg.exe \;
    find extract -name 'ffprobe.exe' -exec cp {} ./ffprobe.exe \;
    rm -rf extract "$PKG"
    ;;
  Linux*)
    # BtbN/FFmpeg-Builds static build, pinned to a dated autobuild.
    BASE="https://github.com/FFmpeg-Builds/FFmpeg-Builds/releases/download/autobuild-2026-12-29-12-42"
    PKG="ffmpeg-N-131092-gd54a7f7220-linux64-gpl.tar.xz"
    SHA="ff049ec81f3e142ef51dd0f7d3ee7d5ea1a98be3661f25cf4980dc0735963e2d"
    echo "Downloading FFmpeg (Linux, pinned $PKG)"
    curl -fL --retry 3 -o "$PKG" "$BASE/$PKG"
    verify "$PKG" "$SHA"
    tar -xJf "$PKG"
    find . -maxdepth 2 -name ffmpeg -path './ffmpeg-*' -exec cp {} ./ffmpeg \;
    find . -maxdepth 2 -name ffprobe -path './ffmpeg-*' -exec cp {} ./ffprobe \;
    rm -rf ./ffmpeg-N-* "$PKG"
    ;;
  Darwin*)
    # evermeet.cx static builds, pinned by version; SHA256 computed from the
    # pinned archives at pin time (evermeet publishes no hashes).
    BASE="https://evermeet.cx/ffmpeg"
    FFMPEG_PKG="ffmpeg-9.1.7z"
    FFMPEG_SHA="444c55d14be960e76a14c469228ba703fd9007b5e4cd1c90e03e8e88e0802877"
    FFPROBE_PKG="ffprobe-9.1.7z"
    FFPROBE_SHA="ae9529fb2b21438548b7011bee2c1e3bb90c500d688d5d20f0a38407249cac86"
    echo "Downloading FFmpeg (macOS, pinned 9.1)"
    curl -fL --retry 3 -o "$FFMPEG_PKG" "$BASE/$FFMPEG_PKG"
    curl -fL --retry 3 -o "$FFPROBE_PKG" "$BASE/$FFPROBE_PKG"
    verify "$FFMPEG_PKG" "$FFMPEG_SHA"
    verify "$FFPROBE_PKG" "$FFPROBE_SHA"
    7z x -y -oextract "$FFMPEG_PKG" >/dev/null
    7z x -y -oextract "$FFPROBE_PKG" >/dev/null
    find extract -name ffmpeg -exec cp {} ./ffmpeg \;
    find extract -name ffprobe -exec cp {} ./ffprobe \;
    rm -rf extract "$FFMPEG_PKG" "$FFPROBE_PKG"
    ;;
  *)
    echo "unsupported OS: $(uname -s)" >&2
    exit 1
    ;;
esac

echo "Done. FFmpeg binaries are in $(pwd)"
