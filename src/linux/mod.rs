//! Version Linux (GNOME) : capture par le portail, chat GTK4/libadwaita, extension Alt+Z.
mod chat;
mod history;
mod setup;

use crate::common::queue_dir;

use ashpd::desktop::screenshot::Screenshot;
use std::path::PathBuf;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

/// Décode les %XX d'une URI file:// (les noms GNOME contiennent espaces et accents).
fn uri_to_path(uri: &str) -> PathBuf {
    let s = uri.strip_prefix("file://").unwrap_or(uri).as_bytes();
    let mut out = Vec::with_capacity(s.len());
    let mut i = 0;
    while i < s.len() {
        if s[i] == b'%' && i + 2 < s.len() {
            if let Ok(b) = u8::from_str_radix(std::str::from_utf8(&s[i + 1..i + 3]).unwrap_or(""), 16) {
                out.push(b);
                i += 3;
                continue;
            }
        }
        out.push(s[i]);
        i += 1;
    }
    PathBuf::from(String::from_utf8_lossy(&out).into_owned())
}

/// Capture plein écran silencieuse via le portail, rangée dans la file. (La zone passe par l'extension GNOME.)
async fn capture() -> ashpd::Result<PathBuf> {
    let resp = Screenshot::request().interactive(false).send().await?.response()?;
    let src = uri_to_path(&resp.uri().to_string());
    let dir = queue_dir();
    std::fs::create_dir_all(&dir).expect("création de la file");
    let ms = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis();
    let dst = dir.join(format!("{ms}.png"));
    // Le portail écrit dans ~/Images : on déplace pour ne pas polluer ce dossier.
    if std::fs::rename(&src, &dst).is_err() {
        std::fs::copy(&src, &dst).expect("copie de la capture");
        let _ = std::fs::remove_file(&src);
    }
    Ok(dst)
}

pub fn main() -> gtk::glib::ExitCode {
    match std::env::args().nth(1).as_deref() {
        Some("snap") => snap(),
        Some("setup") => match setup::run() {
            Ok(()) => gtk::glib::ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("{e}");
                gtk::glib::ExitCode::FAILURE
            }
        },
        Some("daemon") => {
            // Paquet .deb : personne n'a lancé install.sh, on configure la session une fois.
            let mark = crate::common::config_dir().join("setup-done");
            if !mark.exists() && setup::run().is_ok() {
                let _ = std::fs::create_dir_all(crate::common::config_dir());
                let _ = std::fs::write(mark, "");
            }
            chat::run(true)
        }
        None | Some("toggle") => chat::run(false),
        Some(_) => {
            eprintln!("usage : cheat-claude [snap|daemon|toggle|setup]");
            gtk::glib::ExitCode::from(2)
        }
    }
}

#[tokio::main(flavor = "current_thread")]
async fn snap() -> gtk::glib::ExitCode {
    let t = Instant::now();
    match capture().await {
        Ok(p) => {
            println!("{} ({} ms)", p.display(), t.elapsed().as_millis());
            gtk::glib::ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("capture échouée : {e}");
            gtk::glib::ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn decode_uri() {
        assert_eq!(
            uri_to_path("file:///home/a/Captures%20d%E2%80%99%C3%A9cran/x.png"),
            PathBuf::from("/home/a/Captures d’écran/x.png")
        );
        assert_eq!(uri_to_path("file:///a/100%"), PathBuf::from("/a/100%"));
    }
}
