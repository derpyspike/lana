//! Taildrive (TDV): its row in the sidebar, the mark of the folders this
//! device shares, and the window that shares one or stops.
//!
//! Looking and changing inside `taildrive:///…` is `ui_admin.rs`'s, as
//! root's folders are: both are reached by asking (`luna_core::admin::Ops`),
//! not as files of the system.

use super::*;
use luna_core::admin as adm;
use luna_core::taildrive::{self as core, Rights, Shared};
use luna_platform::taildrive as tail;

#[cfg(test)]
#[path = "ui_drive_tests.rs"]
mod tests;

/// How often `tailscale` is asked, while the window is being drawn.
const EVERY: Duration = Duration::from_secs(60);
/// TDV-08: more than this is not brought only to be looked at.
pub(super) const MOST_PREVIEW: u64 = 200 << 20;

#[derive(Default)]
pub(super) struct State {
    pub(super) rights: Rights,
    pub(super) shares: Vec<Shared>,
    pub(super) window: Option<Window>,
    asked: Option<Instant>,
    looking: Option<Receiver<(Rights, Vec<Shared>)>>,
    doing: Option<Receiver<Did>>,
    /// The tests' devices and their shares.
    #[cfg(test)]
    pub(super) fake: Option<Arc<dyn adm::Ops>>,
}

pub(super) struct Window {
    folder: PathBuf,
    name: String,
    /// Why it cannot be shared at all.
    no: Option<&'static str>,
    error: Option<String>,
    fresh: bool,
}

/// What a thread did: shared (or stopped sharing) this folder by this name.
struct Did {
    folder: PathBuf,
    name: String,
    share: bool,
    result: Result<(), String>,
}

pub(super) enum Act {
    Open(PathBuf),
}

impl App {
    /// Whatever does the operations of a place of Taildrive; for a job,
    /// one that stops when the job does.
    pub(super) fn ui_drive_ops(&self, control: Option<Arc<Control>>) -> Arc<dyn adm::Ops> {
        #[cfg(test)]
        if let Some(fake) = &self.ui_drive.fake {
            return fake.clone();
        }
        if self.fake_bin.is_some() {
            return Arc::new(tail::Drive::at("http://127.0.0.1:9", control)); // a test asks nobody
        }
        Arc::new(control.map_or_else(tail::Drive::default, tail::Drive::for_job))
    }

    pub(super) fn ui_drive_poll(&mut self, ctx: &egui::Context) {
        if self.fake_bin.is_none() && self.ui_drive.looking.is_none() && self.ui_drive.asked.is_none_or(|t| t.elapsed() > EVERY) {
            self.ui_drive.asked = Some(Instant::now());
            let (tx, rx) = channel();
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                if tx.send(tail::look()).is_ok() {
                    ctx.request_repaint();
                }
            });
            self.ui_drive.looking = Some(rx);
        }
        match self.ui_drive.looking.as_ref().map(Receiver::try_recv) {
            Some(Ok((rights, shares))) => {
                (self.ui_drive.rights, self.ui_drive.shares) = (rights, shares);
                self.ui_drive.looking = None;
            }
            Some(Err(std::sync::mpsc::TryRecvError::Disconnected)) => self.ui_drive.looking = None,
            _ => {}
        }
        if let Some(Ok(did)) = self.ui_drive.doing.as_ref().map(Receiver::try_recv) {
            self.ui_drive.doing = None;
            self.ui_drive_did(did);
        }
    }

    fn ui_drive_did(&mut self, did: Did) {
        let label = ui_drive_label(&did.folder);
        match did.result {
            Ok(()) => {
                self.ui_drive.shares.retain(|s| s.name != did.name);
                if did.share {
                    self.ui_drive.shares.push(Shared {
                        name: did.name,
                        path: did.folder,
                    });
                }
                // An answer asked for before this one is older than it.
                self.ui_drive.looking = None;
                self.ui_drive.window = None;
                let text = if did.share {
                    "«%1» se comparte ya con Taildrive."
                } else {
                    "«%1» ya no se comparte con Taildrive."
                };
                self.note = Some(self.t(text).replace("%1", &label));
            }
            Err(why) => {
                let text = self.t("Tailscale no quiso: %1").replace("%1", &why);
                match &mut self.ui_drive.window {
                    Some(w) => w.error = Some(text),
                    None => self.note = Some(text),
                }
            }
        }
    }

    /// TDV-02: under «Red», where the tailnet lets this device look.
    pub(super) fn ui_drive_sidebar(&mut self, ui: &mut egui::Ui, target: &mut Option<PathBuf>) {
        // Another program could do nothing with one of its paths (CHO).
        if !self.ui_drive.rights.access || self.ui_chooser.dialog.is_some() {
            return;
        }
        let path = PathBuf::from("taildrive:///");
        let tip = self.t("Lo que comparten tus otros dispositivos");
        let (row, _) = self.ui_remote_row(ui, "network-workgroup-symbolic", "network", "Taildrive", adm::is_drive(&self.path), tip, false);
        if row.middle_clicked() {
            self.acts.push(super::Act::NewTab(path.clone()));
        }
        egui::Popup::context_menu(&row).show(|ui| {
            self.menu_size(ui);
            if self.menu_row(ui, "newtab", self.t("Abrir en pestaña nueva"), "", true) {
                self.acts.push(super::Act::NewTab(path.clone()));
            }
            if self.menu_row(ui, "split", self.t("Abrir en el otro panel"), "", true) {
                self.acts.push(super::Act::OpenInOther(path.clone()));
            }
        });
        if row.clicked() {
            *target = Some(path);
        }
    }

    fn ui_drive_shared(&self, folder: &Path) -> Option<&Shared> {
        self.ui_drive.shares.iter().find(|s| s.path == folder)
    }

    /// TDV-10: the row of the menus, for a folder of the disk.
    pub(super) fn ui_drive_row(&mut self, ui: &mut egui::Ui, folder: &Path) {
        if !self.ui_drive.rights.share || self.in_trash() || self.ui_remote_is_remote(folder) || !folder.is_dir() {
            return;
        }
        let text = if self.ui_drive_shared(folder).is_some() {
            "Compartida con Taildrive…"
        } else {
            "Compartir con Taildrive…"
        };
        if self.menu_row(ui, "network", self.t(text), "", true) {
            self.acts.push(super::Act::UiDrive(Act::Open(folder.to_path_buf())));
        }
    }

    pub(super) fn ui_drive_act(&mut self, ctx: &egui::Context, act: Act) {
        let Act::Open(folder) = act;
        // The real place: a link could lead to the whole home.
        let folder = std::fs::canonicalize(&folder).unwrap_or(folder);
        let home = self.home.as_deref().map(|h| std::fs::canonicalize(h).unwrap_or(h.to_path_buf()));
        self.ui_drive.window = Some(Window {
            name: core::suggest(&folder, &self.ui_drive.shares),
            no: core::too_much(&folder, home.as_deref().unwrap_or(Path::new("/"))),
            folder,
            error: None,
            fresh: true,
        });
        egui::Popup::close_all(ctx);
    }

    pub(super) fn ui_drive_keys(&self) -> bool {
        self.ui_drive.window.is_some()
    }

    fn ui_drive_do(&mut self, ctx: &egui::Context, folder: PathBuf, name: String, share: bool) {
        let (tx, rx) = channel();
        self.ui_drive.doing = Some(rx);
        let (ctx, test) = (ctx.clone(), self.fake_bin.is_some());
        std::thread::spawn(move || {
            let result = match (test, share) {
                (true, _) => Ok(()), // a test shares nothing
                (_, true) => tail::share(&name, &folder),
                (_, false) => tail::unshare(&name),
            };
            let did = Did { folder, name, share, result };
            if tx.send(did).is_ok() {
                ctx.request_repaint();
            }
        });
    }

    pub(super) fn ui_drive_window(&mut self, ctx: &egui::Context) {
        let Some(mut w) = self.ui_drive.window.take() else { return };
        let shared = self.ui_drive_shared(&w.folder).map(|s| s.name.clone());
        let busy = self.ui_drive.doing.is_some();
        let (dim, yellow, red) = (c(self.theme.fg_dim), c(self.theme.yellow), c(self.theme.red));
        let (mut go, mut close) = (false, false);
        egui::Modal::new(egui::Id::unique("compartir-taildrive"))
            .frame(self.dialog_frame())
            .show(ctx, |ui| {
                self.dialog_style(ui);
                ui.set_width(440.0);
                let line = |ui: &mut egui::Ui, text: &str, color| ui.add(egui::Label::new(RichText::new(text).color(color)).wrap());
                let title = if shared.is_some() {
                    "«%1» se comparte con Taildrive"
                } else {
                    "Compartir «%1» con Taildrive"
                };
                let title = self.t(title).replace("%1", &ui_drive_label(&w.folder));
                ui.add(egui::Label::new(RichText::new(title).size(self.scaled(15.0)).strong()).wrap());
                ui.add_space(6.0);
                let mut ready = !busy;
                let what = "Tus otros dispositivos podrán ver, cambiar y borrar lo que hay dentro, según las reglas de tu red de Tailscale. Se sigue compartiendo aunque cierres Lana o reinicies.";
                if let Some(name) = &shared {
                    line(ui, &self.t("Se comparte como «%1».").replace("%1", name), dim);
                    line(ui, self.t(what), dim);
                } else if let Some(no) = w.no {
                    line(ui, self.t(no), yellow);
                    ready = false;
                } else {
                    line(ui, self.t(what), yellow);
                    ui.add_space(6.0);
                    let label = ui.label(self.t("Nombre"));
                    let field = egui::TextEdit::singleline(&mut w.name).desired_width(420.0);
                    let field = ui.add_enabled(!busy, field).labelled_by(label.id);
                    if std::mem::take(&mut w.fresh) {
                        field.request_focus();
                    }
                    if !core::valid_name(&w.name) {
                        line(ui, self.t("Solo minúsculas sin acentos, números, espacios, «_» y paréntesis."), yellow);
                        ready = false;
                    } else if self.ui_drive.shares.iter().any(|s| s.name == w.name) {
                        // Tailscale would change the folder of that name.
                        line(ui, self.t("Ya compartes otra carpeta con ese nombre."), yellow);
                        ready = false;
                    }
                }
                if let Some(e) = &w.error {
                    line(ui, e, red);
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let text = if shared.is_some() { "Dejar de compartir con Taildrive" } else { "Compartir" };
                    go = ui.add_enabled(ready, egui::Button::new(self.t(text))).clicked();
                    close = ui.button(self.t(if shared.is_some() { "Cerrar" } else { "Cancelar" })).clicked();
                });
                ui.input(|i| {
                    // Intro shares; stopping is only done by its button.
                    go |= ready && shared.is_none() && i.key_pressed(Key::Enter);
                    close |= i.key_pressed(Key::Escape);
                });
            });
        if close {
            return;
        }
        if go {
            w.error = None;
            let name = shared.clone().unwrap_or(w.name.clone());
            self.ui_drive_do(ctx, w.folder.clone(), name, shared.is_none());
        }
        self.ui_drive.window = Some(w);
    }

    /// TDV-13: at the lower right of the icon of a folder that is shared.
    pub(super) fn ui_drive_mark(&self, p: &Painter, rect: Rect, e: &Entry) {
        if !e.is_dir || self.ui_drive_shared(&e.path).is_none() {
            return;
        }
        let t = &self.theme;
        let side = rect.width().min(rect.height());
        let d = (side * 0.34).clamp(10.0, 24.0).min(side * 0.7);
        let centre = pos2(rect.right() - d / 2.0, rect.bottom() - d / 2.0);
        p.circle_filled(centre, d / 2.0 + 1.0, c(t.bg));
        p.circle_filled(centre, d / 2.0, c(t.accent));
        lineicons::paint(p, Rect::from_center_size(centre, vec2(d * 0.7, d * 0.7)), "network", c(t.bg));
    }
}

fn ui_drive_label(folder: &Path) -> String {
    folder.file_name().unwrap_or(folder.as_os_str()).to_string_lossy().into_owned()
}
