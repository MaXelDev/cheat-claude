//! Fenêtre de chat + surveillance de la file de captures + notifications.
use crate::claude::{self, Ev};
use adw::prelude::*;
use gtk::{gio, glib, pango};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::process::Child;
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

pub const APP_ID: &str = "io.github.maxeldev.CheatClaude";
/// Délai sans nouvelle capture avant l'envoi : regroupe les Alt+S rapprochés.
const GROUP_DELAY: Duration = Duration::from_millis(1500);
const DEFAULT_PROMPT: &str = "Voici ce qu'il y a sur mon écran. Dis-moi en bref ce que tu vois \
d'important ou ce qui cloche, et aide-moi si tu repères un problème.";

pub fn cache_dir() -> PathBuf {
    glib::user_cache_dir().join("cheat-claude")
}

struct State {
    win: adw::ApplicationWindow,
    stack: gtk::Stack,
    list: gtk::Box,
    scroll: gtk::ScrolledWindow,
    entry: gtk::Entry,
    send_btn: gtk::Button,
    title: adw::WindowTitle,
    spinner: adw::Spinner,
    rx: Option<Receiver<Ev>>,
    child: Option<Arc<Mutex<Child>>>,
    reply: Option<(gtk::Label, String)>,
    session: Option<String>,
}

fn session_file() -> PathBuf {
    cache_dir().join("session")
}

fn prompt() -> String {
    std::fs::read_to_string(glib::user_config_dir().join("cheat-claude/prompt.txt"))
        .map(|s| s.trim().to_owned())
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_PROMPT.to_owned())
}

/// Captures prêtes à partir : file non vide et aucune capture depuis GROUP_DELAY.
fn ready_captures(queue: &Path) -> Vec<PathBuf> {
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

/// Markdown minimal → balisage Pango : **gras**, `code`, titres # en gras.
fn markup(text: &str) -> String {
    let esc = glib::markup_escape_text(text).to_string();
    let mut out = String::new();
    for line in esc.lines() {
        let t = line.trim_start_matches('#');
        let line = if t.len() < line.len() && t.starts_with(' ') { format!("**{}**", t.trim()) }
            else if let Some(r) = line.strip_prefix("- ") { format!("• {r}") } else { line.to_owned() };
        let mut l = String::new();
        for (i, part) in line.split("**").enumerate() {
            if i > 0 { l.push_str(if i % 2 == 1 { "<b>" } else { "</b>" }); }
            l.push_str(part);
        }
        if line.matches("**").count() % 2 == 1 { l.push_str("</b>"); }
        let mut m = String::new();
        for (i, part) in l.split('`').enumerate() {
            if i > 0 { m.push_str(if i % 2 == 1 { "<tt>" } else { "</tt>" }); }
            m.push_str(part);
        }
        if l.matches('`').count() % 2 == 1 { m.push_str("</tt>"); }
        out.push_str(&m);
        out.push('\n');
    }
    out.trim_end().to_owned()
}

/// Texte court pour la notification (sans Markdown).
fn preview(text: &str) -> String {
    let flat: String = text.replace("**", "").replace('`', "").replace('#', "")
        .split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= 180 { flat } else { flat.chars().take(180).collect::<String>() + "…" }
}

fn bubble(st: &State, text: &str, mine: bool, images: &[PathBuf]) -> gtk::Label {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 8);
    b.add_css_class("bubble");
    b.add_css_class(if mine { "mine" } else { "claude" });
    b.set_halign(if mine { gtk::Align::End } else { gtk::Align::Start });
    if !images.is_empty() {
        let row = gtk::FlowBox::builder().selection_mode(gtk::SelectionMode::None)
            .max_children_per_line(3).column_spacing(6).row_spacing(6).build();
        for p in images {
            let pic = gtk::Picture::for_filename(p);
            pic.set_content_fit(gtk::ContentFit::Cover);
            pic.set_size_request(120, 72);
            pic.set_overflow(gtk::Overflow::Hidden);
            pic.add_css_class("thumb");
            row.insert(&pic, -1);
        }
        b.append(&row);
    }
    let label = gtk::Label::builder().label(text).wrap(true).wrap_mode(pango::WrapMode::WordChar)
        .xalign(0.0).selectable(true).build();
    b.append(&label);
    st.list.append(&b);
    st.stack.set_visible_child_name("chat");
    let adj = st.scroll.vadjustment();
    glib::idle_add_local_once(move || adj.set_value(adj.upper()));
    label
}

/// En-tête : sous-titre d'état + roue qui tourne pendant que Claude répond.
fn set_busy(st: &State, busy: bool, subtitle: &str) {
    st.title.set_subtitle(subtitle);
    st.spinner.set_visible(busy);
    st.entry.set_sensitive(!busy);
    st.send_btn.set_sensitive(!busy);
    if !busy { st.entry.grab_focus(); }
}

fn send(st: &Rc<RefCell<State>>, images: Vec<PathBuf>, text: String) {
    let mut s = st.borrow_mut();
    let shown = if text == prompt() && !images.is_empty() {
        format!("📸 {} capture(s)", images.len())
    } else {
        text.clone()
    };
    bubble(&s, &shown, true, &images);
    let message = match claude::user_message(&images, &text) {
        Ok(m) => m,
        Err(e) => return set_busy(&s, false, &format!("Capture illisible : {e}")),
    };
    let reply = bubble(&s, "…", false, &[]);
    reply.add_css_class("dim-label");
    s.reply = Some((reply, String::new()));
    let (tx, rx) = channel();
    s.rx = Some(rx);
    set_busy(&s, true, "Réfléchit…");
    s.child = claude::ask(&cache_dir(), s.session.clone(), message, tx);
}

fn notify(app: &gtk::Application, win: &adw::ApplicationWindow, title: &str, body: &str) {
    if win.is_active() {
        return; // déjà sous les yeux
    }
    let n = gio::Notification::new(title);
    n.set_body(Some(body));
    n.set_default_action("app.show");
    app.send_notification(Some("reply"), &n);
}

/// Appelé toutes les 200 ms : lit la réponse en cours, sinon regarde la file.
fn tick(app: &gtk::Application, st: &Rc<RefCell<State>>) {
    let queue = cache_dir().join("queue");
    let mut s = st.borrow_mut();
    if let Some(rx) = &s.rx {
        let evs: Vec<Ev> = rx.try_iter().collect();
        for ev in evs {
            match ev {
                Ev::Delta(t) => {
                    if let Some((l, acc)) = &mut s.reply {
                        l.remove_css_class("dim-label");
                        acc.push_str(&t);
                        l.set_label(acc);
                    }
                }
                Ev::Done { session, text, error } => {
                    if let Some((l, _)) = &s.reply { l.remove_css_class("dim-label"); l.set_markup(&markup(&text)); }
                    if error {
                        // Session peut-être perdue : on repartira d'une conversation neuve.
                        s.session = None;
                        let _ = std::fs::remove_file(session_file());
                        notify(app, &s.win, "Cheat Claude : erreur", &preview(&text));
                    } else {
                        let _ = std::fs::write(session_file(), &session);
                        s.session = Some(session);
                        notify(app, &s.win, "Claude a répondu", &preview(&text));
                    }
                    s.rx = None;
                }
                Ev::Fail(e) => {
                    if let Some((l, _)) = &s.reply { l.set_label(&format!("⚠️ {e}")); }
                    notify(app, &s.win, "Cheat Claude : échec", &preview(&e));
                    s.rx = None;
                }
            }
        }
        if s.rx.is_none() {
            s.child = None;
            s.reply = None;
            set_busy(&s, false, "Prêt");
        }
        return;
    }
    let caps = ready_captures(&queue);
    if caps.is_empty() {
        return;
    }
    // Sortie de la file vers sent/ : gardées pour les miniatures, effacées à la nouvelle conversation.
    let sent = cache_dir().join("sent");
    let _ = std::fs::create_dir_all(&sent);
    let moved: Vec<PathBuf> = caps.iter().filter_map(|p| {
        let dst = sent.join(p.file_name()?);
        std::fs::rename(p, &dst).ok().map(|_| dst)
    }).collect();
    drop(s);
    if !moved.is_empty() {
        send(st, moved, prompt());
    }
}

fn new_conversation(st: &Rc<RefCell<State>>) {
    let mut s = st.borrow_mut();
    // Requête en cours : on la coupe ; ses derniers évènements partent dans le vide (rx lâché).
    if let Some(c) = s.child.take() {
        let _ = c.lock().unwrap().kill();
    }
    s.rx = None;
    s.reply = None;
    set_busy(&s, false, "Prêt");
    s.stack.set_visible_child_name("empty");
    s.session = None;
    let _ = std::fs::remove_file(session_file());
    let _ = std::fs::remove_dir_all(cache_dir().join("sent"));
    while let Some(c) = s.list.first_child() {
        s.list.remove(&c);
    }
}

const CSS: &str = "
.bubble { padding: 10px 14px; border-radius: 18px; }
.bubble.mine { background: @accent_bg_color; color: @accent_fg_color; border-bottom-right-radius: 6px; margin-left: 48px; }
.bubble.claude { background: @card_bg_color; border-bottom-left-radius: 6px; margin-right: 24px;
  box-shadow: 0 1px 3px alpha(black, 0.18); }
.thumb { border-radius: 10px; }
.composer { padding: 8px 10px 10px 10px; }
.composer entry { border-radius: 999px; min-height: 40px; padding: 0 14px; }
";

fn build(app: &gtk::Application) -> Rc<RefCell<State>> {
    let css = gtk::CssProvider::new();
    css.load_from_string(CSS);
    gtk::style_context_add_provider_for_display(&gtk::gdk::Display::default().unwrap(), &css,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);

    let title = adw::WindowTitle::new("Claude", "Prêt");
    let header = adw::HeaderBar::builder().title_widget(&title).build();
    let new_btn = gtk::Button::from_icon_name("chat-message-new-symbolic");
    new_btn.set_tooltip_text(Some("Nouvelle conversation (coupe la réponse en cours)"));
    header.pack_start(&new_btn);
    let spinner = adw::Spinner::new();
    spinner.set_visible(false);
    header.pack_end(&spinner);

    let empty = adw::StatusPage::builder().icon_name("camera-photo-symbolic")
        .title("Montre-moi ton écran")
        .description("<b>Alt+S</b>  tout l'écran\n<b>Alt+Z</b>  une zone\n<b>Alt+C</b>  afficher / cacher ce chat")
        .build();
    empty.add_css_class("compact");
    let list = gtk::Box::new(gtk::Orientation::Vertical, 12);
    list.set_margin_top(12); list.set_margin_bottom(12);
    list.set_margin_start(12); list.set_margin_end(12);
    let scroll = gtk::ScrolledWindow::builder().child(&list).vexpand(true)
        .hscrollbar_policy(gtk::PolicyType::Never).build();
    let stack = gtk::Stack::builder().transition_type(gtk::StackTransitionType::Crossfade).build();
    stack.add_named(&empty, Some("empty"));
    stack.add_named(&scroll, Some("chat"));

    let entry = gtk::Entry::builder().placeholder_text("Écris à Claude…").hexpand(true).build();
    let send_btn = gtk::Button::from_icon_name("go-up-symbolic");
    send_btn.add_css_class("circular");
    send_btn.add_css_class("suggested-action");
    send_btn.set_valign(gtk::Align::Center);
    send_btn.set_tooltip_text(Some("Envoyer"));
    let composer = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    composer.add_css_class("composer");
    composer.append(&entry);
    composer.append(&send_btn);

    let view = adw::ToolbarView::new();
    view.add_top_bar(&header);
    view.set_content(Some(&stack));
    view.add_bottom_bar(&composer);
    let win = adw::ApplicationWindow::builder().application(app).title("Cheat Claude")
        .default_width(420).default_height(640).hide_on_close(true).content(&view).build();

    let session = std::fs::read_to_string(session_file()).ok().map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());
    let st = Rc::new(RefCell::new(State { win, stack, list, scroll, entry: entry.clone(),
        send_btn: send_btn.clone(), title, spinner, rx: None, child: None, reply: None, session }));
    if st.borrow().session.is_some() {
        let s = st.borrow();
        bubble(&s, "Conversation précédente reprise. Le bouton en haut à gauche en démarre une nouvelle.", false, &[]);
    }

    let submit = {
        let st = st.clone();
        move |e: &gtk::Entry| {
            let text = e.text().trim().to_owned();
            if !text.is_empty() && st.borrow().rx.is_none() {
                e.set_text("");
                send(&st, vec![], text);
            }
        }
    };
    let submit2 = submit.clone();
    entry.connect_activate(move |e| submit(e));
    send_btn.connect_clicked(move |_| submit2(&entry));
    let s3 = st.clone();
    new_btn.connect_clicked(move |_| new_conversation(&s3));

    let show = gio::SimpleAction::new("show", None);
    let s4 = st.clone();
    show.connect_activate(move |_, _| s4.borrow().win.present());
    app.add_action(&show);

    let (a, s5) = (app.clone(), st.clone());
    glib::timeout_add_local(Duration::from_millis(200), move || {
        tick(&a, &s5);
        glib::ControlFlow::Continue
    });
    st
}

/// `daemon` : démarre caché. Sinon (toggle / lanceur) : affiche, ou bascule si déjà lancé.
pub fn run(daemon: bool) -> glib::ExitCode {
    let app = adw::Application::builder().application_id(APP_ID).build();
    let state: Rc<RefCell<Option<Rc<RefCell<State>>>>> = Rc::default();
    app.connect_activate(move |app| {
        let mut slot = state.borrow_mut();
        match &*slot {
            None => {
                std::mem::forget(app.hold()); // reste en vie fenêtre cachée
                let st = build(app.upcast_ref());
                if !daemon { st.borrow().win.present(); }
                *slot = Some(st);
            }
            Some(st) => {
                let w = st.borrow().win.clone();
                if w.is_visible() { w.set_visible(false) } else { w.present() }
            }
        }
    });
    app.run_with_args(&["cheat-claude"])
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
    fn markdown() {
        assert_eq!(markup("## Titre\n**a** < `b`"), "<b>Titre</b>\n<b>a</b> &lt; <tt>b</tt>");
        assert_eq!(markup("**ouvert"), "<b>ouvert</b>");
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
