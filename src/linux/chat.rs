//! Fenêtre de chat (historique, réglages) + surveillance de la file de captures + notifications.
use super::history::{self, now, Conv, Message};
use crate::claude::{self, Ev};
use crate::common::*;
use adw::prelude::*;
use gtk::{gio, glib, pango};
use std::cell::RefCell;
use std::path::PathBuf;
use std::process::Child;
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const APP_ID: &str = "io.github.maxeldev.CheatClaude";

struct State {
    app: gtk::Application,
    win: adw::ApplicationWindow,
    split: adw::OverlaySplitView,
    toasts: adw::ToastOverlay,
    stack: gtk::Stack,
    list: gtk::Box,
    scroll: gtk::ScrolledWindow,
    entry: gtk::Entry,
    send_btn: gtk::Button,
    title: adw::WindowTitle,
    avatar: adw::Avatar,
    spinner: gtk::Spinner,
    history: gtk::ListBox,
    cfg: Config,
    conv: Conv,
    /// Moment où la conversation a été ouverte : la rouvrir depuis l'historique la « réveille ».
    active_since: i64,
    rx: Option<Receiver<Ev>>,
    child: Option<Arc<Mutex<Child>>>,
    reply: Option<(gtk::Label, String)>,
}

type St = Rc<RefCell<State>>;

/// Markdown minimal → balisage Pango : **gras**, `code`, titres # en gras, puces.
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

fn local(ts: i64) -> Option<glib::DateTime> {
    glib::DateTime::from_unix_local(ts).ok()
}

fn hhmm(ts: i64) -> String {
    local(ts).and_then(|d| d.format("%H:%M").ok()).map(|s| s.to_string()).unwrap_or_default()
}

/// Rubrique de l'historique : Aujourd'hui, Hier ou Plus ancien.
fn day_group(ts: i64, now: &glib::DateTime) -> &'static str {
    let Some(d) = local(ts) else { return "Plus ancien" };
    let same = |a: &glib::DateTime, b: &glib::DateTime| a.ymd() == b.ymd();
    if same(&d, now) { "Aujourd'hui" }
    else if now.add_days(-1).is_ok_and(|y| same(&d, &y)) { "Hier" }
    else { "Plus ancien" }
}

fn toast(s: &State, text: &str) {
    s.toasts.add_toast(adw::Toast::builder().title(text).timeout(2).build());
}

/// Une bulle de message : (avatar) + bulle + ligne heure / copier.
fn bubble(s: &State, text: &str, mine: bool, images: &[PathBuf], time: i64) -> gtk::Label {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    row.set_halign(if mine { gtk::Align::End } else { gtk::Align::Start });
    if !mine {
        let av = adw::Avatar::new(28, Some("Claude"), true);
        av.set_valign(gtk::Align::Start);
        av.add_css_class("claude-avatar");
        row.append(&av);
    }
    let col = gtk::Box::new(gtk::Orientation::Vertical, 3);
    let b = gtk::Box::new(gtk::Orientation::Vertical, 8);
    b.add_css_class("bubble");
    b.add_css_class(if mine { "mine" } else { "claude" });
    if !images.is_empty() {
        let flow = gtk::FlowBox::builder().selection_mode(gtk::SelectionMode::None)
            .max_children_per_line(3).column_spacing(6).row_spacing(6).build();
        for p in images {
            let pic = gtk::Picture::for_filename(p);
            pic.set_content_fit(gtk::ContentFit::Cover);
            pic.set_size_request(132, 80);
            pic.set_overflow(gtk::Overflow::Hidden);
            pic.add_css_class("thumb");
            pic.set_cursor_from_name(Some("pointer"));
            pic.set_tooltip_text(Some("Ouvrir en grand"));
            let (file, win) = (gio::File::for_path(p), s.win.clone());
            let click = gtk::GestureClick::new();
            click.connect_released(move |_, _, _, _| {
                gtk::FileLauncher::new(Some(&file)).launch(Some(&win), gio::Cancellable::NONE, |_| {});
            });
            pic.add_controller(click);
            flow.insert(&pic, -1);
        }
        b.append(&flow);
    }
    let label = gtk::Label::builder().wrap(true).wrap_mode(pango::WrapMode::WordChar)
        .xalign(0.0).selectable(true).max_width_chars(46).build();
    if mine { label.set_label(text) } else { label.set_markup(&markup(text)) }
    b.append(&label);
    col.append(&b);

    let meta = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    meta.set_halign(if mine { gtk::Align::End } else { gtk::Align::Start });
    meta.add_css_class("meta");
    meta.append(&gtk::Label::new(Some(&hhmm(time))));
    if !mine {
        let copy = gtk::Button::from_icon_name("edit-copy-symbolic");
        copy.add_css_class("flat");
        copy.add_css_class("meta-btn");
        copy.set_tooltip_text(Some("Copier la réponse"));
        let (l, toasts) = (label.clone(), s.toasts.clone());
        copy.connect_clicked(move |b| {
            b.clipboard().set_text(&l.text());
            toasts.add_toast(adw::Toast::builder().title("Réponse copiée").timeout(2).build());
        });
        meta.append(&copy);
    }
    col.append(&meta);
    row.append(&col);
    s.list.append(&row);
    s.stack.set_visible_child_name("chat");
    let adj = s.scroll.vadjustment();
    glib::idle_add_local_once(move || adj.set_value(adj.upper()));
    label
}

/// Réaffiche la conversation courante.
fn show_conv(s: &State) {
    while let Some(c) = s.list.first_child() {
        s.list.remove(&c);
    }
    for m in &s.conv.messages {
        let imgs: Vec<PathBuf> = m.images.iter().map(|n| s.conv.image(n)).collect();
        bubble(s, &m.text, m.mine, &imgs, m.time);
    }
    s.stack.set_visible_child_name(if s.conv.messages.is_empty() { "empty" } else { "chat" });
}

/// En-tête : sous-titre d'état + roue qui tourne pendant que Claude répond.
fn set_busy(s: &State, busy: bool, subtitle: &str) {
    s.title.set_subtitle(subtitle);
    s.spinner.set_visible(busy);
    s.spinner.set_spinning(busy);
    s.entry.set_sensitive(!busy);
    s.send_btn.set_sensitive(!busy);
    if !busy { s.entry.grab_focus(); }
}

fn refresh_history(st: &St) {
    let s = st.borrow();
    let lb = &s.history;
    while let Some(c) = lb.first_child() {
        lb.remove(&c);
    }
    let today = glib::DateTime::now_local().unwrap();
    let mut group = "";
    for c in history::list() {
        let g = day_group(c.updated, &today);
        if g != group {
            group = g;
            let h = gtk::Label::builder().label(g).xalign(0.0).build();
            h.add_css_class("history-group");
            let r = gtk::ListBoxRow::builder().child(&h).selectable(false).activatable(false).build();
            lb.append(&r);
        }
        let title = if c.title.is_empty() { "Nouvelle conversation".to_owned() } else { c.title.clone() };
        let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
        text.set_hexpand(true);
        text.append(&gtk::Label::builder().label(&title).xalign(0.0)
            .ellipsize(pango::EllipsizeMode::End).build());
        let sub = gtk::Label::builder().label(format!("{} · {} message(s)", hhmm(c.updated), c.messages.len()))
            .xalign(0.0).build();
        sub.add_css_class("dim-label");
        sub.add_css_class("caption");
        text.append(&sub);
        let del = gtk::Button::from_icon_name("user-trash-symbolic");
        del.add_css_class("flat");
        del.set_valign(gtk::Align::Center);
        del.set_tooltip_text(Some("Supprimer cette conversation"));
        let (st2, id) = (st.clone(), c.id.clone());
        del.connect_clicked(move |_| delete_conv(&st2, &id));
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        line.append(&text);
        line.append(&del);
        let r = gtk::ListBoxRow::builder().child(&line).build();
        r.set_widget_name(&c.id);
        lb.append(&r);
        if c.id == s.conv.id {
            lb.select_row(Some(&r));
        }
    }
}

fn open_conv(st: &St, id: &str) {
    {
        let mut s = st.borrow_mut();
        if s.rx.is_some() {
            return toast(&s, "Attends la fin de la réponse");
        }
        if s.conv.id != id {
            let Some(c) = history::list().into_iter().find(|c| c.id == id) else { return };
            s.conv = c;
            show_conv(&s);
        }
        s.active_since = now();
        s.split.set_show_sidebar(false);
    }
    refresh_history(st);
}

fn delete_conv(st: &St, id: &str) {
    history::delete(id);
    let current = st.borrow().conv.id == id;
    if current {
        new_conversation(st);
    } else {
        refresh_history(st);
    }
}

fn new_conversation(st: &St) {
    {
        let mut s = st.borrow_mut();
        // Requête en cours : on la coupe ; ses derniers évènements partent dans le vide (rx lâché).
        if let Some(c) = s.child.take() {
            let _ = c.lock().unwrap().kill();
        }
        s.rx = None;
        s.reply = None;
        set_busy(&s, false, "Prêt");
        s.conv = Conv::new();
        s.active_since = now();
        show_conv(&s);
        s.split.set_show_sidebar(false);
    }
    refresh_history(st);
}

fn send(st: &St, files: Vec<PathBuf>, text: String, capture: bool) {
    {
        let mut s = st.borrow_mut();
        if s.conv.is_stale(s.active_since, s.cfg.new_after_min) {
            s.conv = Conv::new();
            s.active_since = now();
            show_conv(&s);
            toast(&s, "Nouvelle conversation (inactivité)");
        }
        let names = s.conv.adopt(&files);
        let paths: Vec<PathBuf> = names.iter().map(|n| s.conv.image(n)).collect();
        let shown = if capture { format!("📸 {} capture(s)", paths.len()) } else { text.clone() };
        let t = now();
        s.conv.messages.push(Message { mine: true, text: shown.clone(), images: names, time: t });
        s.conv.updated = t;
        s.conv.save();
        bubble(&s, &shown, true, &paths, t);
        let message = match claude::user_message(&paths, &text) {
            Ok(m) => m,
            Err(e) => return set_busy(&s, false, &format!("Capture illisible : {e}")),
        };
        let reply = bubble(&s, "…", false, &[], t);
        reply.add_css_class("dim-label");
        s.reply = Some((reply, String::new()));
        let (tx, rx) = channel();
        s.rx = Some(rx);
        set_busy(&s, true, "Réfléchit…");
        s.child = claude::ask(&cache_dir(), s.conv.session.clone(), message, tx);
    }
    refresh_history(st);
}

fn notify(s: &State, title: &str, body: &str) {
    if s.win.is_active() {
        return; // déjà sous les yeux
    }
    let n = gio::Notification::new(title);
    n.set_body(Some(body));
    n.set_default_action("app.show");
    s.app.send_notification(Some("reply"), &n);
}

/// Termine la réponse en cours : la range dans la conversation et prévient.
fn finish(s: &mut State, text: String, session: Option<String>, ok: bool) {
    if let Some((l, _)) = &s.reply {
        l.remove_css_class("dim-label");
        l.set_markup(&markup(&text));
    }
    let t = now();
    s.conv.messages.push(Message { mine: false, text: text.clone(), images: vec![], time: t });
    s.conv.session = session; // None après une erreur : la session est peut-être perdue
    if ok && s.conv.title.is_empty() {
        s.conv.title = history::title_from(&text);
    }
    s.conv.updated = t;
    s.conv.save();
    let title = if ok { "Claude a répondu".to_owned() } else { format!("{} : erreur", s.cfg.name) };
    notify(s, &title, &preview(&text));
    s.rx = None;
}

/// Appelé toutes les 200 ms : lit la réponse en cours, sinon regarde la file.
fn tick(st: &St) {
    let mut done = false;
    {
        let mut s = st.borrow_mut();
        if let Some(rx) = &s.rx {
            for ev in rx.try_iter().collect::<Vec<Ev>>() {
                match ev {
                    Ev::Delta(t) => {
                        if let Some((l, acc)) = &mut s.reply {
                            l.remove_css_class("dim-label");
                            acc.push_str(&t);
                            l.set_label(acc);
                        }
                    }
                    Ev::Done { session, text, error } => finish(&mut s, text, (!error).then_some(session), !error),
                    Ev::Fail(e) => finish(&mut s, format!("⚠️ {e}"), None, false),
                }
            }
            if s.rx.is_none() {
                s.child = None;
                s.reply = None;
                set_busy(&s, false, "Prêt");
                done = true;
            } else {
                return;
            }
        }
    }
    if done {
        return refresh_history(st);
    }
    let files = take_ready();
    if !files.is_empty() {
        send(st, files, prompt(), true);
    }
}

/// Nom de l'appli : fenêtre, en-tête, et lanceur (GNOME prend le nom des notifications dans le lanceur).
fn apply_name(s: &State) {
    s.win.set_title(Some(&s.cfg.name));
    s.title.set_title(&s.cfg.name);
    s.avatar.set_text(Some(&s.cfg.name));
    let Ok(exe) = std::env::current_exe() else { return };
    let file = glib::user_data_dir().join("applications").join(format!("{APP_ID}.desktop"));
    let _ = std::fs::create_dir_all(file.parent().unwrap());
    let _ = std::fs::write(file, format!(
        "[Desktop Entry]\nType=Application\nName={}\nComment=Show your screen to Claude with one key\n\
         Exec='{}' toggle\nIcon=camera-photo-symbolic\nCategories=Utility;\nStartupNotify=false\n",
        s.cfg.name.replace('\n', " "), exe.display()));
}

fn open_settings(st: &St) {
    let s = st.borrow();
    let dlg = adw::PreferencesDialog::builder().title("Paramètres").build();
    let page = adw::PreferencesPage::new();
    let general = adw::PreferencesGroup::builder().title("Général").build();
    let name = adw::EntryRow::builder().title("Nom de l'application").text(&s.cfg.name)
        .show_apply_button(true).build();
    let st2 = st.clone();
    name.connect_apply(move |r| {
        let n = r.text().trim().to_owned();
        if n.is_empty() { return; }
        let mut s = st2.borrow_mut();
        s.cfg.name = n;
        s.cfg.save();
        apply_name(&s);
        toast(&s, "Nom changé");
    });
    general.add(&name);
    let mins = adw::SpinRow::with_range(5.0, 1440.0, 5.0);
    mins.set_title("Nouvelle conversation après");
    mins.set_subtitle("minutes sans envoi ; les anciennes restent dans l'historique");
    mins.set_value(s.cfg.new_after_min as f64);
    let st3 = st.clone();
    mins.connect_notify_local(Some("value"), move |r, _| {
        let mut s = st3.borrow_mut();
        s.cfg.new_after_min = r.value() as u32;
        s.cfg.save();
    });
    general.add(&mins);
    page.add(&general);

    let about = adw::PreferencesGroup::builder().title("Raccourcis").build();
    for (k, d) in [("Alt+S", "Capturer tout l'écran"), ("Alt+Z", "Capturer une zone"), ("Alt+C", "Afficher / cacher la fenêtre")] {
        let row = adw::ActionRow::builder().title(d).build();
        let key = gtk::ShortcutLabel::new(&k.replace("Alt+", "<Alt>").to_lowercase());
        key.set_valign(gtk::Align::Center);
        row.add_suffix(&key);
        about.add(&row);
    }
    let prompt_row = adw::ActionRow::builder().title("Consigne envoyée avec les captures")
        .subtitle(format!("{}", config_dir().join("prompt.txt").display())).build();
    about.add(&prompt_row);
    page.add(&about);
    dlg.add(&page);
    dlg.present(Some(&s.win));
}

const CSS: &str = "
.bubble { padding: 10px 14px; border-radius: 20px; }
.bubble.mine { background: linear-gradient(135deg, @accent_bg_color, shade(@accent_bg_color, 0.8));
  color: @accent_fg_color; border-bottom-right-radius: 6px; margin-left: 40px; }
.bubble.claude { background: @card_bg_color; border-bottom-left-radius: 6px; margin-right: 12px;
  box-shadow: 0 1px 3px alpha(black, 0.18), 0 0 0 1px alpha(@view_fg_color, 0.04); }
.bubble.mine label { color: @accent_fg_color; }
.claude-avatar { margin-top: 2px; }
.thumb { border-radius: 12px; }
.thumb:hover { opacity: 0.85; }
.meta { font-size: 0.78em; opacity: 0.55; margin: 0 6px; }
.meta-btn { min-height: 20px; min-width: 20px; padding: 0 4px; }
.composer { padding: 8px 10px 10px 10px; }
.composer entry { border-radius: 999px; min-height: 40px; padding: 0 16px; }
.history-group { font-weight: bold; font-size: 0.8em; opacity: 0.55; margin: 10px 6px 2px 6px; }
.chat-bg { background: linear-gradient(180deg, alpha(@accent_bg_color, 0.06), transparent 40%); }
";

fn build(app: &gtk::Application) -> St {
    let css = gtk::CssProvider::new();
    css.load_from_string(CSS);
    gtk::style_context_add_provider_for_display(&gtk::gdk::Display::default().unwrap(), &css,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
    let cfg = Config::load();

    // En-tête : ☰ historique | avatar + nom + état | nouvelle conversation, paramètres.
    let title = adw::WindowTitle::new(&cfg.name, "Prêt");
    let avatar = adw::Avatar::new(26, Some(&cfg.name), true);
    let title_box = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    title_box.append(&avatar);
    title_box.append(&title);
    let header = adw::HeaderBar::builder().title_widget(&title_box).build();
    let side_btn = gtk::ToggleButton::builder().icon_name("sidebar-show-symbolic")
        .tooltip_text("Historique").build();
    header.pack_start(&side_btn);
    let menu_btn = gtk::Button::from_icon_name("emblem-system-symbolic");
    menu_btn.set_tooltip_text(Some("Paramètres"));
    header.pack_end(&menu_btn);
    let new_btn = gtk::Button::from_icon_name("chat-message-new-symbolic");
    new_btn.set_tooltip_text(Some("Nouvelle conversation (coupe la réponse en cours)"));
    header.pack_end(&new_btn);
    let spinner = gtk::Spinner::new();
    spinner.set_visible(false);
    header.pack_end(&spinner);

    let empty = adw::StatusPage::builder().icon_name("camera-photo-symbolic")
        .title("Montre-moi ton écran")
        .description("<b>Alt+S</b>  tout l'écran\n<b>Alt+Z</b>  une zone\n<b>Alt+C</b>  afficher / cacher\n\n☰ ou Ctrl+H : anciennes conversations")
        .build();
    empty.add_css_class("compact");
    let list = gtk::Box::new(gtk::Orientation::Vertical, 14);
    list.set_margin_top(14); list.set_margin_bottom(14);
    list.set_margin_start(12); list.set_margin_end(12);
    let scroll = gtk::ScrolledWindow::builder().child(&list).vexpand(true)
        .hscrollbar_policy(gtk::PolicyType::Never).build();
    let stack = gtk::Stack::builder().transition_type(gtk::StackTransitionType::Crossfade).build();
    stack.add_named(&empty, Some("empty"));
    stack.add_named(&scroll, Some("chat"));
    stack.add_css_class("chat-bg");
    let toasts = adw::ToastOverlay::new();
    toasts.set_child(Some(&stack));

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

    let content = adw::ToolbarView::new();
    content.add_top_bar(&header);
    content.set_content(Some(&toasts));
    content.add_bottom_bar(&composer);

    // Panneau historique, glissé par-dessus le chat.
    let history = gtk::ListBox::new();
    history.add_css_class("navigation-sidebar");
    let side_header = adw::HeaderBar::builder().show_end_title_buttons(false).show_start_title_buttons(false)
        .title_widget(&adw::WindowTitle::new("Historique", "")).build();
    let side = adw::ToolbarView::new();
    side.add_top_bar(&side_header);
    side.set_content(Some(&gtk::ScrolledWindow::builder().child(&history).vexpand(true)
        .hscrollbar_policy(gtk::PolicyType::Never).build()));
    let split = adw::OverlaySplitView::builder().sidebar(&side).content(&content).collapsed(true)
        .max_sidebar_width(300.0).sidebar_width_fraction(0.75).build();
    split.bind_property("show-sidebar", &side_btn, "active").bidirectional().sync_create().build();

    let win = adw::ApplicationWindow::builder().application(app).title(&cfg.name)
        .default_width(440).default_height(680).hide_on_close(true).content(&split).build();

    // Reprend la dernière conversation ; elle sera remplacée au prochain envoi si elle a « expiré ».
    let conv = history::list().into_iter().next().unwrap_or_else(Conv::new);
    let st = Rc::new(RefCell::new(State { app: app.clone(), win, split, toasts, stack, list, scroll,
        entry: entry.clone(), send_btn: send_btn.clone(), title, avatar, spinner, history: history.clone(),
        cfg, conv, active_since: 0, rx: None, child: None, reply: None }));
    show_conv(&st.borrow());
    refresh_history(&st);

    let submit = {
        let st = st.clone();
        move |e: &gtk::Entry| {
            let text = e.text().trim().to_owned();
            if !text.is_empty() && st.borrow().rx.is_none() {
                e.set_text("");
                send(&st, vec![], text, false);
            }
        }
    };
    let submit2 = submit.clone();
    entry.connect_activate(move |e| submit(e));
    send_btn.connect_clicked(move |_| submit2(&entry));
    let s3 = st.clone();
    new_btn.connect_clicked(move |_| new_conversation(&s3));
    let s4 = st.clone();
    menu_btn.connect_clicked(move |_| open_settings(&s4));
    let s5 = st.clone();
    history.connect_row_activated(move |_, row| open_conv(&s5, &row.widget_name()));

    let show = gio::SimpleAction::new("show", None);
    let s6 = st.clone();
    show.connect_activate(move |_, _| s6.borrow().win.present());
    app.add_action(&show);

    let hist = gio::SimpleAction::new("history", None);
    let s8 = st.clone();
    hist.connect_activate(move |_, _| {
        let sp = s8.borrow().split.clone();
        sp.set_show_sidebar(!sp.shows_sidebar());
    });
    app.add_action(&hist);
    app.set_accels_for_action("app.history", &["<Ctrl>h"]);

    if let Some(dir) = std::env::var_os("CHEAT_CLAUDE_SNAPSHOT") {
        snapshots(st.clone(), PathBuf::from(dir));
    }

    let s7 = st.clone();
    glib::timeout_add_local(Duration::from_millis(200), move || {
        tick(&s7);
        glib::ControlFlow::Continue
    });
    st
}

/// Outil de dev (packaging/screenshots.sh) : rend la fenêtre en PNG (chat, historique, réglages) puis quitte.
fn snapshots(st: St, dir: PathBuf) {
    fn shot(w: &adw::ApplicationWindow, path: PathBuf) {
        let p = gtk::WidgetPaintable::new(Some(w));
        let snap = gtk::Snapshot::new();
        p.snapshot(&snap, w.width() as f64, w.height() as f64);
        if let (Some(node), Some(r)) = (snap.to_node(), w.renderer()) {
            let _ = r.render_texture(&node, None).save_to_png(path);
        }
    }
    let steps: Vec<(&str, Box<dyn Fn(&St)>)> = vec![
        ("chat", Box::new(|_| {})),
        ("history", Box::new(|st| st.borrow().split.set_show_sidebar(true))),
        ("settings", Box::new(|st| { st.borrow().split.set_show_sidebar(false); open_settings(st) })),
    ];
    st.borrow().win.present();
    let mut i = 0;
    glib::timeout_add_local(Duration::from_millis(900), move || {
        if i > 0 {
            shot(&st.borrow().win, dir.join(format!("{}.png", steps[i - 1].0)));
        }
        if i == steps.len() {
            std::process::exit(0);
        }
        (steps[i].1)(&st);
        i += 1;
        glib::ControlFlow::Continue
    });
}

/// `daemon` : démarre caché. Sinon (toggle / lanceur) : affiche, ou bascule si déjà lancé.
pub fn run(daemon: bool) -> glib::ExitCode {
    let app = adw::Application::builder().application_id(APP_ID).build();
    let state: Rc<RefCell<Option<St>>> = Rc::default();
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
                if w.is_visible() && w.is_active() {
                    w.set_visible(false);
                } else {
                    // Ouverte sur un autre bureau ou derrière : on la ramène ici, au premier plan.
                    w.set_visible(false);
                    w.present();
                }
            }
        }
    });
    app.run_with_args(&["cheat-claude"])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown() {
        assert_eq!(markup("## Titre\n**a** < `b`"), "<b>Titre</b>\n<b>a</b> &lt; <tt>b</tt>");
        assert_eq!(markup("**ouvert"), "<b>ouvert</b>");
    }

    #[test]
    fn groups() {
        let now = glib::DateTime::now_local().unwrap();
        let t = now.to_unix();
        assert_eq!(day_group(t, &now), "Aujourd'hui");
        assert_eq!(day_group(t - 86_400, &now), "Hier");
        assert_eq!(day_group(t - 10 * 86_400, &now), "Plus ancien");
    }
}
