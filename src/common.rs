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

pub fn queue_dir() -> PathBuf {
    cache_dir().join("queue")
}

pub fn session_file() -> PathBuf {
    cache_dir().join("session")
}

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
