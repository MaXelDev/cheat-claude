//! Version Windows : raccourcis globaux, capture (écran sous la souris / outil Capture d'écran),
//! chat egui caché/affiché par Alt+C, notifications Windows.
use crate::claude::{self, Ev};
use crate::common::*;
use eframe::egui::{self, Color32, CornerRadius, FontId, Margin, RichText, TextFormat};
use eframe::egui::text::LayoutJob;
use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::collections::HashMap;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, HWND, POINT};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetForegroundWindow, IsIconic, IsWindowVisible, SetForegroundWindow, ShowWindow, SW_RESTORE,
};

const NO_WINDOW: u32 = 0x0800_0000; // CREATE_NO_WINDOW : pas de console qui clignote

struct Msg {
    mine: bool,
    text: String,
    images: Vec<PathBuf>,
}

/// État partagé entre le fil de travail (file, Claude) et l'interface.
#[derive(Default)]
struct Shared {
    msgs: Vec<Msg>,
    busy: bool,
    outbox: Option<String>,
    reset: bool,
    hwnd: isize,
    ctx: Option<egui::Context>,
}

type S = Arc<Mutex<Shared>>;

fn stamp() -> u128 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis()
}

/// Écrit l'image dans la file en .tmp puis renomme : le fil de travail ne lit jamais un fichier à moitié écrit.
fn enqueue(img: &xcap::image::RgbaImage) -> Result<(), String> {
    let dir = queue_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let ms = stamp();
    let tmp = dir.join(format!("{ms}.tmp"));
    img.save_with_format(&tmp, xcap::image::ImageFormat::Png).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, dir.join(format!("{ms}.png"))).map_err(|e| e.to_string())
}

/// Alt+S : capture silencieuse de l'écran où se trouve la souris.
fn snap() -> Result<(), String> {
    let mut p = POINT { x: 0, y: 0 };
    unsafe { GetCursorPos(&mut p) };
    let m = xcap::Monitor::from_point(p.x, p.y).map_err(|e| e.to_string())?;
    enqueue(&m.capture_image().map_err(|e| e.to_string())?)
}

fn clipboard_image() -> Option<(usize, usize, Vec<u8>)> {
    let img = arboard::Clipboard::new().ok()?.get_image().ok()?;
    Some((img.width, img.height, img.bytes.into_owned()))
}

/// Alt+Z : ouvre l'outil Capture d'écran de Windows (comme Win+Maj+S) puis attend l'image dans le presse-papiers.
fn zone() -> Result<(), String> {
    let before = clipboard_image();
    Command::new("explorer.exe").arg("ms-screenclip:").creation_flags(NO_WINDOW).spawn()
        .map_err(|e| e.to_string())?;
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(60) {
        std::thread::sleep(Duration::from_millis(300));
        if let Some(now) = clipboard_image() {
            if Some(&now) != before.as_ref() {
                let (w, h, bytes) = now;
                let img = xcap::image::RgbaImage::from_raw(w as u32, h as u32, bytes).ok_or("image invalide")?;
                return enqueue(&img);
            }
        }
    }
    Ok(()) // annulé ou rien choisi en 1 min
}

fn notify(title: &str, body: &str) {
    let _ = notify_rust::Notification::new().appname("Cheat Claude").summary(title).body(body).show();
}

fn window_shown(hwnd: isize) -> bool {
    hwnd != 0 && unsafe { IsWindowVisible(hwnd as HWND) != 0 }
}

/// Alt+C : cache la fenêtre si elle est au premier plan, sinon la ramène devant.
/// Ne jamais l'appeler avec l'état partagé verrouillé : ShowWindow peut rappeler l'interface
/// pendant l'appel, qui attendrait ce verrou pour toujours.
fn toggle(ctx: &egui::Context, hwnd: isize) {
    let front = window_shown(hwnd) && unsafe { GetForegroundWindow() } as isize == hwnd;
    let cmd = |c| ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, c);
    if front {
        cmd(egui::ViewportCommand::Visible(false));
    } else {
        cmd(egui::ViewportCommand::Visible(true));
        cmd(egui::ViewportCommand::Focus);
        // Réduite : la commande Focus d'eframe arrive trop tôt, Windows restaure et active lui-même.
        unsafe {
            if IsIconic(hwnd as HWND) != 0 {
                ShowWindow(hwnd as HWND, SW_RESTORE);
                SetForegroundWindow(hwnd as HWND);
            }
        }
    }
    ctx.request_repaint();
}

/// Fil de travail : regarde la file, envoie à Claude, range la réponse, notifie.
/// Indépendant de l'affichage : tourne aussi fenêtre cachée.
fn worker(s: S) {
    let mut session = load_session();
    let mut rx: Option<Receiver<Ev>> = None;
    let mut child: Option<Arc<Mutex<Child>>> = None;
    let mut acc = String::new();
    loop {
        std::thread::sleep(Duration::from_millis(200));
        let mut sh = s.lock().unwrap();
        let repaint = |sh: &Shared| if let Some(c) = &sh.ctx { c.request_repaint() };
        if sh.reset {
            sh.reset = false;
            if let Some(c) = child.take() {
                let _ = c.lock().unwrap().kill();
            }
            rx = None;
            session = None;
            reset();
            sh.msgs.clear();
            sh.busy = false;
            repaint(&sh);
            continue;
        }
        if let Some(r) = &rx {
            for ev in r.try_iter().collect::<Vec<_>>() {
                let shown = window_shown(sh.hwnd) && unsafe { GetForegroundWindow() } as isize == sh.hwnd;
                match ev {
                    Ev::Delta(t) => {
                        acc.push_str(&t);
                        if let Some(m) = sh.msgs.last_mut() { m.text = acc.clone(); }
                    }
                    Ev::Done { session: id, text, error } => {
                        if let Some(m) = sh.msgs.last_mut() { m.text = text.clone(); }
                        if error {
                            session = None;
                            let _ = std::fs::remove_file(session_file());
                        } else {
                            let _ = std::fs::write(session_file(), &id);
                            session = Some(id);
                        }
                        if !shown {
                            notify(if error { "Cheat Claude : erreur" } else { "Claude a répondu" }, &preview(&text));
                        }
                        rx = None;
                    }
                    Ev::Fail(e) => {
                        if let Some(m) = sh.msgs.last_mut() { m.text = format!("⚠ {e}"); }
                        if !shown { notify("Cheat Claude : échec", &preview(&e)); }
                        rx = None;
                    }
                }
            }
            if rx.is_none() {
                child = None;
                sh.busy = false;
            }
            repaint(&sh);
            continue;
        }
        let (images, text) = match sh.outbox.take() {
            Some(t) => (vec![], t),
            None => {
                drop(sh);
                let imgs = take_ready();
                if imgs.is_empty() { continue; }
                sh = s.lock().unwrap();
                (imgs, prompt())
            }
        };
        let shown = if images.is_empty() { text.clone() } else { format!("📸 {} capture(s)", images.len()) };
        sh.msgs.push(Msg { mine: true, text: shown, images: images.clone() });
        match claude::user_message(&images, &text) {
            Ok(m) => {
                sh.msgs.push(Msg { mine: false, text: "…".into(), images: vec![] });
                let (tx, r) = channel();
                acc.clear();
                child = claude::ask(&cache_dir(), session.clone(), m, tx);
                rx = Some(r);
                sh.busy = true;
            }
            Err(e) => sh.msgs.push(Msg { mine: false, text: format!("⚠ Capture illisible : {e}"), images: vec![] }),
        }
        repaint(&sh);
    }
}

/// Markdown minimal → texte egui : **gras** (couleur forte), `code` (police fixe), # titres, - puces.
fn md(text: &str, color: Color32, strong: Color32) -> LayoutJob {
    let mut job = LayoutJob::default();
    let body = FontId::proportional(14.5);
    for (n, raw) in text.lines().enumerate() {
        if n > 0 { job.append("\n", 0.0, TextFormat::simple(body.clone(), color)); }
        let t = raw.trim_start_matches('#');
        let line = if t.len() < raw.len() && t.starts_with(' ') { format!("**{}**", t.trim()) }
            else if let Some(r) = raw.strip_prefix("- ") { format!("• {r}") } else { raw.to_owned() };
        for (i, part) in line.split("**").enumerate() {
            for (j, piece) in part.split('`').enumerate() {
                if piece.is_empty() { continue; }
                let mut f = TextFormat::simple(body.clone(), if i % 2 == 1 { strong } else { color });
                if j % 2 == 1 {
                    f.font_id = FontId::monospace(13.0);
                    f.background = Color32::from_white_alpha(18);
                }
                job.append(piece, 0.0, f);
            }
        }
    }
    job
}

struct App {
    s: S,
    input: String,
    thumbs: HashMap<PathBuf, Option<egui::TextureHandle>>,
    started: bool,
    _hotkeys: GlobalHotKeyManager,
}

impl App {
    fn thumb(&mut self, ctx: &egui::Context, p: &PathBuf) -> Option<egui::TextureHandle> {
        self.thumbs.entry(p.clone()).or_insert_with(|| {
            let img = xcap::image::open(p).ok()?.thumbnail(320, 200).to_rgba8();
            let size = [img.width() as usize, img.height() as usize];
            Some(ctx.load_texture(p.display().to_string(),
                egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw()), Default::default()))
        }).clone()
    }
}

const ACCENT: Color32 = Color32::from_rgb(0x35, 0x84, 0xe4);
const CARD: Color32 = Color32::from_rgb(0x30, 0x30, 0x36);

impl eframe::App for App {
    /// Ici et pas dans ui() : eframe n'appelle pas ui() quand la fenêtre est réduite.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Fermer = cacher : l'appli reste en fond pour les raccourcis.
        if ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        // Démarre caché : eframe affiche toujours la fenêtre après la première image, on la recache juste après.
        if !self.started {
            self.started = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }
        let (busy, msgs): (bool, Vec<(bool, String, Vec<PathBuf>)>) = {
            let sh = self.s.lock().unwrap();
            (sh.busy, sh.msgs.iter().map(|m| (m.mine, m.text.clone(), m.images.clone())).collect())
        };
        let strong = ui.visuals().strong_text_color();
        let normal = ui.visuals().text_color();

        egui::Panel::top("top").show(ui, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.button("＋ Nouvelle").on_hover_text("Nouvelle conversation (coupe la réponse en cours)").clicked() {
                    self.s.lock().unwrap().reset = true;
                    self.thumbs.clear();
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if busy { ui.spinner(); }
                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new("Claude").strong().size(15.0));
                        ui.label(RichText::new(if busy { "Réfléchit…" } else { "Prêt" }).small().weak());
                    });
                });
            });
            ui.add_space(4.0);
        });

        egui::Panel::bottom("composer").show(ui, |ui| {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let send = ui.add_enabled(!busy && !self.input.trim().is_empty(),
                    egui::Button::new(RichText::new("↑").size(18.0).color(Color32::WHITE)).fill(ACCENT)
                        .corner_radius(CornerRadius::same(18)).min_size(egui::vec2(36.0, 36.0)));
                let edit = ui.add_enabled(!busy, egui::TextEdit::singleline(&mut self.input)
                    .hint_text("Écris à Claude…").desired_width(f32::INFINITY).margin(Margin::symmetric(12, 9)));
                let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if (send.clicked() || enter) && !self.input.trim().is_empty() && !busy {
                    self.s.lock().unwrap().outbox = Some(std::mem::take(&mut self.input).trim().to_owned());
                    edit.request_focus();
                }
            });
            ui.add_space(8.0);
        });

        egui::CentralPanel::default().show(ui, |ui| {
            if msgs.is_empty() {
                ui.vertical_centered(|ui| {
                    ui.add_space(ui.available_height() / 3.0);
                    ui.label(RichText::new("📷").size(48.0));
                    ui.label(RichText::new("Montre-moi ton écran").size(20.0).strong());
                    ui.add_space(8.0);
                    for (k, d) in [("Alt+S", "l'écran sous la souris"), ("Alt+Z", "une zone"), ("Alt+C", "afficher / cacher ce chat")] {
                        ui.label(RichText::new(format!("{k}   {d}")).weak());
                    }
                });
                return;
            }
            egui::ScrollArea::vertical().stick_to_bottom(true).auto_shrink([false, false]).show(ui, |ui| {
                ui.add_space(8.0);
                let width = ui.available_width();
                for (mine, text, images) in &msgs {
                    let layout = if *mine { egui::Layout::right_to_left(egui::Align::Min) }
                        else { egui::Layout::left_to_right(egui::Align::Min) };
                    ui.with_layout(layout, |ui| {
                        ui.set_max_width(width * 0.85);
                        egui::Frame::new().fill(if *mine { ACCENT } else { CARD })
                            .corner_radius(CornerRadius::same(16)).inner_margin(Margin::symmetric(14, 10))
                            .show(ui, |ui| {
                                ui.vertical(|ui| {
                                    if !images.is_empty() {
                                        ui.horizontal_wrapped(|ui| {
                                            for p in images {
                                                if let Some(t) = self.thumb(&ctx, p) {
                                                    ui.add(egui::Image::new(&t).max_size(egui::vec2(160.0, 100.0))
                                                        .corner_radius(CornerRadius::same(8)));
                                                }
                                            }
                                        });
                                    }
                                    let (c, st) = if *mine { (Color32::WHITE, Color32::WHITE) } else { (normal, strong) };
                                    ui.add(egui::Label::new(md(text, c, st)).wrap().selectable(true));
                                });
                            });
                    });
                    ui.add_space(10.0);
                }
            });
        });
    }
}

/// Lancement automatique à l'ouverture de session (clé Run de l'utilisateur), posée une fois.
fn ensure_autostart() {
    let mark = config_dir().join("autostart-done");
    let Ok(exe) = std::env::current_exe() else { return };
    if mark.exists() {
        return;
    }
    let ok = Command::new("reg")
        .args(["add", r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run", "/v", "CheatClaude", "/t", "REG_SZ", "/f", "/d"])
        .arg(format!("\"{}\"", exe.display()))
        .creation_flags(NO_WINDOW).status().is_ok_and(|s| s.success());
    if ok {
        let _ = std::fs::create_dir_all(config_dir());
        let _ = std::fs::write(mark, "");
    }
}

pub fn main() {
    // Une seule instance : la seconde s'arrête (Alt+C sert à afficher la fenêtre).
    let name: Vec<u16> = "Local\\CheatClaude\0".encode_utf16().collect();
    unsafe {
        CreateMutexW(std::ptr::null(), 0, name.as_ptr());
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return;
        }
    }
    ensure_autostart();
    let s: S = Arc::default();
    let w = s.clone();
    std::thread::spawn(move || worker(w));

    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_title(Config::load().name)
            .with_inner_size([420.0, 640.0]).with_min_inner_size([320.0, 400.0]),
        ..Default::default()
    };
    let _ = eframe::run_native("Cheat Claude", opts, Box::new(move |cc| {
        cc.egui_ctx.set_visuals(egui::Visuals::dark());
        let hwnd = match cc.window_handle().map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
            _ => 0,
        };
        {
            let mut sh = s.lock().unwrap();
            sh.hwnd = hwnd;
            sh.ctx = Some(cc.egui_ctx.clone());
        }
        let hk = GlobalHotKeyManager::new()?;
        let (ks, kz, kc) = (HotKey::new(Some(Modifiers::ALT), Code::KeyS),
            HotKey::new(Some(Modifiers::ALT), Code::KeyZ), HotKey::new(Some(Modifiers::ALT), Code::KeyC));
        for k in [ks, kz, kc] {
            if hk.register(k).is_err() {
                notify("Cheat Claude", &format!("Raccourci déjà pris par une autre appli : {k}"));
            }
        }
        let (ids, ctx) = ((ks.id(), kz.id(), kc.id()), cc.egui_ctx.clone());
        // Appelé par la boucle de messages Windows, même fenêtre cachée.
        GlobalHotKeyEvent::set_event_handler(Some(move |e: GlobalHotKeyEvent| {
            if e.state != HotKeyState::Pressed { return; }
            let report = |r: Result<(), String>| if let Err(e) = r { notify("Cheat Claude : capture échouée", &e) };
            if e.id == ids.0 { std::thread::spawn(move || report(snap())); }
            else if e.id == ids.1 { std::thread::spawn(move || report(zone())); }
            else if e.id == ids.2 { toggle(&ctx, hwnd); }
        }));
        Ok(Box::new(App { s, input: String::new(), thumbs: HashMap::new(), started: false, _hotkeys: hk }))
    }));
}
