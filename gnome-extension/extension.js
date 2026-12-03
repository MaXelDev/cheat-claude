import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import Meta from 'gi://Meta';
import Shell from 'gi://Shell';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';

// UIMode.SCREENSHOT_ONLY de ui/screenshot.js (non exporté) : pas de bascule vidéo.
const SCREENSHOT_ONLY = 2;
const ACCEL = '<Alt>z';

export default class CheatClaude extends Extension {
    enable() {
        this._action = global.display.grab_accelerator(ACCEL, Meta.KeyBindingFlags.NONE);
        if (this._action === Meta.KeyBindingAction.NONE) {
            console.warn(`cheat-claude: ${ACCEL} déjà pris`);
            return;
        }
        this._name = Meta.external_binding_name_for_action(this._action);
        Main.wm.allowKeybinding(this._name, Shell.ActionMode.NORMAL);
        global.display.connectObject('accelerator-activated', (d, action) => {
            if (action === this._action)
                this._zone();
        }, this);
    }

    disable() {
        global.display.disconnectObject(this);
        Main.screenshotUI.disconnectObject(this);
        if (this._name) {
            global.display.ungrab_accelerator(this._action);
            Main.wm.allowKeybinding(this._name, Shell.ActionMode.NONE);
        }
        this._action = this._name = null;
    }

    _zone() {
        const ui = Main.screenshotUI;
        ui.disconnectObject(this);
        ui.connectObject(
            'screenshot-taken', (u, file) => {
                ui.disconnectObject(this);
                this._enqueue(file);
            },
            'closed', () => ui.disconnectObject(this),
            this);
        ui.open(SCREENSHOT_ONLY).catch(e => {
            ui.disconnectObject(this);
            logError(e, 'cheat-claude');
        });
    }

    // Copie (pas déplacement) : la capture reste aussi dans ~/Images comme une capture GNOME normale.
    _enqueue(file) {
        try {
            const dir = GLib.build_filenamev([GLib.get_user_cache_dir(), 'cheat-claude', 'queue']);
            GLib.mkdir_with_parents(dir, 0o755);
            const dest = Gio.File.new_for_path(GLib.build_filenamev([dir, `${Date.now()}.png`]));
            file.copy(dest, Gio.FileCopyFlags.NONE, null, null);
        } catch (e) {
            logError(e, 'cheat-claude: copie impossible');
            Main.notifyError('Cheat Claude', 'Capture non ajoutée à la file');
        }
    }
}
