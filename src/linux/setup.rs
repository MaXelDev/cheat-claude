//! Configuration GNOME de l'utilisateur : raccourcis Alt+S / Alt+C et activation de l'extension Alt+Z.
//! Lancé par install.sh, et une fois automatiquement par le démon (cas du paquet .deb).
use gtk::gio;
use gtk::prelude::*;

const KEYS: &str = "org.gnome.settings-daemon.plugins.media-keys";
const BASE: &str = "/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings";
const EXT: &str = "cheat-claude@maxel";

fn has_schema(id: &str) -> bool {
    gio::SettingsSchemaSource::default().and_then(|s| s.lookup(id, true)).is_some()
}

fn add_key(name: &str, binding: &str, command: &str) {
    let path = format!("{BASE}/{name}/");
    let keys = gio::Settings::new(KEYS);
    let mut list: Vec<String> = keys.strv("custom-keybindings").iter().map(|s| s.to_string()).collect();
    if !list.contains(&path) {
        list.push(path.clone());
        let _ = keys.set_strv("custom-keybindings", list.iter().map(String::as_str).collect::<Vec<_>>());
    }
    let k = gio::Settings::with_path(&format!("{KEYS}.custom-keybinding"), &path);
    let _ = k.set_string("name", &format!("Cheat Claude : {name}"));
    let _ = k.set_string("binding", binding);
    let _ = k.set_string("command", command);
}

pub fn run() -> Result<(), String> {
    if !has_schema(KEYS) || !has_schema("org.gnome.shell") {
        return Err("bureau GNOME introuvable : raccourcis à créer à la main".into());
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let exe = exe.display();
    add_key("cheat-claude-snap", "<Alt>s", &format!("'{exe}' snap"));
    add_key("cheat-claude-chat", "<Alt>c", &format!("'{exe}' toggle"));
    // Activer via la clé gsettings marche même si l'extension vient d'être installée.
    let shell = gio::Settings::new("org.gnome.shell");
    let mut on: Vec<String> = shell.strv("enabled-extensions").iter().map(|s| s.to_string()).collect();
    if !on.iter().any(|e| e == EXT) {
        on.push(EXT.into());
        let _ = shell.set_strv("enabled-extensions", on.iter().map(String::as_str).collect::<Vec<_>>());
    }
    gio::Settings::sync();
    Ok(())
}
