//! Lance `claude -p` en arrière-plan et renvoie le flux de la réponse.
use gtk::glib;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

pub enum Ev {
    Delta(String),
    Done { session: String, text: String, error: bool },
    Fail(String),
}

const SYSTEM: &str = "Tu es Claude, dans un petit chat flottant de bureau : l'utilisateur t'envoie \
des captures de son écran (Fedora GNOME) par raccourci clavier et des questions. Tu n'as aucun outil \
et ne peux rien exécuter : réponds seulement par du texte. Réponds en français, court et direct, \
avec peu de mise en forme Markdown.";

/// Message utilisateur au format stream-json : images en base64 puis texte.
pub fn user_message(images: &[PathBuf], text: &str) -> std::io::Result<String> {
    let mut content = Vec::new();
    for p in images {
        let data = glib::base64_encode(&std::fs::read(p)?);
        content.push(json!({"type": "image", "source":
            {"type": "base64", "media_type": "image/png", "data": data.as_str()}}));
    }
    content.push(json!({"type": "text", "text": text}));
    Ok(json!({"type": "user", "message": {"role": "user", "content": content}}).to_string())
}

/// Une ligne de sortie stream-json → évènement utile (ou rien).
pub fn parse_line(line: &str) -> Option<Ev> {
    let v: Value = serde_json::from_str(line).ok()?;
    match v["type"].as_str()? {
        "stream_event" if v["event"]["delta"]["type"] == "text_delta" => {
            Some(Ev::Delta(v["event"]["delta"]["text"].as_str()?.to_owned()))
        }
        "result" => Some(Ev::Done {
            session: v["session_id"].as_str().unwrap_or_default().to_owned(),
            text: v["result"].as_str().unwrap_or_default().to_owned(),
            error: v["is_error"].as_bool().unwrap_or(false),
        }),
        _ => None,
    }
}

fn claude_bin() -> PathBuf {
    // Lancé depuis GNOME (autostart), ~/.local/bin n'est pas toujours dans le PATH.
    let local = glib::home_dir().join(".local/bin/claude");
    if local.exists() { local } else { PathBuf::from("claude") }
}

/// Lance la requête ; les évènements arrivent par `tx`. Le `Child` renvoyé permet d'annuler (kill).
pub fn ask(cwd: &Path, session: Option<String>, message: String, tx: Sender<Ev>) -> Option<Arc<Mutex<Child>>> {
    let mut cmd = Command::new(claude_bin());
    // --setting-sources "" : ni CLAUDE.md, ni hooks, ni mémoire de l'utilisateur
    // (sinon ce Claude se croit dans Claude Code et « joue » des commandes au lieu de répondre).
    cmd.current_dir(cwd)
        .args(["-p", "--input-format", "stream-json", "--output-format", "stream-json",
               "--verbose", "--include-partial-messages", "--tools", "", "--strict-mcp-config",
               "--setting-sources", "", "--effort", "low", "--system-prompt", SYSTEM])
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    if let Some(s) = &session {
        cmd.args(["--resume", s]);
    }
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            let _ = tx.send(Ev::Fail(format!("claude introuvable : {e}")));
            return None;
        }
    };
    let (mut stdin, stdout, mut stderr) =
        (child.stdin.take().unwrap(), child.stdout.take().unwrap(), child.stderr.take().unwrap());
    let child = Arc::new(Mutex::new(child));
    let handle = child.clone();
    std::thread::spawn(move || {
        let _ = writeln!(stdin, "{message}");
        drop(stdin); // fin de l'entrée : claude traite le message puis s'arrête
        let err_thread = std::thread::spawn(move || {
            let mut s = String::new();
            let _ = stderr.read_to_string(&mut s);
            s
        });
        let mut done = false;
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if let Some(ev) = parse_line(&line) {
                done |= matches!(ev, Ev::Done { .. });
                let _ = tx.send(ev);
            }
        }
        let _ = child.lock().unwrap().wait();
        let err = err_thread.join().unwrap_or_default();
        if !done {
            let tail: String = err.lines().rev().take(3).collect::<Vec<_>>().join(" / ");
            let _ = tx.send(Ev::Fail(if tail.is_empty() { "claude s'est arrêté sans réponse".into() } else { tail }));
        }
    });
    Some(handle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse() {
        let d = r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"Salut"}}}"#;
        assert!(matches!(parse_line(d), Some(Ev::Delta(t)) if t == "Salut"));
        let th = r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"thinking_delta","thinking":"x"}}}"#;
        assert!(parse_line(th).is_none());
        let r = r#"{"type":"result","session_id":"abc","result":"Fini","is_error":false}"#;
        assert!(matches!(parse_line(r), Some(Ev::Done { session, text, error: false }) if session == "abc" && text == "Fini"));
        assert!(parse_line("pas du json").is_none());
    }

    #[test]
    fn message() {
        let dir = std::env::temp_dir().join(format!("cc-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let img = dir.join("a.png");
        std::fs::write(&img, b"abc").unwrap();
        let v: Value = serde_json::from_str(&user_message(&[img], "Salut").unwrap()).unwrap();
        assert_eq!(v["message"]["content"][0]["source"]["data"], "YWJj");
        assert_eq!(v["message"]["content"][1]["text"], "Salut");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
