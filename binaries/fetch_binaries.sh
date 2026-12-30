#!/usr/bin/env sh
# FormatShift binary fetch script.
#
# Downloads the pinned FFmpeg/ffprobe build into ./binaries (next to this
# script) and verifies its SHA256. The binaries are gitignored; this script
# is the only way they get onto a machine.
#
# Usage (Git Bash / WSL / Linux / macOS):
#   sh binaries/fetch_binaries.sh
#
# Windows: FFmpeg full build (gyan.dev, includes the native HEIF demuxer
# for HEIC/AVIF). Linux: BtbN static build. macOS: evermeet.cx build.

set -eu
cd "$(dirname "$0")"

FFMPEG_VERSION="2026-12-24-git-2e805fa820"

case "$(uname -s)" in
  MINGW*|MSYS*|CYGWIN*|Windows*)
    URL="https://www.gyan.dev/ffmpeg/builds/packages/ffmpeg-${FFMPEG_VERSION}-full_build.7z"
    SHA256="1b191c8007a0e7613867774d8a245f74daca0fbf2e5450f7a7af464e06adcf08"
    ARCHIVE="ffmpeg-full.7z"
    ;;
  Linux*)
    # BtbN static build; pin to a dated release when cutting a release.
    URL="https://github.com/FFmpeg-Builds/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-linux64-gpl.tar.xz"
    SHA256="UNPINNED-VERIFY-MANUALLY"
    ARCHIVE="ffmpeg-linux.tar.xz"
    ;;
  Darwin*)
    URL="https://evermeet.cx/ffmpeg/ffmpeg-7.1.7z"
    SHA256="UNPINNED-VERIFY-MANUALLY"
    ARCHIVE="ffmpeg-macos.7z"
    ;;
  *)
    echo "unsupported OS: $(uname -s)" >&2
    exit 1
    ;;
esac

echo "Downloading FFmpeg from $URL"
curl -fL --retry 3 -o "$ARCHIVE" "$URL"

echo "Verifying SHA256"
if command -v sha256sum >/dev/null 2>&1; then
  echo "$SHA256  $ARCHIVE" | sha256sum -c -
elif command -v shasum >/dev/null 2>&1; then
  echo "$SHA256  $ARCHIVE" | shasum -a 256 -c -
else
  echo "WARNING: no sha256 tool found; skipping verification" >&2
fi

case "$ARCHIVE" in
  *.7z)
    7z x -y -oextract "$ARCHIVE" >/dev/null
    find extract -name 'ffmpeg.exe' -o -name 'ffmpeg' | while read -r f; do
      cp "$f" ./ffmpeg.exe 2>/dev/null || cp "$f" ./ffmpeg
    done
    find extract -name 'ffprobe.exe' -o -name 'ffprobe' | while read -r f; do
      cp "$f" ./ffprobe.exe 2>/dev/null || cp "$f" ./ffprobe
    done
    rm -rf extract
    ;;
  *.tar.xz)
    tar -xJf "$ARCHIVE"
    find . -maxdepth 2 -name 'ffmpeg' -path './ffmpeg-*' -exec cp {} ./ffmpeg \;
    find . -maxdepth 2 -name 'ffprobe' -path './ffmpeg-*' -exec cp {} ./ffprobe \;
    rm -rf ffmpeg-*
    ;;
esac
rm -f "$ARCHIVE"

echo "Done. FFmpeg binaries are in $(pwd)"
