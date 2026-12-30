#!/usr/bin/env sh
# Build FormatShift-<version>-x86_64.AppImage from the release binary plus
# the pinned bundled binaries (FFmpeg/ffprobe/realesrgan + models).
#
# Usage (Linux):  sh packaging/build-appimage.sh [version]
# Output:         packaging/out/FormatShift-<version>-x86_64.AppImage (+ .sha256)
#
# appimagetool is version-pinned and SHA256-verified like every other
# binary this project uses; it is extracted with --appimage-extract so no
# FUSE is required on the build machine.

set -eu
ROOT=$(cd "$(dirname "$0")/.." && pwd)
cd "$ROOT"

VERSION=${1:-$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)}
[ -n "$VERSION" ] || { echo "cannot determine version; pass it explicitly" >&2; exit 1; }

APPIMAGETOOL_VERSION="1.9.1"
APPIMAGETOOL_SHA256="ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0"
APPIMAGETOOL_URL="https://github.com/AppImage/appimagetool/releases/download/${APPIMAGETOOL_VERSION}/appimagetool-x86_64.AppImage"

CACHE=.cache
mkdir -p "$CACHE" packaging/out

# --- 1. Release binary -----------------------------------------------------
echo "Building release binary (formatshift-app)..."
cargo build --release -p formatshift-app

# --- 2. Bundled binaries (pinned, SHA256-verified by the fetch script) -----
if [ ! -f binaries/ffmpeg ] || [ ! -f binaries/ffprobe ]; then
  echo "Bundled binaries missing; fetching pinned binaries..."
  sh binaries/fetch_binaries.sh
fi

# --- 3. appimagetool (pinned + verified, extracted without FUSE) ----------
TOOL="$CACHE/appimagetool-$APPIMAGETOOL_VERSION-x86_64.AppImage"
if [ ! -f "$TOOL" ]; then
  echo "Downloading appimagetool $APPIMAGETOOL_VERSION (pinned)..."
  curl -fL --retry 3 -o "$TOOL" "$APPIMAGETOOL_URL"
  chmod +x "$TOOL"
fi
echo "$APPIMAGETOOL_SHA256  $TOOL" | sha256sum -c - >/dev/null \
  || { echo "SHA256 MISMATCH for appimagetool" >&2; exit 1; }
if [ ! -d "$CACHE/appimagetool-squashfs" ]; then
  ( cd "$CACHE" && rm -rf squashfs-root \
    && "./${TOOL##*/}" --appimage-extract >/dev/null \
    && mv squashfs-root appimagetool-squashfs )
fi
APPIMAGETOOL="$ROOT/$CACHE/appimagetool-squashfs/AppRun"

# --- 4. Assemble the AppDir ------------------------------------------------
APPDIR="$CACHE/AppDir"
rm -rf "$APPDIR"
mkdir -p "$APPDIR/usr/bin" "$APPDIR/usr/binaries" \
  "$APPDIR/usr/share/icons/hicolor/256x256/apps"

cp target/release/formatshift "$APPDIR/usr/bin/formatshift"

# Runtime binaries live in usr/binaries: the app's discovery walks up from
# the executable and finds <app>/usr/binaries next to usr/bin.
for f in ffmpeg ffprobe; do
  cp "binaries/$f" "$APPDIR/usr/binaries/$f"
done
if [ -f binaries/realesrgan-ncnn-vulkan ]; then
  cp binaries/realesrgan-ncnn-vulkan "$APPDIR/usr/binaries/"
  [ ! -d binaries/models ] || cp -r binaries/models "$APPDIR/usr/binaries/"
fi

cp packaging/appimage/formatshift.desktop "$APPDIR/formatshift.desktop"
cp packaging/appimage/formatshift.png "$APPDIR/formatshift.png"
cp packaging/appimage/formatshift.png \
  "$APPDIR/usr/share/icons/hicolor/256x256/apps/formatshift.png"
ln -s usr/bin/formatshift "$APPDIR/AppRun"

# --- 5. Pack ----------------------------------------------------------------
OUT="packaging/out/FormatShift-$VERSION-x86_64.AppImage"
rm -f "$OUT" "$OUT.sha256"
"$APPIMAGETOOL" --no-appstream "$APPDIR" "$OUT"
sha256sum "$OUT" > "$OUT.sha256"
echo "Built $OUT"
cat "$OUT.sha256"
