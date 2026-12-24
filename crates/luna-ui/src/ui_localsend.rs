//! LocalSend (LSD): the window that sends to a device of the network, and
//! what is shown when another one sends here.

use super::ui_open::file_name;
use super::ui_tools::fill;
use super::*;
use luna_platform::localsend::receive::{inbox, Config, Event, Offer, Receiver as Receiving};
use luna_platform::localsend::search::{look_up, NotFound, Search};
use luna_platform::localsend::send::{End, Progress, Sending, Stage};
use luna_platform::localsend::{matching, own_name, Identity, Peer, PORT};
use luna_platform::share::{networks, NetKind};

/// How long after it appears the question can be answered: a click meant
/// for what was there before is not a yes.
const SETTLE: Duration = Duration::from_millis(700);
/// Between two tries to open the port, or two looks at the networks.
const AGAIN: Duration = Duration::from_secs(20);

#[derive(Default)]
pub(super) struct State {
    pub(super) window: Option<Window>,
    sending: Option<Out>,
    /// `localsend/receive`, as it was last seen.
    wanted: bool,
    pub(super) receiving: Option<Receiving>,
    starting: Option<Receiver<Result<Receiving, Refusal>>>,
    /// The one before: gone before the next one takes its port.
    leaving: Option<Receiving>,
    /// When it was last tried, and the networks there were.
    tried: Option<Instant>,
    nets: Vec<std::net::Ipv4Addr>,
    /// Told once that it cannot receive.
    complained: bool,
    events: Option<Receiver<Event>>,
    asked: Option<(Offer, Instant)>,
    /// What comes, put out of sight until it ends.
    hidden: bool,
    name: Option<String>,
    /// The tests' network: this computer alone.
    pub(super) rig: Option<Rig>,
}

#[derive(Clone)]
pub(super) struct Rig {
    pub(super) identity: Arc<Identity>,
    pub(super) addresses: Vec<std::net::SocketAddr>,
    pub(super) folder: PathBuf,
}

/// Why it does not receive.
enum Refusal {
    /// Another window of Lana's does.
    Ours,
    Because(String),
}

/// What is on its way, seen or not.
struct Out {
    sending: Sending,
    peer: Peer,
    files: Vec<PathBuf>,
}

type Found = Result<(Arc<Identity>, Search), String>;

pub(super) struct Window {
    files: Vec<PathBuf>,
    starting: Option<Receiver<Found>>,
    found: Option<(Arc<Identity>, Search)>,
    /// Those found by an address that was typed.
    typed: Vec<Peer>,
    looking: Option<Receiver<Result<Peer, NotFound>>>,
    text: String,
    /// The device chosen, by its fingerprint: others may come to the list
    /// before it while Intro is on its way.
    chosen: Option<String>,
    /// To choose the first there is: the text has changed.
    first: bool,
    scroll: bool,
    trouble: Option<String>,
    /// The device wants a PIN.
    pin: Option<(Peer, String)>,
}

impl Window {
    fn new(files: Vec<PathBuf>) -> Window {
        Window {
            files,
            starting: None,
            found: None,
            typed: Vec::new(),
            looking: None,
            text: String::new(),
            chosen: None,
            first: true,
            scroll: false,
            trouble: None,
            pin: None,
        }
    }

    /// The row of the device chosen, if it is among those shown.
    fn row(&self, peers: &[Peer], shown: &[usize]) -> Option<usize> {
        let chosen = self.chosen.as_ref()?;
        shown.iter().position(|&i| peers[i].fingerprint == *chosen)
    }

    /// Every device known, once each.
    fn peers(&self, receiving: Option<&Receiving>) -> Vec<Peer> {
        let mut all = self.typed.clone();
        let more = self.found.iter().flat_map(|(_, s)| s.peers()).chain(receiving.iter().flat_map(|r| r.peers()));
        for peer in more {
            if all.iter().all(|p| p.fingerprint != peer.fingerprint) {
                all.push(peer);
            }
        }
        all
    }
}

/// What the window asks for.
enum Do {
    Nothing,
    Close,
    Send(Peer),
    LookUp,
    Pin,
    Cancel,
    Forget,
}

impl App {
    fn ui_localsend_name(&self) -> String {
        own_name(&luna_core::setkeys::text(&self.settings, "localsend/name"))
    }

    /// LSD-01: the row of the menu, for files and folders of the disk.
    pub(super) fn ui_localsend_row(&mut self, ui: &mut egui::Ui) {
        if self.in_trash() || self.ui_admin_here() {
            return;
        }
        let chosen = self.ui_open_menu_selection();
        if chosen.is_empty() || (self.ui_paper_here() && chosen.iter().any(|e| e.is_dir)) {
            return;
        }
        if self.menu_row(ui, "network", self.t("Enviar con LocalSend…"), "", true) {
            let files = chosen.into_iter().map(|e| e.path).collect();
            self.acts.push(super::Act::UiOpen(super::ui_open::Act::LocalsendOpen(files)));
        }
    }

    pub(super) fn ui_localsend_open(&mut self, ctx: &egui::Context, files: Vec<PathBuf>) {
        egui::Popup::close_all(ctx);
        // One thing at a time: the window shows the one under way.
        if self.ui_localsend.sending.is_some() {
            self.ui_localsend.window = Some(Window::new(files));
            return;
        }
        let mut window = Window::new(files);
        let (tx, rx) = channel();
        window.starting = Some(rx);
        self.ui_localsend.window = Some(window);
        if let Some(r) = &self.ui_localsend.receiving {
            r.announce();
        }
        let (rig, ctx) = (self.ui_localsend.rig.clone(), ctx.clone());
        if cfg!(test) && rig.is_none() {
            return; // Never the real network.
        }
        std::thread::spawn(move || {
            let again = ctx.clone();
            let told = move || again.request_repaint();
            let found = match rig {
                Some(rig) => Search::among(&rig.identity, rig.addresses, told).map(|s| (rig.identity, s)),
                None => identity().and_then(|i| Search::start(&i, &networks(), told).map(|s| (i, s))),
            };
            if tx.send(found.map_err(|e| e.to_string())).is_ok() {
                ctx.request_repaint();
            }
        });
    }

    /// Before the keys of the view.
    pub(super) fn ui_localsend_keys(&mut self, ctx: &egui::Context) -> bool {
        let State {
            window, sending, receiving, ..
        } = &mut self.ui_localsend;
        let Some(w) = window else { return false };
        let none = egui::Modifiers::NONE;
        if sending.is_some() || w.pin.is_some() {
            return true; // The window itself looks at Esc and Intro.
        }
        let peers = w.peers(receiving.as_ref());
        let shown = matching(&peers, &w.text);
        let mut by = 0isize;
        ctx.input_mut(|i| {
            for (key, step) in [(Key::ArrowDown, 1), (Key::ArrowUp, -1), (Key::PageDown, 10), (Key::PageUp, -10)] {
                if i.consume_key(none, key) {
                    by += step;
                }
            }
        });
        if by != 0 && !shown.is_empty() {
            let to = w.row(&peers, &shown).map_or(0, |at| luna_core::jump::step(at, by, shown.len()));
            w.chosen = Some(peers[shown[to]].fingerprint.clone());
            (w.first, w.scroll) = (false, true);
        }
        true
    }

    /// At the start of each frame.
    pub(super) fn ui_localsend_poll(&mut self, ctx: &egui::Context) {
        if let Some(w) = &mut self.ui_localsend.window {
            match w.starting.as_ref().and_then(|rx| rx.try_recv().ok()) {
                Some(Ok(found)) => (w.found, w.starting) = (Some(found), None),
                Some(Err(why)) => (w.trouble, w.starting) = (Some(why), None),
                None => {}
            }
        }
        let looked = self.ui_localsend.window.as_mut().and_then(|w| {
            let got = w.looking.as_ref()?.try_recv().ok()?;
            w.looking = None;
            Some(got)
        });
        if let Some(looked) = looked {
            let trouble = match &looked {
                Ok(_) => None,
                Err(NotFound::NoName) => Some(self.t("No hay ningún equipo con ese nombre.")),
                Err(NotFound::Silent) => Some(self.t("No contesta nadie: ¿tiene LocalSend abierto? Puede ser también un cortafuegos.")),
                Err(NotFound::Other) => Some(self.t("Contesta, pero no es LocalSend, o tiene el cifrado desactivado.")),
            }
            .map(str::to_string);
            if let Some(w) = &mut self.ui_localsend.window {
                w.trouble = trouble;
                if let Ok(peer) = looked {
                    // The first of the list, whatever it calls itself.
                    w.typed.retain(|p| p.fingerprint != peer.fingerprint);
                    w.chosen = Some(peer.fingerprint.clone());
                    w.first = false;
                    w.typed.insert(0, peer);
                    w.text.clear();
                }
            }
        }
        self.ui_localsend_sent(ctx);
        self.ui_localsend_receive(ctx);
    }

    /// What was being sent has ended with its window closed: told below.
    fn ui_localsend_sent(&mut self, ctx: &egui::Context) {
        let s = &mut self.ui_localsend;
        let Some(out) = &s.sending else { return };
        let Stage::Ended(end) = out.sending.progress().stage else { return };
        if let End::Pin(wrong) = end {
            // Asked for in the window, also if it was closed.
            let Some(out) = s.sending.take() else { return };
            let mut w = s.window.take().unwrap_or_else(|| Window::new(Vec::new()));
            w.files = out.files;
            w.pin = Some((out.peer, String::new()));
            w.trouble = wrong.then(|| self.t("Ese PIN no es.").to_string());
            self.ui_localsend.window = Some(w);
            ctx.request_repaint();
        } else if s.window.is_none() {
            let Some(out) = s.sending.take() else { return };
            let text = self.ui_localsend_end(&end, &out.peer.name);
            self.ui_localsend_notify(&text);
            self.note = Some(text);
        }
    }

    fn ui_localsend_notify(&self, text: &str) {
        if cfg!(test) {
            return;
        }
        let text = text.to_string();
        std::thread::spawn(move || luna_platform::notify::send("LocalSend", &text));
    }

    fn ui_localsend_end(&self, end: &End, name: &str) -> String {
        let text = match end {
            End::Sent { failed, unwanted: 0 } if failed.is_empty() => "Enviado a %1.",
            End::Sent { failed, unwanted } if failed.is_empty() => {
                return fill(self.t("Enviado a %1, menos lo que no ha querido: %2"), &[name, &unwanted.to_string()]);
            }
            End::Sent { failed, .. } => {
                return fill(
                    self.t("Enviado a %1, menos %2: %3"),
                    &[
                        name,
                        &failed.len().to_string(),
                        &failed.iter().take(3).map(String::as_str).collect::<Vec<_>>().join(", "),
                    ],
                );
            }
            End::Pin(_) => "%1 pide un PIN.",
            End::Rejected => "%1 no lo ha aceptado.",
            End::Busy => "%1 está ocupado con otro envío.",
            End::TooMany => "%1 no admite más intentos por ahora.",
            End::Cancelled => "Envío cancelado.",
            End::Stopped => "%1 ha detenido el envío.",
            End::Stranger => "En la dirección de %1 contesta ahora otro dispositivo: no se ha enviado nada.",
            End::TooManyFiles => {
                return fill(
                    self.t("Son demasiados archivos: LocalSend admite %1 de una vez."),
                    &[&luna_platform::localsend::MAX_FILES.to_string()],
                );
            }
            End::NoFiles => "No hay ningún archivo que enviar.",
            End::Failed(why) => return fill(self.t("No se pudo enviar a %1: %2"), &[name, why]),
        };
        fill(self.t(text), &[name])
    }

    fn ui_localsend_send(&mut self, ctx: &egui::Context, peer: Peer, files: Vec<PathBuf>, pin: Option<String>) {
        let identity = self.ui_localsend.window.as_ref().and_then(|w| w.found.as_ref()).map(|(i, _)| i.clone());
        let Some(identity) = identity
            .or_else(|| self.ui_localsend.rig.as_ref().map(|r| r.identity.clone()))
            .or_else(identity_kept)
        else {
            return;
        };
        let name = self.ui_localsend_name();
        let again = ctx.clone();
        let sending = Sending::start(&identity, &name, &peer, files.clone(), pin, move || again.request_repaint());
        self.ui_localsend.sending = Some(Out { sending, peer, files });
        ctx.request_repaint();
    }

    /// LSD-08: in sight while something goes; opens its window.
    pub(super) fn ui_localsend_button(&mut self, ui: &mut egui::Ui, rect: Rect) -> bool {
        let s = &self.ui_localsend;
        let (Some(out), None) = (&s.sending, &s.window) else { return false };
        let tip = fill(self.t("Enviando a %1…"), &[&out.peer.name]);
        if self.tool(ui, rect, "network", 14.0, true, true, &tip).clicked() {
            self.ui_localsend.window = Some(Window::new(Vec::new()));
        }
        true
    }

    pub(super) fn ui_localsend_windows(&mut self, ctx: &egui::Context) {
        self.ui_localsend_question(ctx);
        let Some(mut w) = self.ui_localsend.window.take() else { return };
        let mut what = Do::Nothing;
        let progress = self.ui_localsend.sending.as_ref().map(|out| (out.sending.progress(), out.peer.name.clone()));
        egui::Modal::new(egui::Id::unique("enviar-con-localsend"))
            .frame(self.dialog_frame())
            .show(ctx, |ui| {
                self.dialog_style(ui);
                ui.set_width(520.0);
                ui.label(RichText::new(self.t("Enviar con LocalSend")).size(self.scaled(15.0)).strong());
                what = match &progress {
                    Some((p, name)) => self.ui_localsend_going(ui, p, name),
                    None => {
                        let of = match w.files.as_slice() {
                            [one] => file_name(one),
                            many => fill(self.t("%1 elementos"), &[&many.len().to_string()]),
                        };
                        ui.add(egui::Label::new(RichText::new(of).color(c(self.theme.fg_dim))).wrap());
                        ui.add_space(6.0);
                        if w.pin.is_some() {
                            self.ui_localsend_pin(ui, &mut w)
                        } else {
                            self.ui_localsend_devices(ui, &mut w)
                        }
                    }
                };
            });
        match what {
            Do::Close => return,
            Do::Forget => {
                self.ui_localsend.sending = None;
                return;
            }
            Do::Cancel => {
                if let Some(out) = &self.ui_localsend.sending {
                    out.sending.cancel();
                }
            }
            Do::LookUp => self.ui_localsend_look_up(ctx, &mut w),
            Do::Send(peer) => {
                let files = w.files.clone();
                self.ui_localsend.window = Some(w);
                self.ui_localsend_send(ctx, peer, files, None);
                return;
            }
            Do::Pin => {
                if let Some((peer, pin)) = w.pin.take() {
                    w.trouble = None;
                    let files = w.files.clone();
                    self.ui_localsend.window = Some(w);
                    self.ui_localsend_send(ctx, peer, files, Some(pin.trim().to_string()));
                    return;
                }
            }
            Do::Nothing => {}
        }
        self.ui_localsend.window = Some(w);
    }

    /// LSD-04.
    fn ui_localsend_look_up(&self, ctx: &egui::Context, w: &mut Window) {
        let Some(identity) = w.found.as_ref().map(|(i, _)| i.clone()) else { return };
        let (tx, rx) = channel();
        w.looking = Some(rx);
        w.trouble = None;
        let (ctx, text) = (ctx.clone(), w.text.clone());
        std::thread::spawn(move || {
            if tx.send(look_up(&identity, &text)).is_ok() {
                ctx.request_repaint();
            }
        });
    }

    fn ui_localsend_devices(&mut self, ui: &mut egui::Ui, w: &mut Window) -> Do {
        let t = self.theme.clone();
        let mut what = Do::Nothing;
        let field = ui.add(
            egui::TextEdit::singleline(&mut w.text)
                .id(egui::Id::unique("enviar-con-localsend-campo"))
                .desired_width(f32::INFINITY)
                .hint_text(self.t("Busca un dispositivo, o escribe su dirección")),
        );
        field.request_focus();
        if field.changed() {
            w.first = true;
            w.trouble = None;
        }
        ui.add_space(4.0);
        let peers = w.peers(self.ui_localsend.receiving.as_ref());
        let shown = matching(&peers, &w.text);
        if let (true, Some(&i)) = (w.first, shown.first()) {
            w.chosen = Some(peers[i].fingerprint.clone());
            w.first = false;
        }
        let current = w.row(&peers, &shown);
        let busy = w.starting.is_some() || w.found.as_ref().is_some_and(|(_, s)| s.busy());
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .min_scrolled_height(240.0)
            .max_height(240.0)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for (row_no, &i) in shown.iter().enumerate() {
                    let p = &peers[i];
                    let ip = p.address.ip().to_string();
                    let detail = if p.model.is_empty() { ip } else { format!("{}  ·  {ip}", p.model) };
                    let row = self.ui_device_row(ui, Some(row_no) == current, true, &p.name, &detail);
                    if Some(row_no) == current && w.scroll {
                        row.scroll_to_me(None);
                    }
                    if row.clicked() {
                        w.chosen = Some(p.fingerprint.clone());
                        w.first = false;
                    }
                    if row.double_clicked() {
                        what = Do::Send(p.clone());
                    }
                }
                if busy {
                    ui.add_space(6.0);
                    ui.label(RichText::new(self.t("Buscando en la red local…")).color(c(t.fg_dim)));
                } else if shown.is_empty() {
                    let none = if peers.is_empty() {
                        "No se ha encontrado ningún dispositivo. Tiene que tener LocalSend abierto y estar en la misma red; con Tailscale, escribe su nombre o su dirección."
                    } else {
                        "Sin coincidencias"
                    };
                    ui.add_space(6.0);
                    ui.add(egui::Label::new(RichText::new(self.t(none)).color(c(t.fg_dim))).wrap());
                }
            });
        w.scroll = false;
        if let Some(trouble) = &w.trouble {
            ui.add(egui::Label::new(RichText::new(trouble).color(c(t.red))).wrap());
        }
        let chosen = current.map(|at| peers[shown[at]].clone());
        let can_look = !w.text.trim().is_empty() && w.looking.is_none() && w.found.is_some();
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui.add_enabled(chosen.is_some(), egui::Button::new(self.t("Enviar"))).clicked() {
                if let Some(peer) = &chosen {
                    what = Do::Send(peer.clone());
                }
            }
            let look = if w.looking.is_some() { "Llamando…" } else { "Buscar esta dirección" };
            if ui.add_enabled(can_look, egui::Button::new(self.t(look))).clicked() {
                what = Do::LookUp;
            }
            if ui.button(self.t("Cancelar")).clicked() {
                what = Do::Close;
            }
        });
        ui.label(RichText::new(self.t("Las flechas eligen  ·  Intro envía  ·  Esc cierra")).color(c(t.fg_dim)));
        let (enter, esc) = ui.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
        if esc {
            what = Do::Close;
        } else if enter {
            match chosen {
                Some(peer) => what = Do::Send(peer),
                None if can_look => what = Do::LookUp,
                None => {}
            }
        }
        what
    }

    /// LSD-07.
    fn ui_localsend_pin(&mut self, ui: &mut egui::Ui, w: &mut Window) -> Do {
        let Some((peer, pin)) = &mut w.pin else { return Do::Nothing };
        let mut what = Do::Nothing;
        ui.label(fill(self.t("%1 pide un PIN: el que tiene puesto en sus ajustes."), &[&peer.name]));
        let field = ui.add(
            egui::TextEdit::singleline(pin)
                .id(egui::Id::unique("enviar-con-localsend-pin"))
                .desired_width(160.0)
                .hint_text("PIN"),
        );
        field.request_focus();
        let given = !pin.trim().is_empty();
        if let Some(trouble) = &w.trouble {
            ui.label(RichText::new(trouble).color(c(self.theme.red)));
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui.add_enabled(given, egui::Button::new(self.t("Enviar"))).clicked() {
                what = Do::Pin;
            }
            if ui.button(self.t("Cancelar")).clicked() {
                what = Do::Close;
            }
        });
        let (enter, esc) = ui.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
        if esc {
            what = Do::Close;
        } else if enter && given {
            what = Do::Pin;
        }
        what
    }

    fn ui_localsend_going(&mut self, ui: &mut egui::Ui, p: &Progress, name: &str) -> Do {
        let dim = c(self.theme.fg_dim);
        let mut what = Do::Nothing;
        ui.add_space(6.0);
        let line = |ui: &mut egui::Ui, text: String| ui.add(egui::Label::new(text).wrap());
        let ended = match &p.stage {
            Stage::Calling => {
                line(ui, fill(self.t("Llamando a %1…"), &[name]));
                false
            }
            Stage::Waiting => {
                line(ui, fill(self.t("Esperando a que lo acepten en %1…"), &[name]));
                false
            }
            Stage::Sending => {
                line(ui, fill(self.t("Enviando a %1…"), &[name]));
                self.ui_localsend_bar(ui, p.bytes, p.total, p.done, p.files);
                ui.add(egui::Label::new(RichText::new(&p.current).color(dim)).truncate());
                false
            }
            Stage::Ended(end) => {
                line(ui, self.ui_localsend_end(end, name));
                true
            }
        };
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ended {
                if ui.button(self.t("Cerrar")).clicked() {
                    what = Do::Forget;
                }
            } else {
                if ui.button(self.t("Seguir en segundo plano")).clicked() {
                    what = Do::Close;
                }
                if ui.button(self.t("Detener")).clicked() {
                    what = Do::Cancel;
                }
            }
        });
        let (enter, esc) = ui.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
        if ended && (enter || esc) {
            what = Do::Forget;
        } else if esc {
            what = Do::Close;
        }
        what
    }

    fn ui_localsend_bar(&self, ui: &mut egui::Ui, bytes: u64, total: u64, done: usize, files: usize) {
        let part = if total == 0 { 1.0 } else { bytes as f32 / total as f32 };
        let size = |n| luna_core::format::size(n, self.size_iec, self.lang);
        ui.add(egui::ProgressBar::new(part).desired_height(6.0));
        let text = fill(
            self.t("%1 de %2  ·  %3 de %4"),
            &[&size(bytes.min(total)), &size(total), &done.to_string(), &files.to_string()],
        );
        ui.label(RichText::new(text).color(c(self.theme.fg_dim)));
    }

    // ---- receiving ----

    /// LSD-10: on or off as `localsend/receive` says, and what has come.
    fn ui_localsend_receive(&mut self, ctx: &egui::Context) {
        let wanted = luna_core::setkeys::flag(&self.settings, "localsend/receive") && (!cfg!(test) || self.ui_localsend.rig.is_some());
        if wanted != self.ui_localsend.wanted {
            self.ui_localsend.wanted = wanted;
            self.ui_localsend.complained = false;
            self.ui_localsend.tried = None;
            let before = self.ui_localsend_stop();
            if wanted {
                self.ui_localsend.leaving = before;
            } else {
                std::thread::spawn(move || drop(before));
            }
        }
        if !wanted {
            return;
        }
        let s = &mut self.ui_localsend;
        if let Some(done) = s.starting.as_ref().and_then(|rx| rx.try_recv().ok()) {
            s.starting = None;
            match done {
                Ok(receiving) => s.receiving = Some(receiving),
                Err(Refusal::Because(why)) if !s.complained => {
                    s.complained = true;
                    self.note = Some(fill(self.t("LocalSend no puede recibir: %1"), &[&why]));
                }
                Err(_) => {}
            }
        }
        self.ui_localsend_events();
        let s = &mut self.ui_localsend;
        if s.starting.is_some() || s.tried.is_some_and(|t| t.elapsed() < AGAIN) {
            return;
        }
        s.tried = Some(Instant::now());
        ctx.request_repaint_after(AGAIN);
        let nets = local_addresses(s.rig.is_some());
        if let Some(r) = &s.receiving {
            // Another network: what is announced has to go to it.
            if nets == s.nets || r.coming().is_some() || r.offer().is_some() {
                return;
            }
            self.ui_localsend.leaving = self.ui_localsend_stop();
        }
        self.ui_localsend.nets.clone_from(&nets);
        self.ui_localsend_start(ctx, nets);
    }

    /// Dropped on a thread: it waits for what is under way to end.
    fn ui_localsend_stop(&mut self) -> Option<Receiving> {
        let s = &mut self.ui_localsend;
        (s.events, s.asked, s.starting) = (None, None, None);
        s.receiving.take()
    }

    fn ui_localsend_start(&mut self, ctx: &egui::Context, interfaces: Vec<std::net::Ipv4Addr>) {
        let (tx, rx) = channel();
        let (events_tx, events_rx) = channel();
        self.ui_localsend.starting = Some(rx);
        self.ui_localsend.events = Some(events_rx);
        let (name, lang, rig) = (self.ui_localsend_name(), self.lang, self.ui_localsend.rig.clone());
        let texts = Texts {
            asks: self.t("%1 quiere enviarte %2.").to_string(),
            one: self.t("1 archivo").to_string(),
            many: self.t("%1 archivos").to_string(),
            came: self.t("Recibido de %1: %2.").to_string(),
        };
        let (ctx, leaving) = (ctx.clone(), self.ui_localsend.leaving.take());
        std::thread::spawn(move || {
            drop(leaving);
            let made = start_receiving(name, lang, rig, interfaces, events_tx, texts, ctx.clone());
            if tx.send(made).is_ok() {
                ctx.request_repaint();
            }
        });
    }

    fn ui_localsend_events(&mut self) {
        let Some(rx) = &self.ui_localsend.events else { return };
        let events: Vec<Event> = rx.try_iter().collect();
        for event in events {
            match event {
                Event::Asks(offer) => {
                    self.ui_localsend.asked = Some((offer, Instant::now()));
                    self.ui_localsend.hidden = false;
                }
                Event::Gone(id) => {
                    if let Some((offer, _)) = self.ui_localsend.asked.take_if(|(o, _)| o.id == id) {
                        self.note = Some(fill(self.t("%1 ya no quiere enviarte nada."), &[&offer.name]));
                    }
                }
                Event::Received { name, files, failed, cut } => {
                    let what = match files.as_slice() {
                        [one] => file_name(one),
                        many => fill(self.t("%1 archivos"), &[&many.len().to_string()]),
                    };
                    self.note = Some(if failed == 0 && !cut {
                        fill(self.t("Recibido de %1: %2, en Descargas/LocalSend"), &[&name, &what])
                    } else if files.is_empty() {
                        fill(self.t("El envío de %1 se ha interrumpido: no ha llegado nada."), &[&name])
                    } else {
                        fill(
                            self.t("Recibido de %1: %2, en Descargas/LocalSend. No han llegado: %3"),
                            &[&name, &what, &failed.to_string()],
                        )
                    });
                }
                Event::Failed { name, why } => {
                    self.note = Some(fill(self.t("No se pudo recibir lo de %1: %2"), &[&name, &why]));
                }
                Event::Moved => {}
            }
        }
    }

    /// LSD-11: the question, in a corner: it takes no keys, so that nobody
    /// says yes while writing something else.
    fn ui_localsend_question(&mut self, ctx: &egui::Context) {
        let Some(receiving) = &self.ui_localsend.receiving else { return };
        let offer = receiving.offer();
        let coming = receiving.coming();
        let asked = match (&self.ui_localsend.asked, offer) {
            (Some((offer, since)), Some(now)) if offer.id == now.id => Some((now, *since)),
            _ => None,
        };
        let mut answer = None;
        let mut stop = false;
        let corner = |app: &App, title: &str| {
            egui::Window::new(title.to_string())
                .id(egui::Id::unique("localsend-recibir"))
                .title_bar(false)
                .resizable(false)
                .anchor(egui::Align2::RIGHT_BOTTOM, vec2(-16.0, -44.0))
                .frame(app.dialog_frame())
        };
        let dim = c(self.theme.fg_dim);
        if let Some((offer, since)) = &asked {
            let size = |n| luna_core::format::size(n, self.size_iec, self.lang);
            corner(self, "LocalSend").show(ctx, |ui| {
                self.dialog_style(ui);
                ui.set_width(340.0);
                let line = |ui: &mut egui::Ui, text: String, color| ui.add(egui::Label::new(RichText::new(text).color(color)).wrap());
                ui.add(egui::Label::new(RichText::new(fill(self.t("%1 quiere enviarte algo"), &[&offer.name])).strong()).wrap());
                let from = if offer.model.is_empty() {
                    offer.address.to_string()
                } else {
                    format!("{}  ·  {}", offer.model, offer.address)
                };
                line(ui, from, dim);
                ui.add_space(6.0);
                const ROWS: usize = 6;
                for (name, bytes) in offer.files.iter().take(ROWS) {
                    ui.horizontal(|ui| {
                        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                            ui.label(RichText::new(size(*bytes)).color(dim));
                            let room = ui.available_width();
                            let name = self.ui_localsend_fit(ui, name, room);
                            ui.with_layout(egui::Layout::left_to_right(Align::Center), |ui| ui.label(name));
                        });
                    });
                }
                if offer.count > ROWS {
                    line(ui, fill(self.t("… y %1 más"), &[&(offer.count - ROWS).to_string()]), dim);
                }
                ui.add_space(4.0);
                line(ui, fill(self.t("En total %1. Irá a Descargas/LocalSend."), &[&size(offer.total)]), dim);
                if let Some(free) = offer.short_of {
                    line(ui, fill(self.t("No cabe: en el disco quedan %1."), &[&size(free)]), c(self.theme.red));
                }
                ui.add_space(8.0);
                let ready = since.elapsed() >= SETTLE;
                if !ready {
                    ui.ctx().request_repaint_after(SETTLE);
                }
                ui.add_enabled_ui(ready, |ui| {
                    ui.horizontal(|ui| {
                        if ui.add_enabled(offer.short_of.is_none(), egui::Button::new(self.t("Recibir"))).clicked() {
                            answer = Some(true);
                        }
                        if ui.button(self.t("Rechazar")).clicked() {
                            answer = Some(false);
                        }
                    });
                });
            });
        } else if let Some(p) = coming.filter(|_| !self.ui_localsend.hidden) {
            let mut hide = false;
            corner(self, "LocalSend").show(ctx, |ui| {
                self.dialog_style(ui);
                ui.set_width(340.0);
                ui.add(egui::Label::new(fill(self.t("Recibiendo de %1…"), &[&p.name])).wrap());
                self.ui_localsend_bar(ui, p.bytes, p.total, p.done, p.files);
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    hide = ui.button(self.t("Ocultar")).clicked();
                    stop = ui.button(self.t("Detener")).clicked();
                });
            });
            self.ui_localsend.hidden = hide;
        }
        let Some(receiving) = &self.ui_localsend.receiving else { return };
        if let (Some(yes), Some((offer, _))) = (answer, &asked) {
            receiving.answer(&offer.id, yes);
            self.ui_localsend.asked = None;
        }
        if stop {
            receiving.cancel();
        }
    }

    /// A name with its middle left out when it is too long: how it ends says
    /// what it is.
    fn ui_localsend_fit(&self, ui: &egui::Ui, name: &str, room: f32) -> String {
        let font = egui::TextStyle::Body.resolve(ui.style());
        let fits = |text: &str| ui.painter().layout_no_wrap(text.to_string(), font.clone(), Color32::WHITE).size().x <= room;
        let all: Vec<char> = name.chars().collect();
        if all.len() <= 200 && fits(name) {
            return name.to_string();
        }
        let short = |keep: usize| -> String {
            let (start, end) = (&all[..keep.div_ceil(2)], &all[all.len() - keep / 2..]);
            start.iter().chain(['…'].iter()).chain(end).collect()
        };
        let most = all.len().saturating_sub(1).min(200);
        short((4..=most).rev().find(|&keep| fits(&short(keep))).unwrap_or(most.min(4)))
    }

    /// The settings: on or off, and the name the others see.
    pub(super) fn ui_localsend_setting(&mut self, ui: &mut egui::Ui) {
        self.form_label(ui, "Nombre en LocalSend:");
        let kept = luna_core::setkeys::text(&self.settings, "localsend/name");
        let mut text = self.ui_localsend.name.clone().unwrap_or_else(|| kept.clone());
        let field = ui.add(egui::TextEdit::singleline(&mut text).desired_width(220.0).hint_text(own_name("")));
        if field.changed() {
            self.ui_localsend.name = Some(text);
        }
        if field.lost_focus() {
            if let Some(text) = self.ui_localsend.name.take().filter(|t| *t != kept) {
                self.settings.set("localsend/name", text.trim());
                self.settings_changed(&ui.ctx().clone());
                // It is told anew with the new name.
                self.ui_localsend.wanted = false;
            }
        }
        ui.end_row();
    }
}

/// What the desktop's notifications say.
struct Texts {
    asks: String,
    one: String,
    many: String,
    came: String,
}

fn identity() -> std::io::Result<Arc<Identity>> {
    let file = Identity::file().ok_or(std::io::ErrorKind::NotFound)?;
    Identity::load_or_create(&file).map(Arc::new)
}

fn identity_kept() -> Option<Arc<Identity>> {
    if cfg!(test) {
        return None;
    }
    identity().ok()
}

/// Cable and Wi-Fi; in the tests, none.
fn local_addresses(rig: bool) -> Vec<std::net::Ipv4Addr> {
    if rig {
        return Vec::new();
    }
    networks().into_iter().filter(|n| n.kind == NetKind::Local).map(|n| n.address).collect()
}

fn start_receiving(
    name: String,
    lang: luna_core::i18n::Lang,
    rig: Option<Rig>,
    interfaces: Vec<std::net::Ipv4Addr>,
    events: Sender<Event>,
    texts: Texts,
    ctx: egui::Context,
) -> Result<Receiving, Refusal> {
    let because = |e: std::io::Error| Refusal::Because(e.to_string());
    let quiet = rig.is_some();
    let count = move |n: usize| if n == 1 { texts.one.clone() } else { fill(&texts.many, &[&n.to_string()]) };
    let told = move |event: Event| {
        let text = match &event {
            Event::Asks(offer) => Some(fill(&texts.asks, &[&offer.name, &count(offer.count)])),
            Event::Received { name, files, .. } if !files.is_empty() => Some(fill(&texts.came, &[name, &count(files.len())])),
            _ => None,
        };
        if events.send(event).is_ok() {
            ctx.request_repaint();
        }
        if let Some(text) = text.filter(|_| !quiet) {
            std::thread::spawn(move || luna_platform::notify::send("LocalSend", &text));
        }
    };
    if let Some(rig) = rig {
        let config = Config {
            identity: rig.identity,
            name,
            folder: rig.folder,
            lang,
            interfaces,
        };
        return Receiving::start_here(config, told).map_err(because);
    }
    let identity = identity().map_err(because)?;
    let folder = inbox().ok_or_else(|| Refusal::Because("Downloads".into()))?;
    let config = Config {
        identity: identity.clone(),
        name,
        folder,
        lang,
        interfaces,
    };
    Receiving::start(config, told).map_err(|e| {
        let taken = e.kind() == std::io::ErrorKind::AddrInUse;
        if taken && look_up(&identity, "127.0.0.1").is_ok_and(|p| p.fingerprint == identity.fingerprint) {
            return Refusal::Ours;
        }
        Refusal::Because(if taken { format!("{e} ({PORT})") } else { e.to_string() })
    })
}

#[cfg(all(test, unix))]
#[path = "ui_localsend_tests.rs"]
mod tests;
