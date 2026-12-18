#!/usr/bin/env sh
# Installs the prebuilt Ferrox from this folder for the current user under ~/.local (no root).
# Shipped inside the release tarball; to build from source use packaging/install.sh instead.
#   ./install.sh               install
#   ./install.sh --uninstall   remove what was installed
set -eu

PREFIX="${PREFIX:-$HOME/.local}"
APP_ID="io.github.ferrox.Ferrox"
HERE="$(cd "$(dirname "$0")" && pwd)"

BIN="$PREFIX/bin/ferrox"
DESKTOP="$PREFIX/share/applications/$APP_ID.desktop"
ICON="$PREFIX/share/icons/hicolor/scalable/apps/$APP_ID.svg"

refresh() {
    command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$PREFIX/share/applications" || true
    command -v gtk-update-icon-cache >/dev/null 2>&1 && gtk-update-icon-cache -q "$PREFIX/share/icons/hicolor" || true
}

if [ "${1:-}" = "--uninstall" ]; then
    rm -f "$BIN" "$DESKTOP" "$ICON"
    refresh
    echo "Ferrox removed. Your settings stay in ~/.config/ferrox."
    exit 0
fi

install -Dm755 "$HERE/ferrox" "$BIN"
install -Dm644 "$HERE/$APP_ID.desktop" "$DESKTOP"
install -Dm644 "$HERE/$APP_ID.svg" "$ICON"
refresh

echo "Ferrox installed to $BIN"
case ":$PATH:" in *":$PREFIX/bin:"*) ;; *) echo "Note: $PREFIX/bin is not in your PATH." ;; esac
