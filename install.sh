#!/usr/bin/env bash
# Installs Cheat Claude for the current user (GNOME, no root needed once build deps are present).
set -euo pipefail
cd "$(dirname "$0")"
ID=io.github.maxeldev.CheatClaude
BIN="$HOME/.local/bin/cheat-claude"

if ! pkg-config --exists gtk4 libadwaita-1; then
    SHIM="$HOME/.local/share/gtk4-devel-shim/pkgconfig"  # local fallback without -devel packages
    if [[ -d $SHIM ]]; then
        export PKG_CONFIG_PATH="$SHIM:/usr/lib64/pkgconfig:/usr/share/pkgconfig"
    elif command -v apt >/dev/null; then
        echo "Missing build deps: sudo apt install build-essential pkg-config libgtk-4-dev libadwaita-1-dev"; exit 1
    else
        echo "Missing build deps: sudo dnf install gtk4-devel libadwaita-devel"; exit 1
    fi
fi
cargo build --release
install -Dm755 target/release/cheat-claude "$BIN"

# Desktop entry (GNOME only shows notifications of apps that have one) and autostart, hidden.
sed "s|^Exec=cheat-claude|Exec=$BIN|" data/$ID.desktop | install -Dm644 /dev/stdin "$HOME/.local/share/applications/$ID.desktop"
sed "s|^Exec=cheat-claude|Exec=$BIN|" data/cheat-claude-autostart.desktop | install -Dm644 /dev/stdin "$HOME/.config/autostart/$ID.desktop"

# Alt+Z extension, then Alt+S / Alt+C shortcuts + enabling the extension.
ln -sfn "$PWD/gnome-extension" "$HOME/.local/share/gnome-shell/extensions/cheat-claude@maxel"
"$BIN" setup

pkill -x cheat-claude || true
setsid "$BIN" daemon >/dev/null 2>&1 < /dev/null &
echo "Installed. Alt+S: screen · Alt+Z: area (after next login if new) · Alt+C: chat"
