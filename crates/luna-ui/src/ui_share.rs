//! «Compartir esta carpeta» (SHR): its window, and the button of the status
//! bar that is there for as long as a folder is shared.

use super::*;
use luna_platform::share::{self, Net, NetKind, Share, Texts};
use qrcodegen::{QrCode, QrCodeEcc};

#[derive(Default)]
pub(super) struct State {
    pub(super) share: Option<Share>,
    pub(super) window: Option<Window>,
    /// The tests' networks; `None` asks the system.
    pub(super) nets: Option<Vec<Net>>,
}

pub(super) struct Window {
    folder: PathBuf,
    nets: Vec<Net>,
    chosen: Option<usize>,
    error: Option<String>,
    copied: bool,
}

#[derive(Clone, Debug)]
pub(super) enum Act {
    Open(PathBuf),
}

/// The code of the link: dark on white in every theme, or cameras do not
/// read it.
fn draw_code(ui: &mut egui::Ui, link: &str) {
    let Ok(code) = QrCode::encode_text(link, QrCodeEcc::Medium) else { return };
    let cells = code.size() + 8; // four free cells on each side
    let cell = (220.0 / cells as f32).ceil();
    let side = cell * cells as f32;
    let (rect, resp) = ui.allocate_exact_size(vec2(side, side), Sense::hover());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, "QR"));
    let p = ui.painter();
    p.rect_filled(rect, 6.0, Color32::WHITE);
    for y in 0..code.size() {
        for x in 0..code.size() {
            if code.get_module(x, y) {
                let at = rect.min + vec2((x + 4) as f32 * cell, (y + 4) as f32 * cell);
                p.rect_filled(Rect::from_min_size(at, vec2(cell, cell)), 0.0, Color32::BLACK);
            }
        }
    }
}

impl App {
    /// The row of the menus, for a folder of the disk.
    pub(super) fn ui_share_row(&mut self, ui: &mut egui::Ui, folder: &Path) {
        if self.in_trash() || !folder.is_dir() {
            return;
        }
        if self.menu_row(ui, "network", self.t("Compartir esta carpeta…"), "", true) {
            self.acts.push(super::Act::UiShare(Act::Open(folder.to_path_buf())));
        }
    }

    pub(super) fn ui_share_act(&mut self, ctx: &egui::Context, act: Act) {
        let Act::Open(folder) = act;
        let nets = self.ui_share.nets.clone().unwrap_or_else(share::networks);
        // SHR-02: only Tailscale is chosen beforehand.
        let chosen = nets.iter().position(|n| n.kind == NetKind::Tailscale);
        self.ui_share.window = Some(Window {
            folder,
            nets,
            chosen,
            error: None,
            copied: false,
        });
        egui::Popup::close_all(ctx);
    }

    pub(super) fn ui_share_keys(&self) -> bool {
        self.ui_share.window.is_some()
    }

    /// SHR-08: in sight while something is shared.
    pub(super) fn ui_share_button(&mut self, ui: &mut egui::Ui, rect: Rect) -> bool {
        let Some(share) = &self.ui_share.share else { return false };
        let folder = share.folder.clone();
        let tip = self.t("Compartiendo «%1»").replace("%1", &ui_share_name(&folder));
        if self.tool(ui, rect, "network", 14.0, true, true, &tip).clicked() {
            self.acts.push(super::Act::UiShare(Act::Open(folder)));
        }
        true
    }

    fn ui_share_start(&mut self, ctx: &egui::Context, w: &mut Window) {
        let Some(net) = w.chosen.and_then(|i| w.nets.get(i)) else { return };
        let texts = Texts {
            lang: self.t("es").to_string(),
            empty: self.t("Esta carpeta está vacía.").to_string(),
            up: self.t("Subir").to_string(),
            more: self.t("… y %1 más").to_string(),
            foot: self.t("Solo lectura · compartida con Lana").to_string(),
        };
        // The one before ends first: its port is wanted.
        self.ui_share.share = None;
        let repaint = ctx.clone();
        match Share::start(&w.folder, net, texts, move || repaint.request_repaint()) {
            Ok(share) => {
                self.ui_share.share = Some(share);
                w.error = None;
                w.copied = false;
            }
            Err(e) => w.error = Some(format!("{} {e}", self.t("No se pudo compartir:"))),
        }
    }

    pub(super) fn ui_share_window(&mut self, ctx: &egui::Context) {
        let Some(mut w) = self.ui_share.window.take() else { return };
        let live = self
            .ui_share
            .share
            .as_ref()
            .filter(|s| s.folder == w.folder)
            .map(|s| (s.link(), s.taken(), s.address));
        let other = self.ui_share.share.as_ref().filter(|s| s.folder != w.folder).map(|s| ui_share_name(&s.folder));
        let (dim, yellow, red) = (c(self.theme.fg_dim), c(self.theme.yellow), c(self.theme.red));
        let (mut start, mut stop, mut close) = (false, false, false);
        egui::Modal::new(egui::Id::unique("compartir-carpeta"))
            .frame(self.dialog_frame())
            .show(ctx, |ui| {
                self.dialog_style(ui);
                ui.set_width(440.0);
                let line = |ui: &mut egui::Ui, text: &str, color| ui.add(egui::Label::new(RichText::new(text).color(color)).wrap());
                let title = if live.is_some() { "Compartiendo «%1»" } else { "Compartir «%1»" };
                let title = self.t(title).replace("%1", &ui_share_name(&w.folder));
                ui.add(egui::Label::new(RichText::new(title).size(self.scaled(15.0)).strong()).wrap());
                ui.add_space(6.0);
                if let Some((link, taken, _)) = &live {
                    ui.vertical_centered(|ui| draw_code(ui, link));
                    ui.add_space(4.0);
                    ui.add(egui::Label::new(link.as_str()).wrap());
                    line(ui, self.t("Quien tenga este enlace puede ver y descargar lo que hay en la carpeta."), dim);
                    let count = match (taken.files, &taken.last) {
                        (0, _) | (_, None) => self.t("Nadie ha descargado nada todavía.").to_string(),
                        (n, Some((name, who))) => self
                            .t("Descargas: %1. La última, «%2», desde %3.")
                            .replace("%1", &n.to_string())
                            .replace("%3", &who.to_string())
                            .replace("%2", name),
                    };
                    line(ui, &count, dim);
                } else {
                    line(
                        ui,
                        self.t("Una página web de solo lectura, con un enlace secreto. No salen los archivos ocultos ni los enlaces simbólicos. Deja de compartirse al cerrar Lana."),
                        dim,
                    );
                    if let Some(other) = &other {
                        line(ui, &self.t("«%1» dejará de compartirse.").replace("%1", other), yellow);
                    }
                    ui.add_space(6.0);
                    if w.nets.is_empty() {
                        line(ui, self.t("No hay ninguna red."), yellow);
                    }
                    for (i, net) in w.nets.iter().enumerate() {
                        let name = match net.kind {
                            NetKind::Tailscale => "Tailscale".to_string(),
                            NetKind::Local => format!("{} ({})", self.t("Red local"), net.interface),
                            NetKind::Other => net.interface.clone(),
                        };
                        ui.radio_value(&mut w.chosen, Some(i), format!("{name}  ·  {}", net.address));
                    }
                    match w.chosen.and_then(|i| w.nets.get(i)).map(|n| n.kind) {
                        Some(NetKind::Tailscale) => {
                            line(ui, self.t("Cifrado por Tailscale; solo para los dispositivos de tu red."), dim);
                        }
                        Some(_) => {
                            line(ui, self.t("Sin cifrar: en esa red, alguien podría leer el enlace y lo que se descargue."), yellow);
                            let text = self.t("Si hay un cortafuegos, tiene que dejar pasar el puerto TCP %1.");
                            line(ui, &text.replace("%1", &share::PORT.to_string()), dim);
                        }
                        None => {}
                    }
                }
                if let Some(e) = &w.error {
                    line(ui, e, red);
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if let Some((link, ..)) = &live {
                        let text = if w.copied { "Copiado" } else { "Copiar el enlace" };
                        if ui.button(self.t(text)).clicked() {
                            ui.ctx().copy_text(link.clone());
                            w.copied = true;
                        }
                        stop = ui.button(self.t("Dejar de compartir")).clicked();
                        close = ui.button(self.t("Cerrar")).clicked();
                    } else {
                        start = ui.add_enabled(w.chosen.is_some(), egui::Button::new(self.t("Compartir"))).clicked();
                        close = ui.button(self.t("Cancelar")).clicked();
                    }
                });
                ui.input(|i| {
                    start |= live.is_none() && w.chosen.is_some() && i.key_pressed(Key::Enter);
                    close |= i.key_pressed(Key::Escape);
                });
            });
        if stop {
            self.ui_share.share = None;
            self.note = Some(self.t("La carpeta ya no se comparte.").to_string());
            return;
        }
        if close {
            return;
        }
        if start {
            self.ui_share_start(ctx, &mut w);
            ctx.request_repaint();
        }
        self.ui_share.window = Some(w);
    }
}

fn ui_share_name(folder: &Path) -> String {
    folder.file_name().unwrap_or(folder.as_os_str()).to_string_lossy().into_owned()
}

#[cfg(all(test, unix))]
#[path = "ui_share_tests.rs"]
mod tests;
