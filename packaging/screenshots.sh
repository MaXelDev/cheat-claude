#!/usr/bin/env bash
# Renders the Linux UI to PNGs in an invisible headless compositor, with throwaway sample data.
# Usage: packaging/screenshots.sh [out_dir]   (needs mutter; touches nothing of the real user data)
set -euo pipefail
cd "$(dirname "$0")/.."
OUT=$(realpath -m "${1:-dist/screenshots}")
mkdir -p "$OUT"
cargo build --release -q
T=$(mktemp -d)
trap 'rm -rf "$T"' EXIT
C="$T/data/cheat-claude/conversations"
now=$(date +%s)
mkdir -p "$C/1" "$C/2" "$T/config"
# Sample screenshot: the app icon rendered at 800x450.
gdk-pixbuf-thumbnailer -s 800 /usr/share/icons/Adwaita/scalable/devices/camera-photo.svg "$C/1/shot.png" 2>/dev/null \
    || cp /usr/share/pixmaps/fedora-logo.png "$C/1/shot.png" 2>/dev/null || true
cat > "$C/1/conv.json" <<JSON
{"id":"1","session":null,"title":"Erreur de compilation GTK","updated":$now,"messages":[
 {"mine":true,"text":"📸 1 capture(s)","images":["shot.png"],"time":$((now-120))},
 {"mine":false,"text":"**Erreur de compilation** : la fonction \`set_content_fit\` n'existe qu'à partir de GTK 4.8.\n\n- Active la feature \`v4_8\` dans Cargo.toml\n- Ou remplace par \`set_keep_aspect_ratio\`","images":[],"time":$((now-110))},
 {"mine":true,"text":"Et pour Ubuntu 24.04 ?","images":[],"time":$((now-60))},
 {"mine":false,"text":"Ubuntu 24.04 a GTK 4.14, donc c'est bon.","images":[],"time":$((now-50))}]}
JSON
cat > "$C/2/conv.json" <<JSON
{"id":"2","session":null,"title":"Firefox affiche une page blanche","updated":$((now-90000)),"messages":[
 {"mine":true,"text":"📸 2 capture(s)","images":[],"time":$((now-90000))}]}
JSON
dbus-run-session -- bash -c '
    mutter --headless --wayland --no-x11 --virtual-monitor 900x760 --wayland-display cheat-shot >/dev/null 2>&1 &
    sleep 2
    WAYLAND_DISPLAY=cheat-shot GDK_BACKEND=wayland XDG_DATA_HOME="'"$T"'/data" XDG_CONFIG_HOME="'"$T"'/config" \
        XDG_CACHE_HOME="'"$T"'/cache" CHEAT_CLAUDE_SNAPSHOT="'"$OUT"'" timeout 30 target/release/cheat-claude toggle
    kill %1 2>/dev/null || true
'
ls "$OUT"
