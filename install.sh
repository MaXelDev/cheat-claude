#!/usr/bin/env bash
# Installe Cheat Claude pour l'utilisateur courant (sans sudo).
set -euo pipefail
cd "$(dirname "$0")"
ID=io.github.maxeldev.CheatClaude
BIN="$HOME/.local/bin/cheat-claude"

# Sans gtk4-devel : faux .pc locaux (voir README).
pkg-config --exists gtk4 || export PKG_CONFIG_PATH="$HOME/.local/share/gtk4-devel-shim/pkgconfig:/usr/lib64/pkgconfig:/usr/share/pkgconfig"
cargo build --release
install -Dm755 target/release/cheat-claude "$BIN"

# Lanceur : nécessaire pour que GNOME affiche les notifications de l'appli.
install -Dm644 /dev/stdin "$HOME/.local/share/applications/$ID.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=Cheat Claude
Comment=Envoie des captures d'écran à Claude
Exec=$BIN toggle
Icon=camera-photo-symbolic
Categories=Utility;
StartupNotify=false
EOF
# Démarrage auto, fenêtre cachée.
install -Dm644 /dev/stdin "$HOME/.config/autostart/$ID.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=Cheat Claude
Exec=$BIN daemon
Icon=camera-photo-symbolic
NoDisplay=true
X-GNOME-Autostart-enabled=true
EOF

# Raccourcis GNOME : Alt+S capture, Alt+C chat (Alt+Z est géré par l'extension).
KEYS=org.gnome.settings-daemon.plugins.media-keys
BASE=/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings
add_key() { # nom, raccourci, commande
    local path="$BASE/$1/" list
    list=$(gsettings get $KEYS custom-keybindings)
    if [[ $list != *"$path"* ]]; then
        if [[ $list == "@as []" || $list == "[]" ]]; then list="['$path']"; else list="${list%]}, '$path']"; fi
        gsettings set $KEYS custom-keybindings "$list"
    fi
    gsettings set $KEYS.custom-keybinding:"$path" name "Cheat Claude : $1"
    gsettings set $KEYS.custom-keybinding:"$path" binding "$2"
    gsettings set $KEYS.custom-keybinding:"$path" command "$3"
}
add_key cheat-claude-snap '<Alt>s' "$BIN snap"
add_key cheat-claude-chat '<Alt>c' "$BIN toggle"

# Extension Alt+Z (chargée par GNOME à la prochaine connexion).
ln -sfn "$PWD/gnome-extension" "$HOME/.local/share/gnome-shell/extensions/cheat-claude@maxel"
gnome-extensions enable cheat-claude@maxel 2>/dev/null \
    || echo "Extension : se déconnecter/reconnecter puis : gnome-extensions enable cheat-claude@maxel"

# (Re)lance le démon.
pkill -x cheat-claude || true
setsid "$BIN" daemon >/dev/null 2>&1 < /dev/null &
echo "Installé. Alt+S : capture · Alt+Z : zone · Alt+C : chat"
