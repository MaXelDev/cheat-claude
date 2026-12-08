//! Historique des conversations : un dossier par conversation (conv.json + ses captures),
//! dans ~/.local/share/cheat-claude/conversations.
use crate::common::data_dir;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize, Clone)]
pub struct Message {
    pub mine: bool,
    pub text: String,
    /// Noms de fichiers des captures, dans le dossier de la conversation.
    pub images: Vec<String>,
    pub time: i64,
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct Conv {
    pub id: String,
    /// Session `claude` à reprendre (--resume) ; None avant la première réponse.
    pub session: Option<String>,
    pub title: String,
    pub updated: i64,
    pub messages: Vec<Message>,
}

pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn root() -> PathBuf {
    data_dir().join("conversations")
}

impl Conv {
    pub fn new() -> Self {
        let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis();
        Conv { id: ms.to_string(), updated: now(), ..Default::default() }
    }

    pub fn dir(&self) -> PathBuf {
        root().join(&self.id)
    }

    pub fn image(&self, name: &str) -> PathBuf {
        self.dir().join(name)
    }

    /// Range les captures (sorties de la file) dans le dossier de la conversation.
    pub fn adopt(&self, files: &[PathBuf]) -> Vec<String> {
        let _ = std::fs::create_dir_all(self.dir());
        files.iter().filter_map(|p| {
            let name = p.file_name()?.to_string_lossy().into_owned();
            let dst = self.image(&name);
            (std::fs::rename(p, &dst).is_ok() || std::fs::copy(p, &dst).is_ok()).then_some(name)
        }).collect()
    }

    pub fn save(&self) {
        let _ = std::fs::create_dir_all(self.dir());
        let _ = std::fs::write(self.dir().join("conv.json"), serde_json::to_string(self).unwrap());
    }

    pub fn is_stale(&self, active_since: i64, minutes: u32) -> bool {
        !self.messages.is_empty() && now() - self.updated.max(active_since) > minutes as i64 * 60
    }
}

fn load(dir: &Path) -> Option<Conv> {
    serde_json::from_str(&std::fs::read_to_string(dir.join("conv.json")).ok()?).ok()
}

/// Toutes les conversations, la plus récente d'abord.
pub fn list() -> Vec<Conv> {
    let mut v: Vec<Conv> = std::fs::read_dir(root()).into_iter().flatten().flatten()
        .filter_map(|e| load(&e.path())).collect();
    v.sort_by_key(|c| std::cmp::Reverse(c.updated));
    v
}

pub fn delete(id: &str) {
    if !id.is_empty() && !id.contains('/') {
        let _ = std::fs::remove_dir_all(root().join(id));
    }
}

/// Titre d'une conversation : début de la première réponse, sans Markdown.
pub fn title_from(text: &str) -> String {
    let flat = crate::common::preview(text);
    let first = flat.split(['.', '!', '?', ':']).next().unwrap_or("").trim();
    let t: String = first.chars().take(42).collect();
    if first.chars().count() > 42 { format!("{t}…") } else if t.is_empty() { "Conversation".into() } else { t }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles() {
        assert_eq!(title_from("**Firefox** plante. Voici pourquoi"), "Firefox plante");
        assert_eq!(title_from(""), "Conversation");
        assert!(title_from(&"mot ".repeat(30)).ends_with('…'));
    }

    #[test]
    fn stale() {
        let mut c = Conv::new();
        assert!(!c.is_stale(0, 1), "vide : jamais périmée");
        c.messages.push(Message { mine: true, text: "x".into(), images: vec![], time: 0 });
        c.updated = now() - 3 * 3600;
        assert!(c.is_stale(0, 120));
        assert!(!c.is_stale(now(), 120), "rouverte à l'instant : on la garde");
    }

    #[test]
    fn delete_guard() {
        delete(""); // ne doit pas effacer le dossier racine
        delete("../x");
    }
}
