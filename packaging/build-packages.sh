#!/usr/bin/env bash
# Packs the release build into dist/: a tarball, a .deb, an .rpm and an AppImage.
# Run from the repository root after `cargo build --release --locked -p ferrox`; needs cargo-deb
# and cargo-generate-rpm, and downloads appimagetool if it isn't on PATH.
#   packaging/build-packages.sh <version>       e.g. 0.1.0
set -euo pipefail

VERSION="${1:?usage: $0 <version>}"
ARCH="$(uname -m)"
APP_ID="io.github.ferrox.Ferrox"
BIN="target/release/ferrox"
DIST="dist"
NAME="ferrox-$VERSION-$ARCH-linux"

[ -x "$BIN" ] || { echo "No $BIN: build the release first" >&2; exit 1; }
# The binary must be the version being packaged.
grep -q "$VERSION" <<<"$("$BIN" --version 2>/dev/null)" || echo "warning: $BIN --version does not say $VERSION" >&2
rm -rf "$DIST" && mkdir -p "$DIST"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

echo "── tarball"
mkdir -p "$WORK/$NAME"
cp "$BIN" "$WORK/$NAME/ferrox"
cp "packaging/$APP_ID.desktop" "packaging/$APP_ID.svg" LICENSE README.md "$WORK/$NAME/"
cp packaging/install-binary.sh "$WORK/$NAME/install.sh"
tar -C "$WORK" -czf "$DIST/$NAME.tar.gz" "$NAME"

echo "── deb"
cargo deb -p ferrox --no-build --locked --output "$DIST/"

echo "── rpm"
cargo generate-rpm -p crates/ferrox --output "$DIST/"

echo "── AppImage"
APPDIR="$WORK/Ferrox.AppDir"
install -Dm755 "$BIN" "$APPDIR/usr/bin/ferrox"
install -Dm755 packaging/appimage/AppRun "$APPDIR/AppRun"
install -Dm644 "packaging/$APP_ID.desktop" "$APPDIR/$APP_ID.desktop"
install -Dm644 "packaging/$APP_ID.desktop" "$APPDIR/usr/share/applications/$APP_ID.desktop"
install -Dm644 "packaging/$APP_ID.svg" "$APPDIR/$APP_ID.svg"
install -Dm644 "packaging/$APP_ID.svg" "$APPDIR/usr/share/icons/hicolor/scalable/apps/$APP_ID.svg"
ln -s "$APP_ID.svg" "$APPDIR/.DirIcon"
TOOL="$(command -v appimagetool || true)"
if [ -z "$TOOL" ]; then
    TOOL="$WORK/appimagetool"
    curl -fsSL -o "$TOOL" "https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-$ARCH.AppImage"
    chmod +x "$TOOL"
fi
# Runners have no FUSE: let the tool unpack itself instead of mounting. It reads ARCH and VERSION.
export APPIMAGE_EXTRACT_AND_RUN=1 ARCH VERSION
"$TOOL" --no-appstream "$APPDIR" "$DIST/Ferrox-$VERSION-$ARCH.AppImage"

echo "── done"
ls -l "$DIST"
