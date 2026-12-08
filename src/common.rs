//! Partagé Linux / Windows : dossiers, file de captures, consigne, aperçu de notification.
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// Délai sans nouvelle capture avant l'envoi : regroupe les captures rapprochées.
pub const GROUP_DELAY: Duration = Duration::from_millis(1500);
const DEFAULT_PROMPT: &str = "Voici ce qu'il y a sur mon écran. Dis-moi en bref ce que tu vois \
d'important ou ce qui cloche, et aide-moi si tu repères un problème.";

fn dir(var: &str, fallback: &str) -> PathBuf {
    std::env::var_os(var).map(PathBuf::from).filter(|p| p.is_absolute())
        .unwrap_or_else(|| crate::claude::home().join(fallback)).join("cheat-claude")
}

/// ~/.cache/cheat-claude (Linux) ou %LOCALAPPDATA%\cheat-claude (Windows).
pub fn cache_dir() -> PathBuf {
    if cfg!(windows) { dir("LOCALAPPDATA", "AppData/Local") } else { dir("XDG_CACHE_HOME", ".cache") }
}

/// ~/.config/cheat-claude (Linux) ou %APPDATA%\cheat-claude (Windows).
pub fn config_dir() -> PathBuf {
    if cfg!(windows) { dir("APPDATA", "AppData/Roaming") } else { dir("XDG_CONFIG_HOME", ".config") }
}

/// ~/.local/share/cheat-claude (Linux) ou %LOCALAPPDATA%\cheat-claude (Windows) : historique durable.
#[cfg_attr(windows, allow(dead_code))] // historique pas encore porté sous Windows
pub fn data_dir() -> PathBuf {
    if cfg!(windows) { dir("LOCALAPPDATA", "AppData/Local") } else { dir("XDG_DATA_HOME", ".local/share") }
}

/// Réglages modifiables dans l'appli (config.json).
#[derive(serde::Serialize, serde::Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Config {
    /// Nom affiché de l'appli (fenêtre, lanceur, en-tête des notifications).
    pub name: String,
    /// Inactivité (minutes) après laquelle un envoi ouvre une nouvelle conversation.
    pub new_after_min: u32,
}

impl Default for Config {
    fn default() -> Self {
        Config { name: "Cheat Claude".into(), new_after_min: 120 }
    }
}

impl Config {
    pub fn load() -> Self {
        std::fs::read_to_string(config_dir().join("config.json")).ok()
            .and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }

    #[cfg_attr(windows, allow(dead_code))] // pas d'écran de réglages sous Windows
    pub fn save(&self) {
        let _ = std::fs::create_dir_all(config_dir());
        let _ = std::fs::write(config_dir().join("config.json"), serde_json::to_string_pretty(self).unwrap());
    }
}

pub fn queue_dir() -> PathBuf {
    cache_dir().join("queue")
}

#[cfg_attr(not(windows), allow(dead_code))] // Linux : historique dans linux/history.rs
pub fn session_file() -> PathBuf {
    cache_dir().join("session")
}

#[cfg_attr(not(windows), allow(dead_code))] // Linux : historique dans linux/history.rs
pub fn load_session() -> Option<String> {
    std::fs::read_to_string(session_file()).ok().map(|s| s.trim().to_owned()).filter(|s| !s.is_empty())
}

/// Consigne envoyée avec les captures ; surchargeable par prompt.txt.
pub fn prompt() -> String {
    std::fs::read_to_string(config_dir().join("prompt.txt"))
        .map(|s| s.trim().to_owned())
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_PROMPT.to_owned())
}

/// Captures prêtes à partir : file non vide et aucune capture depuis GROUP_DELAY.
pub fn ready_captures(queue: &Path) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(queue) else { return vec![] };
    let mut files: Vec<PathBuf> = rd.flatten().map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "png")).collect();
    let newest = files.iter().filter_map(|p| p.metadata().and_then(|m| m.modified()).ok()).max();
    match newest {
        Some(t) if SystemTime::now().duration_since(t).unwrap_or_default() >= GROUP_DELAY => {
            files.sort();
            files
        }
        _ => vec![],
    }
}

/// Sort les captures prêtes de la file vers sent/ (gardées pour les miniatures,
/// effacées à la nouvelle conversation) et renvoie leurs nouveaux chemins.
pub fn take_ready() -> Vec<PathBuf> {
    let caps = ready_captures(&queue_dir());
    if caps.is_empty() {
        return caps;
    }
    let sent = cache_dir().join("sent");
    let _ = std::fs::create_dir_all(&sent);
    caps.iter().filter_map(|p| {
        let dst = sent.join(p.file_name()?);
        std::fs::rename(p, &dst).ok().map(|_| dst)
    }).collect()
}

/// Nouvelle conversation : oublie la session et les captures envoyées.
#[cfg_attr(not(windows), allow(dead_code))] // Linux : historique dans linux/history.rs
pub fn reset() {
    let _ = std::fs::remove_file(session_file());
    let _ = std::fs::remove_dir_all(cache_dir().join("sent"));
}

/// Texte court pour la notification (sans Markdown).
pub fn preview(text: &str) -> String {
    let flat: String = text.replace("**", "").replace('`', "").replace('#', "")
        .split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= 180 { flat } else { flat.chars().take(180).collect::<String>() + "…" }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_short() {
        assert_eq!(preview("**Salut**\n\n`ok`"), "Salut ok");
        let long = "a ".repeat(200);
        assert!(preview(&long).ends_with('…'));
    }

    #[test]
    fn config_defaults() {
        let c: Config = serde_json::from_str(r#"{"name":"Jarvis"}"#).unwrap();
        assert_eq!(c, Config { name: "Jarvis".into(), new_after_min: 120 });
        assert_eq!(serde_json::from_str::<Config>("{}").unwrap(), Config::default());
    }

    #[test]
    fn grouping() {
        let dir = std::env::temp_dir().join(format!("cc-q-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("1.png"), b"x").unwrap();
        assert!(ready_captures(&dir).is_empty(), "trop récente : on attend");
        let old = SystemTime::now() - Duration::from_secs(5);
        std::fs::File::options().write(true).open(dir.join("1.png")).unwrap().set_modified(old).unwrap();
        assert_eq!(ready_captures(&dir).len(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
