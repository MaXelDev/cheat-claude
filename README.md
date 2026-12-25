# Cheat Claude

Show your screen to Claude with one key. Take a screenshot, it goes straight to Claude, and the
answer pops up as a desktop notification. A small floating chat lets you read the full reply and keep talking.

| Shortcut | Action |
|---|---|
| **Alt+S** | Capture the screen and send it to Claude |
| **Alt+Z** | Capture an area (native tool of your system) and send it |
| **Alt+C** | Show / hide the chat |

- Screenshots taken less than 1.5 s apart are sent together in one message.
- The chat keeps the conversation going; the new-conversation button starts over
  (and stops a reply in progress).
- **History** (Linux): every conversation is kept with its screenshots. Open the panel with ☰ or
  **Ctrl+H**, pick an old conversation and keep sending screenshots to it. After a period without
  sending (2 h by default) the next screenshot starts a new conversation automatically.
- **Settings** (Linux, ⚙): rename the app (window, launcher, notifications) and change the
  inactivity delay.
- The text sent with screenshots can be changed in `prompt.txt` (see *Files* below).

It runs on your **Claude Code** subscription: the `claude` CLI must be installed and logged in.
No API key needed. The chat runs Claude without tools and without your Claude Code settings,
CLAUDE.md or hooks: it only talks.

## Linux (GNOME, Wayland)

Fedora, Ubuntu 24.04+ and Debian 13+, GNOME 46 to 50.

- **Alt+S** uses the XDG screenshot portal (silent, no prompt).
- **Alt+Z** opens GNOME's own area screenshot tool through a tiny GNOME Shell extension
  (`cheat-claude@maxel`), with no confirmation dialog.
- Replies arrive as GNOME notifications; clicking one opens the chat (GTK 4 / libadwaita).

### Ubuntu / Debian: `.deb` package

```
sudo apt install ./cheat-claude_0.2.0-1_amd64.deb
```
Log out and back in. On first start it sets up the Alt+S / Alt+C shortcuts and enables the
Alt+Z extension for your user.

Build the package yourself (inside an Ubuntu 24.04 container, needs `podman`):
```
packaging/build-deb.sh        # → dist/cheat-claude_<version>_amd64.deb
```

### From source (any GNOME distro)

```
# Ubuntu/Debian: sudo apt install build-essential pkg-config libgtk-4-dev libadwaita-1-dev
# Fedora:        sudo dnf install gtk4-devel libadwaita-devel
./install.sh
```
`install.sh` builds, installs to `~/.local/bin`, adds the launcher and autostart entry, the
shortcuts and the extension, then starts the background process. Log out and back in once so
GNOME loads the extension (Alt+Z).

Commands: `cheat-claude daemon` (background, hidden), `cheat-claude toggle` (show/hide chat),
`cheat-claude snap` (full-screen capture), `cheat-claude setup` (shortcuts + extension).

## Windows 10 / 11

> Run on a real Windows 11 machine since v0.1.1. Windows 10 is untested. Reports welcome.

- Single `cheat-claude.exe`, no installer. Run it once: it stays in the background (hidden),
  registers itself to start at login (`HKCU\…\Run`), and listens for the shortcuts.
- **Alt+S** captures the monitor under the mouse.
- **Alt+Z** opens Windows' Snipping overlay (like Win+Shift+S); the area you pick is read from
  the clipboard and sent.
- **Alt+C** shows/hides the chat (egui). Closing the window only hides it.
- Replies arrive as Windows notifications.
- Needs Claude Code for Windows (`claude.exe` from the native installer, or `claude.cmd` from npm).

Cross-compile from Linux (MinGW inside a container, needs `podman`):
```
packaging/build-windows.sh    # → dist/cheat-claude.exe
```
On Windows itself: `cargo build --release`.

## Files

| | Linux | Windows |
|---|---|---|
| Queue of screenshots to send | `~/.cache/cheat-claude/` | `%LOCALAPPDATA%\cheat-claude\` |
| Conversation history (with screenshots) | `~/.local/share/cheat-claude/conversations/` | not yet: current conversation only |
| `config.json` (name, delay), `prompt.txt` | `~/.config/cheat-claude/` | `%APPDATA%\cheat-claude\` |

On Linux, deleting a conversation from the history deletes its screenshots. On Windows, sent
screenshots are deleted when you start a new conversation.

Developer tool: `packaging/screenshots.sh` renders the Linux UI to PNGs in an invisible headless
compositor with sample data.

## License

MIT
