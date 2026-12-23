//! PRV-70 to 74 (Lana): the preview pane, beside the view. It shows what
//! the Space window would (PRV-15 to 41, 60, 61) for the item the
//! selection settles on, and follows it; it never takes the keyboard and
//! never plays a song. Its loads are requests of their own, so the Space
//! window and the pane never stand in each other's way.

use super::preview::{Load, Preview};
use super::*;
use std::time::{Duration, Instant};

/// PRV-71: how long the selection must stay on one item before it is
/// read: walking with the arrows does not decode every photo on the way.
const SETTLE: Duration = Duration::from_millis(150);

/// PRV-70: its width, by default and at the ends.
pub(in crate::app) const WIDTH: (f32, f32, f32) = (340.0, 240.0, 600.0);

/// What the pane is asked to show.
#[derive(Clone, PartialEq)]
enum Wanted {
    Nothing,
    One(Entry),
    /// Several selected: how many, and the bytes of their files.
    Many(usize, u64),
}

impl App {
    /// PRV-70: `view/previewPane`.
    pub(in crate::app) fn ui_media_pane_on(&self) -> bool {
        luna_core::setkeys::flag(&self.settings, "view/previewPane")
    }

    /// PRV-70: F11 and the button of the status bar.
    pub(in crate::app) fn ui_media_pane_toggle(&mut self) {
        let on = !self.ui_media_pane_on();
        self.settings.set("view/previewPane", on);
        self.save_settings();
        if !on {
            self.ui_media.pane = None;
            self.ui_media.pane_wait = None;
            self.ui_media.pane_requests.next(); // what is still coming is for nobody
        }
    }

    /// PRV-70: the width it was left at.
    pub(in crate::app) fn ui_media_pane_width(&self) -> f32 {
        (luna_core::setkeys::int(&self.settings, "view/previewPaneWidth") as f32).clamp(WIDTH.1, WIDTH.2)
    }

    /// PRV-70: the width it was dragged to, kept when the drag ends.
    pub(in crate::app) fn ui_media_pane_resized(&mut self, width: f32) {
        let width = width.round().clamp(WIDTH.1, WIDTH.2) as i64;
        if width != luna_core::setkeys::int(&self.settings, "view/previewPaneWidth") {
            self.settings.set("view/previewPaneWidth", width);
            self.save_settings();
        }
    }

    /// PRV-72: as PRV-02: the current item if it is selected, else the
    /// first of the selection; several, a count. Nothing in an
    /// administrator's folder (PRV-11: only a copy is ever read there).
    fn pane_wanted(&self) -> Wanted {
        if self.ui_admin_here() {
            return Wanted::Nothing;
        }
        let picked = self.selected();
        match picked.as_slice() {
            [] => Wanted::Nothing,
            [e] => Wanted::One(e.clone()),
            many => Wanted::Many(many.len(), many.iter().filter(|e| !e.is_dir).filter_map(|e| e.size).sum()),
        }
    }

    /// PRV-71: the pane follows the selection once it has stayed put for
    /// [`SETTLE`]; a file that changed on disk is read again.
    fn pane_follow(&mut self, ctx: &egui::Context, win: egui::Vec2) {
        let Wanted::One(e) = self.pane_wanted() else {
            if self.ui_media.pane.is_some() {
                self.ui_media.pane = None;
                self.ui_media.pane_requests.next();
            }
            self.ui_media.pane_wait = None;
            return;
        };
        let same = |p: &Preview| p.entry.path == e.path && p.entry.mtime == e.mtime && p.entry.size == e.size;
        if self.ui_media.pane.as_ref().is_some_and(same) {
            self.ui_media.pane_wait = None;
            return;
        }
        let since = match &self.ui_media.pane_wait {
            Some((path, since)) if *path == e.path => *since,
            _ => {
                let now = Instant::now();
                self.ui_media.pane_wait = Some((e.path.clone(), now));
                now
            }
        };
        let waited = since.elapsed();
        if waited < SETTLE {
            ctx.request_repaint_after(SETTLE - waited);
            return;
        }
        self.ui_media.pane_wait = None;
        let mut p = Preview::new(e, (win.x, win.y));
        p.win = win;
        self.ui_media.pane = Some(p);
        self.load_pane(ctx);
    }

    /// PRV-12 for the pane: its own request, on a thread; never a song.
    fn load_pane(&mut self, ctx: &egui::Context) {
        let bring = self.ui_paper_bring();
        let folders = self.media_folders();
        let (programs, lang) = (self.programs(), self.lang);
        let request = self.ui_media.pane_requests.next();
        let Some(p) = &mut self.ui_media.pane else { return };
        p.clear();
        let load = Load {
            request,
            pane: true,
            tx: self.ui_media.tx.clone(),
            ctx: ctx.clone(),
            programs,
            lang,
            cancel: p.cancel.clone(),
            area: luna_media::preview::decode_box(p.win.x as u32, p.win.y as u32, ctx.pixels_per_point()),
        };
        let (path, mime) = (p.entry.path.clone(), mime_of(&p.entry));
        let requests = self.ui_media.pane_requests.clone();
        std::thread::spawn(move || {
            let _ = bring.bring(&path); // PLX-05: a document not here yet
            load.file(&path, mime, folders.map(|f| f.user), &requests);
        });
    }

    /// PRV-73: name, dimmed line, the content and its data; with nothing
    /// or several selected, a line that says so.
    pub(in crate::app) fn ui_media_pane(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let win = ui.available_size();
        self.pane_follow(&ctx, win);
        let t = self.theme.clone();
        let dim = c(t.fg_dim);
        let Some(mut p) = self.ui_media.pane.take() else {
            let text = match self.pane_wanted() {
                Wanted::Many(n, bytes) => {
                    let mut s = self.t("%1 elementos seleccionados").replace("%1", &n.to_string());
                    if bytes > 0 {
                        s.push_str(&format!("\n{}", format::size(bytes, self.size_iec, self.lang)));
                    }
                    s
                }
                // Waiting for the selection to settle: nothing new yet.
                Wanted::One(_) => String::new(),
                Wanted::Nothing => self.t("Elige un archivo para verlo aquí").to_string(),
            };
            ui.centered_and_justified(|ui| {
                ui.label(RichText::new(text).color(dim));
            });
            return;
        };
        p.win = win;
        ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
        let title = RichText::new(p.entry.display_name())
            .size(self.scaled(14.0))
            .family(FontFamily::Name(fonts::BOLD.into()))
            .color(c(t.fg));
        ui.add(egui::Label::new(title).selectable(true).wrap())
            .on_hover_text(p.entry.path.to_string_lossy());
        ui.add(egui::Label::new(RichText::new(self.preview_line(&p)).color(dim)).wrap());
        ui.add_space(4.0);
        ui.with_layout(egui::Layout::bottom_up(Align::Center), |ui| {
            let facts = self.facts_job(&p, dim);
            if !facts.text.is_empty() {
                ui.add(egui::Label::new(facts).wrap());
            }
            ui.with_layout(egui::Layout::top_down(Align::Center), |ui| self.preview_content(ui, &mut p, false));
        });
        self.ui_media.pane = Some(p);
    }
}
