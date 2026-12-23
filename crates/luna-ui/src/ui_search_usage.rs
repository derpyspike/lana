//! USE-01 to 06: the window that shows what takes up the space of a folder,
//! as a map of rectangles and as a list. The walk and the rectangles are in
//! `luna_core::usage`.

use super::*;
use luna_core::usage::{self, Area, Family, Usage, Watch, What};

/// Not drawn below this many square points; they go together.
const LEAST: f32 = 90.0;
/// Folders inside folders are drawn down to here.
const DEEP: usize = 8;
const HEAD: f32 = 20.0;

pub(in super::super) struct Win {
    root: PathBuf,
    watch: Arc<Watch>,
    rx: Option<Receiver<Option<Usage>>>,
    usage: Option<Usage>,
    /// The folder shown and the item chosen.
    at: usize,
    chosen: Option<usize>,
    apparent: bool,
    note: Option<String>,
}

/// Closed or measured again, the old walk stops.
impl Drop for Win {
    fn drop(&mut self) {
        self.watch.cancel.store(true, Ordering::Relaxed);
    }
}

enum Do {
    Enter(usize),
    /// By the other size.
    Sort,
    Measure(PathBuf),
    Show(usize),
    Trash(usize),
    Close,
}

/// A rectangle of the map; no node: several that are too small.
struct Cell {
    node: Option<usize>,
    rect: Rect,
    /// Its children are drawn inside.
    open: bool,
}

/// The rectangles of what `at` has, those of a folder before what is in it.
fn cells(u: &Usage, at: usize, apparent: bool, rect: Rect, depth: usize, out: &mut Vec<Cell>) {
    let all = &u.nodes[at].children;
    let total: f64 = all.iter().map(|i| u.nodes[*i].size(apparent) as f64).sum();
    if total <= 0.0 {
        return;
    }
    let big = |i: &&usize| u.nodes[**i].size(apparent) as f64 / total * f64::from(rect.area()) >= f64::from(LEAST);
    let mut nodes: Vec<Option<usize>> = all.iter().take_while(big).copied().map(Some).collect();
    let mut sizes: Vec<f64> = nodes.iter().flatten().map(|i| u.nodes[*i].size(apparent) as f64).collect();
    let rest = total - sizes.iter().sum::<f64>();
    if rest / total * f64::from(rect.area()) >= 1.0 {
        nodes.push(None);
        sizes.push(rest);
    }
    let room = Area {
        x: rect.left(),
        y: rect.top(),
        w: rect.width(),
        h: rect.height(),
    };
    for (node, a) in nodes.into_iter().zip(usage::treemap(&sizes, room)) {
        // Two points of the window between one and the next.
        let rect = Rect::from_min_size(pos2(a.x, a.y), vec2(a.w, a.h)).shrink(1.0);
        if rect.width() < 1.0 || rect.height() < 1.0 {
            continue;
        }
        let folder = node.filter(|i| !u.nodes[*i].children.is_empty());
        let open = folder.is_some() && depth < DEEP && rect.width() > 90.0 && rect.height() > 60.0;
        out.push(Cell { node, rect, open });
        if let (Some(i), true) = (folder, open) {
            let inside = Rect::from_min_max(rect.min + vec2(3.0, HEAD), rect.max - vec2(3.0, 3.0));
            cells(u, i, apparent, inside, depth + 1, out);
        }
    }
}

impl App {
    pub(super) fn usage_open(&mut self, ctx: &egui::Context, root: PathBuf) {
        let apparent = self.ui_search.usage.as_ref().is_some_and(|w| w.apparent);
        let watch = Arc::new(Watch::default());
        let (tx, rx) = channel();
        let (to, seen, ctx) = (root.clone(), watch.clone(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(usage::measure(&to, &seen));
            ctx.request_repaint();
        });
        self.ui_search.usage = Some(Win {
            root,
            watch,
            rx: Some(rx),
            usage: None,
            at: 0,
            chosen: None,
            apparent,
            note: None,
        });
    }

    pub(super) fn usage_take(&mut self) {
        let Some(w) = self.ui_search.usage.as_mut() else { return };
        if let Some(found) = w.rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            w.rx = None;
            if found.is_none() {
                w.note = Some(tr(self.lang, "No se pudo leer la carpeta.").to_string());
            }
            w.usage = found;
            if let (Some(u), true) = (&mut w.usage, w.apparent) {
                u.sort(true);
            }
        }
    }

    fn usage_name(&self, u: &Usage, i: usize) -> String {
        let n = &u.nodes[i];
        match n.what {
            What::Rest => self.t("%1 archivos más pequeños").replace("%1", &n.files.to_string()),
            _ if i == 0 => u
                .root
                .file_name()
                .map_or_else(|| u.root.to_string_lossy().into_owned(), |n| n.to_string_lossy().into_owned()),
            _ => n.name.to_string_lossy().into_owned(),
        }
    }

    /// USE-04. The three hues are told apart by colour-blind eyes in any
    /// pair, on light and on dark, which a theme's own colours need not be.
    fn usage_colour(&self, family: Family) -> Color32 {
        let hex = |n: u32| Color32::from_rgb((n >> 16) as u8, (n >> 8) as u8, n as u8);
        match (family, self.theme.light) {
            (Family::Media, true) => hex(0x257de0),
            (Family::Media, false) => hex(0x338ced),
            (Family::Packed, true) => hex(0xf47230),
            (Family::Packed, false) => hex(0xe76624),
            (Family::Document, true) => hex(0x00b894),
            (Family::Document, false) => hex(0x00a888),
            (Family::Other, _) => c(self.theme.muted),
        }
    }

    fn usage_family(u: &Usage, i: usize) -> Family {
        match u.nodes[i].what {
            What::File => usage::family(&u.nodes[i].name),
            _ => Family::Other,
        }
    }

    pub(super) fn usage_window(&mut self, ctx: &egui::Context) {
        let Some(mut w) = self.ui_search.usage.take() else { return };
        let mut open = true;
        let mut todo = None;
        let name = w.root.file_name().unwrap_or(w.root.as_os_str()).to_string_lossy().into_owned();
        egui::Window::new(self.t("Espacio en «%1»").replace("%1", &name))
            .id(egui::Id::unique("espacio"))
            .open(&mut open)
            .collapsible(false)
            .default_size(vec2(1000.0, 620.0))
            .frame(self.dialog_frame())
            .show(ctx, |ui| {
                self.dialog_style(ui);
                self.usage_contents(ui, &mut w, &mut todo);
            });
        if !open {
            todo = Some(Do::Close);
        }
        match todo {
            Some(Do::Close) => return,
            Some(Do::Measure(root)) => {
                self.ui_search.usage = Some(w); // for its switch
                self.usage_open(ctx, root);
                return;
            }
            Some(Do::Enter(i)) => (w.at, w.chosen, w.note) = (i, None, None),
            Some(Do::Sort) => {
                if let Some(u) = &mut w.usage {
                    u.sort(w.apparent);
                }
            }
            Some(Do::Show(i)) => {
                if let Some(u) = &w.usage {
                    let path = u.path(i);
                    if let Some(folder) = path.parent().filter(|_| i != 0) {
                        self.go(ctx, folder.to_owned());
                        self.select_after = vec![path];
                    }
                }
            }
            Some(Do::Trash(i)) => self.usage_trash(ctx, &mut w, i),
            None => {}
        }
        self.ui_search.usage = Some(w);
    }

    /// USE-06: as the duplicates (DUP-07), one step that can be undone.
    fn usage_trash(&mut self, ctx: &egui::Context, w: &mut Win, i: usize) {
        let Some(u) = &mut w.usage else { return };
        let (gone, error) = self.send_to_trash(&[u.path(i)]);
        w.note = Some(match error {
            None => self.t("En la papelera: el espacio se libera al vaciarla.").to_string(),
            Some(e) => format!("{}: {e}", self.t("No se pudo mover a la papelera")),
        });
        if !gone.is_empty() {
            u.remove(i, w.apparent);
            w.chosen = None;
            self.history.record(Step::Trash(gone));
            self.ui_places_trash_changed();
            self.reload(ctx);
        }
    }

    fn usage_contents(&self, ui: &mut egui::Ui, w: &mut Win, todo: &mut Option<Do>) {
        let size = |n: u64| format::size(n, self.size_iec, self.lang);
        let Some(u) = &w.usage else {
            if w.rx.is_some() {
                let (files, disk) = (w.watch.files.load(Ordering::Relaxed), w.watch.disk.load(Ordering::Relaxed));
                let text = self.t("Midiendo… %1 archivos, %2");
                ui.label(text.replace("%1", &files.to_string()).replace("%2", &size(disk)));
                ui.ctx().request_repaint_after(Duration::from_millis(200));
            }
            if let Some(note) = &w.note {
                ui.label(note.as_str());
            }
            if ui.button(self.t("Cerrar")).clicked() {
                *todo = Some(Do::Close);
            }
            return;
        };
        let dim = c(self.theme.fg_dim);
        // USE-05: the way back.
        ui.horizontal_wrapped(|ui| {
            for i in u.trail(w.at) {
                if i != 0 {
                    ui.label(RichText::new("›").color(dim));
                }
                if ui.add_enabled(i != w.at, egui::Button::new(self.usage_name(u, i))).clicked() {
                    *todo = Some(Do::Enter(i));
                }
            }
            let here = &u.nodes[w.at];
            let total = self.t("%1 en %2 archivos");
            ui.label(RichText::new(total.replace("%1", &size(here.size(w.apparent))).replace("%2", &here.files.to_string())).strong());
        });
        ui.horizontal(|ui| {
            let text = self.t("Tamaño de los archivos, no lo que ocupan en el disco");
            if ui.checkbox(&mut w.apparent, text).changed() {
                *todo = Some(Do::Sort);
            }
            if ui.button(self.t("Medir de nuevo")).clicked() {
                *todo = Some(Do::Measure(w.root.clone()));
            }
        });
        let mut left_out = Vec::new();
        for (count, what) in [
            (u.unread, "%1 carpetas no se pudieron leer: no están en la cuenta."),
            (u.others, "%1 carpetas son de otro disco o volumen: no están en la cuenta."),
        ] {
            if count > 0 {
                left_out.push(self.t(what).replace("%1", &count.to_string()));
            }
        }
        if !left_out.is_empty() {
            ui.label(RichText::new(left_out.join("  ")).color(c(self.theme.yellow)));
        }
        let height = (ui.available_height() - 74.0).max(160.0);
        let list_w = 280.0;
        ui.horizontal_top(|ui| {
            let map = vec2((ui.available_width() - list_w - 10.0).max(200.0), height);
            self.usage_map(ui, u, w.at, w.apparent, map, &mut w.chosen, todo);
            ui.vertical(|ui| {
                ui.set_width(list_w);
                self.usage_list(ui, u, w.at, w.apparent, height, &mut w.chosen, todo);
            });
        });
        ui.horizontal(|ui| {
            for (family, name) in [
                (Family::Media, "Fotos, vídeo y música"),
                (Family::Packed, "Comprimidos e imágenes de disco"),
                (Family::Document, "Documentos"),
                (Family::Other, "Lo demás"),
            ] {
                let (rect, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
                ui.painter().rect_filled(rect, 2.0, self.usage_colour(family));
                ui.label(RichText::new(self.t(name)).color(dim));
            }
        });
        ui.horizontal(|ui| {
            let node = w.chosen.map(|i| (i, u.nodes[i].what));
            let can = |ok: fn(What) -> bool| node.filter(|(_, what)| ok(*what)).map(|n| n.0);
            let show = can(|what| what != What::Rest);
            let trash = can(|what| matches!(what, What::Folder | What::File));
            if ui.add_enabled(show.is_some(), egui::Button::new(self.t("Mostrar en el panel"))).clicked() {
                *todo = show.map(Do::Show);
            }
            if ui.add_enabled(trash.is_some(), egui::Button::new(self.t("Mover a la papelera"))).clicked() {
                *todo = trash.map(Do::Trash);
            }
            if ui.button(self.t("Cerrar")).clicked() {
                *todo = Some(Do::Close);
            }
            let text = match (&w.note, w.chosen) {
                (_, Some(i)) => format!("{}  ·  {}", u.path(i).display(), size(u.nodes[i].size(w.apparent))),
                (Some(note), None) => note.clone(),
                _ => String::new(),
            };
            ui.add(egui::Label::new(RichText::new(text).color(dim)).truncate());
        });
    }

    /// What a double click does: into a folder, or measuring the other disk.
    fn usage_enter(u: &Usage, i: usize) -> Option<Do> {
        match u.nodes[i].what {
            What::Folder if !u.nodes[i].children.is_empty() => Some(Do::Enter(i)),
            What::Other => Some(Do::Measure(u.path(i))),
            _ => None,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn usage_map(&self, ui: &mut egui::Ui, u: &Usage, at: usize, apparent: bool, size: egui::Vec2, chosen: &mut Option<usize>, todo: &mut Option<Do>) {
        let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
        let mut all = Vec::new();
        cells(u, at, apparent, rect, 1, &mut all);
        let p = ui.painter().with_clip_rect(rect);
        // The innermost one is the last that has the pointer.
        let under = resp.hover_pos().and_then(|pos| all.iter().rposition(|cell| cell.rect.contains(pos)));
        let (surface, fg) = (c(self.theme.bg), c(self.theme.fg));
        let text_px = self.ui_text();
        let written = |n: u64| format::size(n, self.size_iec, self.lang);
        for (k, cell) in all.iter().enumerate() {
            let hue = self.usage_colour(cell.node.map_or(Family::Other, |i| App::usage_family(u, i)));
            // A tint, so that the names stay in the colour of all texts, and
            // the hue itself in a strip.
            let fill = if cell.open {
                surface.lerp_to_gamma(hue, 0.12)
            } else {
                surface.lerp_to_gamma(hue, 0.35)
            };
            p.rect_filled(cell.rect, 3.0, fill);
            if !cell.open && cell.rect.width() > 10.0 {
                p.rect_filled(Rect::from_min_size(cell.rect.min, vec2(3.0, cell.rect.height())), 0.0, hue);
            }
            let is_chosen = cell.node.is_some() && cell.node == *chosen;
            if is_chosen || under == Some(k) {
                let line = Stroke::new(if is_chosen { 2.0 } else { 1.0 }, if is_chosen { c(self.theme.accent) } else { fg });
                p.rect_stroke(cell.rect, 3.0, line, egui::StrokeKind::Inside);
            }
            let room = cell.rect.width() - 14.0;
            let Some(i) = cell.node.filter(|_| room > 30.0 && cell.rect.height() > text_px * 1.5) else {
                continue;
            };
            // A name cut short still says something; a size does not.
            let fits = |text: &str| self.galley(&p, text, text_px, fg, PLAIN).size().x <= room;
            let write = |y: f32, text: &str, colour| {
                let text = self.elide_middle(&p, text, room, text_px, PLAIN);
                self.text(&p, cell.rect.min + vec2(8.0, y), Align2::LEFT_TOP, &text, text_px, colour, PLAIN);
            };
            let (name, bytes) = (self.usage_name(u, i), written(u.nodes[i].size(apparent)));
            if cell.open {
                let both = format!("{name}  {bytes}");
                write(2.0, if fits(&both) { &both } else { &name }, fg);
            } else {
                write(3.0, &name, fg);
                if cell.rect.height() > text_px * 3.0 && fits(&bytes) {
                    write(3.0 + text_px * 1.35, &bytes, c(self.theme.fg_dim));
                }
            }
        }
        let hit = under.and_then(|k| all[k].node);
        if resp.clicked() {
            *chosen = hit;
        }
        if let (true, Some(i)) = (resp.double_clicked(), hit) {
            *todo = App::usage_enter(u, i);
        }
        if let Some(k) = under {
            let text = match all[k].node {
                Some(i) => self.usage_tip(u, at, i, apparent),
                None => self.t("Varias cosas demasiado pequeñas para dibujarlas").to_string(),
            };
            resp.on_hover_text_at_pointer(text);
        }
    }

    fn usage_share(u: &Usage, at: usize, i: usize, apparent: bool) -> String {
        let whole = u.nodes[at].size(apparent).max(1) as f64;
        format!("{:.1} %", u.nodes[i].size(apparent) as f64 / whole * 100.0)
    }

    fn usage_tip(&self, u: &Usage, at: usize, i: usize, apparent: bool) -> String {
        let n = &u.nodes[i];
        let mut text = format!(
            "{}\n{}  ·  {}",
            u.path(i).display(),
            format::size(n.size(apparent), self.size_iec, self.lang),
            App::usage_share(u, at, i, apparent)
        );
        let more = match n.what {
            What::Folder => self.t("%1 archivos").replace("%1", &n.files.to_string()),
            What::Rest => self.usage_name(u, i),
            What::Other => self.t("De otro disco: doble clic para medirlo").to_string(),
            What::Unread => self.t("No se pudo leer").to_string(),
            What::File => return text,
        };
        text.push('\n');
        text.push_str(&more);
        text
    }

    /// The same as the map, in words.
    #[allow(clippy::too_many_arguments)]
    fn usage_list(&self, ui: &mut egui::Ui, u: &Usage, at: usize, apparent: bool, height: f32, chosen: &mut Option<usize>, todo: &mut Option<Do>) {
        let rows = &u.nodes[at].children;
        let row_h = self.menu_row_h();
        ui.spacing_mut().item_spacing.y = 0.0;
        egui::ScrollArea::vertical()
            .id_salt("espacio-lista")
            .max_height(height)
            .auto_shrink([false, false])
            .show_rows(ui, row_h, rows.len(), |ui, range| {
                for &i in &rows[range] {
                    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), row_h), Sense::click());
                    let name = self.usage_name(u, i);
                    let p = ui.painter();
                    if *chosen == Some(i) || resp.hovered() {
                        let strength = if *chosen == Some(i) { 90 } else { 40 };
                        p.rect_filled(rect, look::radius_small(), alpha(self.theme.accent, strength));
                    }
                    let mark = Rect::from_center_size(rect.left_center() + vec2(8.0, 0.0), vec2(4.0, row_h - 10.0));
                    p.rect_filled(mark, 1.0, self.usage_colour(App::usage_family(u, i)));
                    let bytes = match u.nodes[i].what {
                        What::Other => self.t("otro disco").to_string(),
                        What::Unread => self.t("sin leer").to_string(),
                        _ => format::size(u.nodes[i].size(apparent), self.size_iec, self.lang),
                    };
                    let dim = c(self.theme.fg_dim);
                    let right = self.text(
                        p,
                        rect.right_center() - vec2(6.0, 0.0),
                        Align2::RIGHT_CENTER,
                        &bytes,
                        self.ui_text(),
                        dim,
                        PLAIN,
                    );
                    let shown = self.elide_middle(p, &name, right.left() - rect.left() - 26.0, self.ui_text(), PLAIN);
                    self.text(
                        p,
                        rect.left_center() + vec2(16.0, 0.0),
                        Align2::LEFT_CENTER,
                        &shown,
                        self.ui_text(),
                        c(self.theme.fg),
                        PLAIN,
                    );
                    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ListItem, true, format!("{name}, {bytes}")));
                    if resp.clicked() {
                        *chosen = Some(i);
                    }
                    if resp.double_clicked() {
                        *todo = App::usage_enter(u, i);
                    }
                    resp.on_hover_text(self.usage_tip(u, at, i, apparent));
                }
            });
    }
}

#[cfg(test)]
impl Win {
    pub(in super::super) fn usage(&self) -> Option<&Usage> {
        self.usage.as_ref()
    }

    pub(in super::super) fn state(&self) -> (usize, Option<usize>) {
        (self.at, self.chosen)
    }
}
