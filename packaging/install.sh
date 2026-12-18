#!/usr/bin/env sh
# Builds Ferrox and installs it for the current user under ~/.local (no root needed).
#   ./packaging/install.sh             build and install
#   ./packaging/install.sh --uninstall remove what was installed
set -eu

PREFIX="${PREFIX:-$HOME/.local}"
APP_ID="io.github.ferrox.Ferrox"
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(dirname "$HERE")"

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

cargo build --release --locked --manifest-path "$ROOT/Cargo.toml" -p ferrox
install -Dm755 "$ROOT/target/release/ferrox" "$BIN"
install -Dm644 "$HERE/$APP_ID.desktop" "$DESKTOP"
install -Dm644 "$HERE/$APP_ID.svg" "$ICON"
refresh

echo "Ferrox installed to $BIN"
case ":$PATH:" in *":$PREFIX/bin:"*) ;; *) echo "Note: $PREFIX/bin is not in your PATH." ;; esac
echo "Default file manager: xdg-mime default $APP_ID.desktop inode/directory"
