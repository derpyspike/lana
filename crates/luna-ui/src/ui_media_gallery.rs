//! The gallery (GAL): a view of photos and videos in rows as wide as the
//! panel, by the month they were taken, and a photo on the whole screen.
//!
//! What it knows of a folder is in [`Gallery`], one for each panel. The
//! files below the folder and what each photo says of itself are read on
//! threads; until they answer, the date of the file is used. The whole
//! screen is the preview of the space bar (`ui_media_preview.rs`) in
//! another dress: the same requests, zoom and keys.

use super::*;
use luna_media::gallery::{self as gal, Facts, Row};
use std::sync::atomic::{AtomicUsize, Ordering};

/// GAL-06: how tall the rows are meant to be, the steps of Ctrl++.
pub(in crate::app) const HEIGHTS: [f32; 5] = [110.0, 160.0, 220.0, 300.0, 420.0];
/// GAL-05: between photos.
const GAP: f32 = 4.0;
/// GAL-05: at the sides.
const MARGIN: f32 = 6.0;
/// GAL-04: the dates are waited for this long before the photos show…
const PATIENCE: Duration = Duration::from_millis(1500);
/// …and after that the rows are made again this often while they come.
const EVERY: Duration = Duration::from_millis(700);
/// GAL-12: what is over the photo goes after this long without the mouse.
const IDLE: f64 = 2.5;

/// What has been read, and for what.
#[derive(Clone, PartialEq, Eq, Debug)]
struct Of {
    path: PathBuf,
    subfolders: bool,
    hidden: bool,
    generation: u64,
}

/// The gallery of one panel.
#[derive(Default)]
pub(in crate::app) struct Gallery {
    of: Option<Of>,
    scan: Option<Scan>,
    /// GAL-03: the photos of the folder and those below; `None` without
    /// subfolders, where the panel's own listing is used.
    found: Option<gal::Found>,
    /// By path, with the date of the file they were read from.
    facts: HashMap<PathBuf, (i64, Facts)>,
    /// Beside `App::shown`: the shape of each, and whether its date is the file's.
    aspects: Vec<f32>,
    guessed: Vec<bool>,
    titles: Vec<String>,
    /// The rows as last drawn, for the keys (GAL-07).
    rows: Vec<Row>,
    /// What was selected when the gallery came, until it is laid out.
    keep: Vec<PathBuf>,
    /// Shapes told by a thumbnail, for what has no header read here.
    learned: RefCell<Vec<(PathBuf, f32)>>,
}

/// The threads that read. Dropping it calls them off.
struct Scan {
    cancel: Cancel,
    rx: Receiver<Told>,
    since: Instant,
    /// When the rows were last made again.
    made: Instant,
    /// Photos seen so far while the folders are walked.
    seen: usize,
    walking: bool,
    changed: bool,
}

impl Drop for Scan {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

enum Told {
    Seen(usize),
    Found(gal::Found),
    Facts(PathBuf, i64, Facts),
}

/// GAL-10 to 14: the photo on the whole screen, over the preview's state.
pub(super) struct Full {
    /// GAL-13: the slideshow runs, and when the next one is due (once the
    /// one shown is there to be seen).
    playing: bool,
    due: Option<Instant>,
    /// GAL-14: the panel of details, and what was read for which file.
    details: bool,
    sections: Option<(PathBuf, Option<Vec<luna_media::Section>>)>,
    /// The window had the whole screen before.
    was: bool,
    /// GAL-12: when the mouse last moved, in the window's time.
    moved: f64,
}

/// What the buttons and keys of the whole screen ask for.
pub(in crate::app) enum Do {
    /// GAL-10: the current photo on the whole screen.
    Open,
    Play,
    Details,
}

/// GAL-04: reads the facts of `files` with a few threads, the newest first.
fn read_facts(mut files: Vec<(PathBuf, i64, String)>, programs: Programs, tx: Sender<Told>, cancel: Cancel, ctx: egui::Context) {
    files.sort_by_key(|f| std::cmp::Reverse(f.1));
    let (files, next) = (Arc::new(files), Arc::new(AtomicUsize::new(0)));
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get() / 2).clamp(1, 4);
    for _ in 0..threads {
        let (files, next, tx, cancel, ctx) = (files.clone(), next.clone(), tx.clone(), cancel.clone(), ctx.clone());
        std::thread::spawn(move || {
            luna_platform::set_thread_niceness(thumb::NICE);
            while let Some((path, mtime, mime)) = files.get(next.fetch_add(1, Ordering::Relaxed)) {
                if cancel.cancelled() {
                    return;
                }
                let facts = if mime.starts_with("video/") {
                    gal::video_facts(programs.probe(path, &cancel).as_ref(), *mtime)
                } else {
                    gal::photo_facts(path, *mtime)
                };
                if tx.send(Told::Facts(path.clone(), *mtime, facts)).is_err() {
                    return;
                }
            }
            drop(tx); // the last to go ends the reading
            ctx.request_repaint();
        });
    }
}

impl App {
    fn gallery_height(&self) -> usize {
        luna_core::setkeys::int(&self.settings, "gallery/rowHeight") as usize
    }

    /// PAN-31: Ctrl++ and Ctrl+- in the gallery.
    pub(in crate::app) fn ui_media_gallery_zoom(&mut self, step: i64) {
        let to = (self.gallery_height() as i64 + step).clamp(0, HEIGHTS.len() as i64 - 1);
        self.settings.set("gallery/rowHeight", to);
        self.scroll_to_current = true;
    }

    /// GAL-03: subfolders can be looked into: a real folder, not a virtual
    /// place, root's or a server's.
    fn gallery_can_walk(&self) -> bool {
        self.path.is_absolute() && !self.ui_remote_is_remote(&self.path) && !self.in_trash()
    }

    /// GAL-03: at the start of each frame, for each panel: starts what is
    /// to be read and takes what the threads told.
    pub(super) fn gallery_poll(&mut self, ctx: &egui::Context) {
        if self.view != View::Gallery {
            if self.gallery.of.is_some() {
                self.gallery = Gallery::default();
            }
            return;
        }
        let wanted = Of {
            path: self.path.clone(),
            subfolders: luna_core::setkeys::flag(&self.settings, "gallery/subfolders") && self.gallery_can_walk(),
            hidden: self.filter.show_hidden,
            generation: self.generation,
        };
        let same_place = |of: &Of| (&of.path, of.subfolders, of.hidden) == (&wanted.path, wanted.subfolders, wanted.hidden);
        if self.gallery.of.as_ref().is_some_and(|of| !same_place(of)) {
            // Another folder: nothing of the one before is of use, but the
            // facts are when only the subfolders came or went.
            let facts = std::mem::take(&mut self.gallery.facts);
            self.gallery = Gallery::default();
            self.gallery.facts = facts;
            self.arrange();
        }
        // The same folder listed again waits for the reading in hand to end:
        // one that never stops changing would never be read whole.
        if !self.loading && self.gallery.of.as_ref() != Some(&wanted) && self.gallery.scan.is_none() {
            self.gallery_start(ctx, wanted);
        }
        self.gallery_take(ctx);
    }

    fn gallery_start(&mut self, ctx: &egui::Context, of: Of) {
        let cancel = Cancel::new();
        let (tx, rx) = channel();
        let programs = self.programs();
        // GAL-04: a server's photos are not opened to read their dates.
        let read = !self.ui_remote_is_remote(&self.path);
        let known: HashMap<PathBuf, i64> = self.gallery.facts.iter().map(|(p, (m, _))| (p.clone(), *m)).collect();
        let to_read = move |entries: &[Entry]| -> Vec<(PathBuf, i64, String)> {
            entries
                .iter()
                .filter(|e| read && !e.is_dir && !e.broken && known.get(&e.path) != Some(&e.mtime))
                .map(|e| (e.path.clone(), e.mtime, mime_of(e)))
                .filter(|(_, _, mime)| gal::is_shown(mime))
                .collect()
        };
        if of.subfolders {
            let (root, hidden) = (of.path.clone(), of.hidden);
            let skip = luna_platform::run::search_skips(&root);
            let (cancel, ctx) = (cancel.clone(), ctx.clone());
            std::thread::spawn(move || {
                let mut tell = |n| {
                    let _ = tx.send(Told::Seen(n));
                    ctx.request_repaint();
                };
                let Some(found) = gal::walk(&root, hidden, &skip, &mime_of, &cancel, &mut tell) else {
                    return;
                };
                let files = to_read(&found.entries);
                if tx.send(Told::Found(found)).is_ok() {
                    read_facts(files, programs, tx, cancel, ctx);
                }
            });
        } else {
            read_facts(to_read(&self.listed), programs, tx, cancel.clone(), ctx.clone());
        }
        self.gallery.scan = Some(Scan {
            cancel,
            rx,
            since: Instant::now(),
            made: Instant::now(),
            seen: 0,
            walking: of.subfolders,
            changed: false,
        });
        self.gallery.of = Some(of);
    }

    fn gallery_take(&mut self, ctx: &egui::Context) {
        let mut arrange = false;
        let learned = std::mem::take(&mut *self.gallery.learned.borrow_mut());
        for (path, aspect) in learned {
            if let Some((_, facts)) = self.gallery.facts.get_mut(&path) {
                facts.aspect = Some(aspect);
                arrange = true;
            }
        }
        if let Some(mut scan) = self.gallery.scan.take() {
            let over = loop {
                match scan.rx.try_recv() {
                    Ok(Told::Seen(n)) => scan.seen = n,
                    Ok(Told::Found(found)) => {
                        (scan.walking, scan.changed) = (false, true);
                        self.gallery.found = Some(found);
                        self.watch_subs();
                    }
                    Ok(Told::Facts(path, mtime, facts)) => {
                        self.gallery.facts.insert(path, (mtime, facts));
                        scan.changed = true;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => break false,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => break true,
                }
            };
            if over {
                arrange = true;
            } else {
                if scan.changed && scan.since.elapsed() > PATIENCE && scan.made.elapsed() > EVERY {
                    (scan.changed, scan.made) = (false, Instant::now());
                    arrange = true;
                }
                ctx.request_repaint_after(Duration::from_millis(200));
                self.gallery.scan = Some(scan);
            }
        }
        if arrange {
            self.arrange();
            if !self.shown.is_empty() && !self.gallery.keep.is_empty() {
                let keep = std::mem::take(&mut self.gallery.keep);
                self.scroll_to_current |= self.selection.only_these(&self.shown, &keep);
            }
        }
    }

    /// The first reading of this folder has nothing to show yet (GAL-04).
    fn gallery_waits(&self) -> bool {
        let g = &self.gallery;
        match &g.scan {
            _ if self.view != View::Gallery || !g.aspects.is_empty() => false,
            Some(s) => s.walking || s.since.elapsed() <= PATIENCE,
            None => g.of.is_none(),
        }
    }

    /// `arrange`: what is below the folder too, instead of its listing.
    pub(in crate::app) fn ui_media_gallery_source(&self) -> Option<&[Entry]> {
        if self.view != View::Gallery {
            return None;
        }
        self.gallery.found.as_ref().map(|f| f.entries.as_slice())
    }

    /// `lay_out`: photos and videos only (GAL-02), the newest first, the
    /// month of each in `levels` (GAL-04).
    pub(in crate::app) fn ui_media_gallery_lay_out(&mut self, top: Vec<Entry>) -> (Vec<Entry>, Vec<u16>) {
        let mut photos: Vec<(Entry, Facts)> = Vec::new();
        // While the first reading waits for the dates, nothing is placed
        // where it would not stay.
        let reading = |s: &Scan| s.walking || s.since.elapsed() <= PATIENCE;
        let waits = self.gallery.aspects.is_empty() && self.gallery.scan.as_ref().map_or(self.gallery.of.is_none(), reading);
        if waits && !self.selection.is_empty() {
            self.gallery.keep = self.selection.paths().cloned().collect();
        }
        if !waits {
            for e in top {
                if e.is_dir || !gal::is_shown(&mime_of(&e)) {
                    continue;
                }
                let facts = match self.gallery.facts.get(&e.path) {
                    Some((mtime, facts)) if *mtime == e.mtime => *facts,
                    _ => Facts::unread(e.mtime),
                };
                photos.push((e, facts));
            }
        }
        photos.sort_by(|(a, fa), (b, fb)| fb.taken.cmp(&fa.taken).then_with(|| a.path.cmp(&b.path)));
        let g = &mut self.gallery;
        g.aspects = photos.iter().map(|(_, f)| f.aspect.unwrap_or(gal::ASPECT)).collect();
        g.guessed = photos.iter().map(|(_, f)| f.guessed).collect();
        g.titles.clear();
        g.rows.clear();
        let mut levels = Vec::with_capacity(photos.len());
        for (_, f) in &photos {
            let title = gal::month(f.taken, self.lang);
            if g.titles.last() != Some(&title) {
                g.titles.push(title);
            }
            levels.push((g.titles.len() - 1).min(u16::MAX as usize) as u16);
        }
        (photos.into_iter().map(|(e, _)| e).collect(), levels)
    }

    /// The folders below that are looked after for changes: those with the
    /// gallery's photos, the nearest first; the system allows only so many.
    pub(in crate::app) fn ui_media_gallery_folders(&self) -> &[PathBuf] {
        let folders = self.gallery.found.as_ref().map_or(&[][..], |f| f.folders.as_slice());
        &folders[..folders.len().min(500)]
    }

    /// The middle of the view when there is nothing in it.
    pub(in crate::app) fn ui_media_gallery_message(&self) -> Option<String> {
        if self.view != View::Gallery || !self.shown.is_empty() {
            return None;
        }
        if self.gallery_waits() {
            let seen = self.gallery.scan.as_ref().map_or(0, |s| s.seen);
            let text = self.t("Buscando fotos…");
            return Some(if seen > 0 { format!("{text} {seen}") } else { text.to_string() });
        }
        if self.filter.has_text() || self.search.results.is_some() {
            return None;
        }
        Some(
            self.t(if self.gallery.found.is_some() {
                "No hay fotos ni vídeos en esta carpeta ni en sus subcarpetas."
            } else {
                "No hay fotos ni vídeos en esta carpeta."
            })
            .to_string(),
        )
    }

    /// GAL-02, GAL-03: over the photos: how many there are and what is
    /// left out, and the switch of the subfolders.
    pub(in crate::app) fn ui_media_gallery_bar(&mut self, ui: &mut egui::Ui) {
        if self.view != View::Gallery {
            return;
        }
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
        let t = self.theme.clone();
        let mut left = rect.left() + 10.0;
        if self.gallery_can_walk() {
            let place = Rect::from_min_max(pos2(left, rect.top()), pos2(rect.right() - 6.0, rect.bottom()));
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(place).layout(egui::Layout::left_to_right(Align::Center)));
            self.dialog_style(&mut child);
            let mut on = luna_core::setkeys::flag(&self.settings, "gallery/subfolders");
            let label = RichText::new(self.t("Incluir subcarpetas")).size(self.ui_text()).color(c(t.fg));
            let check = child
                .checkbox(&mut on, label)
                .on_hover_text(self.t("También las fotos de las carpetas de dentro"));
            if check.changed() {
                self.settings.set("gallery/subfolders", on);
                self.save_settings();
            }
            left = check.rect.right() + 16.0;
        }
        let text = self.gallery_line();
        let room = Rect::from_min_max(pos2(left, rect.top()), pos2(rect.right() - 10.0, rect.bottom()));
        self.text_in(ui.painter(), room, true, &text, self.ui_text(), c(t.fg_dim), PLAIN);
        ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, c(t.muted)));
    }

    /// GAL-02: «214 fotos y vídeos  ·  12 archivos de otro tipo no se muestran».
    pub(super) fn gallery_line(&self) -> String {
        let g = &self.gallery;
        if self.gallery_waits() {
            return String::new();
        }
        let count = |n: usize, one: &'static str, many: &'static str| self.t(if n == 1 { one } else { many }).replace("%1", &n.to_string());
        let mut parts = vec![count(self.shown.len(), "%1 foto o vídeo", "%1 fotos y vídeos")];
        let others = match &g.found {
            Some(f) => f.others,
            None => self
                .listed
                .iter()
                .filter(|e| !e.is_dir && (self.filter.show_hidden || !e.hidden) && !gal::is_shown(&mime_of(e)))
                .count(),
        };
        if others > 0 {
            parts.push(count(
                others,
                "%1 archivo de otro tipo no se muestra",
                "%1 archivos de otro tipo no se muestran",
            ));
        }
        if let Some(f) = &g.found {
            if f.unread > 0 {
                parts.push(count(f.unread, "%1 carpeta no se pudo leer", "%1 carpetas no se pudieron leer"));
            }
            if f.more {
                parts.push(self.t("hay más: solo se muestran las primeras").to_string());
            }
        }
        if g.scan.is_some() {
            parts.push(self.t("leyendo fechas…").to_string());
        }
        parts.join("  ·  ")
    }

    /// GAL-07: ↑ ↓ to the photo of the next row nearest across, and a
    /// window's height with the page keys. ← → are the window's own.
    pub(in crate::app) fn ui_media_gallery_keys(&mut self, ctx: &egui::Context) -> bool {
        if self.view != View::Gallery || self.shown.is_empty() || self.gallery.rows.is_empty() {
            return false;
        }
        let page = self.page_rows.max(1) as i64;
        let pressed = ctx.input_mut(|i| {
            let extend = i.modifiers.shift;
            [(Key::ArrowDown, 1), (Key::ArrowUp, -1), (Key::PageDown, page), (Key::PageUp, -page)]
                .into_iter()
                .find_map(|(key, by)| i.consume_key(egui::Modifiers::NONE, key).then_some((by, extend)))
        });
        let Some((by, extend)) = pressed else { return false };
        let at = self.selection.current().and_then(|c| self.shown.iter().position(|e| e.path == c));
        let step = match at {
            None => i64::MIN, // to the first
            Some(at) => match gal::beside(&self.gallery.rows, &self.gallery.aspects, GAP, at, by) {
                Some(to) => to as i64 - at as i64,
                None => return false,
            },
        };
        self.selection.step(&self.shown, step, extend);
        self.scroll_to_current = true;
        true
    }

    /// GAL-05 to 09: the view.
    pub(in crate::app) fn ui_media_gallery_view(&mut self, ui: &mut egui::Ui) {
        let t = self.theme.clone();
        let target = HEIGHTS[self.gallery_height()];
        let head_h = (self.ui_text() * 2.6).round();
        // The bar of the scroll area does not cover the photos.
        let width = (ui.available_width() - 2.0 * MARGIN - 8.0).max(80.0);
        let shown = std::mem::take(&mut self.shown);
        let levels = std::mem::take(&mut self.levels);
        let aspects = std::mem::take(&mut self.gallery.aspects);
        let count = shown.len().min(aspects.len()).min(levels.len());
        // Every row and where it starts; a heading before each month.
        let (mut rows, mut ys, mut heads) = (Vec::new(), Vec::new(), Vec::new());
        let (mut start, mut y) = (0, 0.0_f32);
        while start < count {
            let end = (start..count).find(|&i| levels[i] != levels[start]).unwrap_or(count);
            heads.push((start, end - start, y));
            y += head_h;
            for row in gal::rows(start, &aspects[start..end], width, target, GAP) {
                ys.push(y);
                y += row.height + GAP;
                rows.push(row);
            }
            y += 10.0;
            start = end;
        }
        self.per_row = 1;
        self.across = 1;
        self.page_rows = ((ui.available_height() / target) as usize).max(1);
        let current = self
            .selection
            .current()
            .and_then(|c| shown.iter().position(|e| e.path == c))
            .filter(|i| *i < count);
        let back = self.ui_search_scroll_back();
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        let scrolled = egui::ScrollArea::vertical()
            .id_salt("galeria")
            .auto_shrink([false, false])
            .restored(back)
            .show_viewport(ui, |ui, viewport| {
                ui.set_min_size(vec2(ui.available_width(), y));
                let origin = ui.min_rect().min + vec2(MARGIN, 0.0);
                let place = |r: usize, k: usize| {
                    let (x, w) = gal::cells(&rows[r], &aspects, GAP)[k];
                    Rect::from_min_size(origin + vec2(x, ys[r]), vec2(w, rows[r].height))
                };
                if let (true, Some(at)) = (self.scroll_to_current, current) {
                    let r = rows.partition_point(|r| r.end <= at);
                    let mut rect = place(r, at - rows[r].start);
                    if r == 0 || levels[rows[r].start] != levels[rows[r - 1].start] {
                        rect.min.y -= head_h; // with its month
                    }
                    ui.scroll_to_rect(rect, None);
                    self.scroll_to_current = false;
                }
                if let Some(band) = self.band_rect(ui, origin.y) {
                    let hits: Vec<usize> = (0..rows.len())
                        .filter(|&r| {
                            band.y_range()
                                .intersects(egui::Rangef::new(origin.y + ys[r], origin.y + ys[r] + rows[r].height))
                        })
                        .flat_map(|r| (rows[r].start..rows[r].end).map(move |i| (r, i)))
                        .filter(|&(r, i)| band.intersects(place(r, i - rows[r].start)))
                        .map(|(_, i)| i)
                        .collect();
                    let kept = self.band.as_ref().map(|b| b.kept.clone()).unwrap_or_default();
                    self.selection.band(&shown, &kept, hits.into_iter());
                }
                let seen = viewport.y_range();
                for &(start, n, top) in &heads {
                    if top > seen.max || top + head_h < seen.min {
                        continue;
                    }
                    let title = self.gallery.titles.get(levels[start] as usize).cloned().unwrap_or_default();
                    let head = Rect::from_min_size(origin + vec2(0.0, top), vec2(width, head_h));
                    let resp = ui.interact(head, ui.scope_id().with(("mes", start)), Sense::hover());
                    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &title));
                    let p = ui.painter();
                    let name = self.text(
                        p,
                        pos2(head.left() + 2.0, head.bottom() - 6.0),
                        Align2::LEFT_BOTTOM,
                        &title,
                        self.scaled(15.0),
                        c(t.fg),
                        BOLD,
                    );
                    let at = pos2(name.right() + 10.0, name.bottom() - 1.0);
                    self.text(p, at, Align2::LEFT_BOTTOM, &n.to_string(), self.ui_text(), c(t.fg_dim), PLAIN);
                }
                for (r, row) in rows.iter().enumerate() {
                    if ys[r] > seen.max || ys[r] + row.height < seen.min {
                        continue;
                    }
                    for (k, e) in shown[row.start..row.end].iter().enumerate() {
                        self.gallery_cell(ui, place(r, k), row.start + k, e, &shown);
                    }
                }
            });
        self.ui_search_scrolled(scrolled.state.clamped_offset().y);
        self.shown = shown;
        self.levels = levels;
        self.gallery.aspects = aspects;
        self.gallery.rows = rows;
    }

    /// One photo: the picture whole, a plate on a video, a «?» where the
    /// date is not the photo's (GAL-04, GAL-06, GAL-08).
    fn gallery_cell(&mut self, ui: &mut egui::Ui, rect: Rect, i: usize, e: &Entry, shown: &[Entry]) {
        let t = self.theme.clone();
        let resp = ui.interact(rect, ui.scope_id().with(("foto", &e.path)), Sense::click_and_drag());
        let p = ui.painter_at(rect.expand(1.0));
        let video = mime_of(e).starts_with("video/");
        if !self.gallery_picture(&p, rect, e, video) {
            p.rect_filled(rect, 2.0, alpha(t.fg, 16));
            let side = (rect.height() * 0.4).min(rect.width() * 0.5).min(64.0);
            let icon = Rect::from_center_size(rect.center() - vec2(0.0, 8.0), vec2(side, side));
            lineicons::paint(&p, icon, if video { "videos" } else { "image" }, c(t.fg_dim));
            let name = self.elide_middle(&p, &e.display_name(), rect.width() - 8.0, self.ui_text(), PLAIN);
            self.text(
                &p,
                pos2(rect.center().x, icon.bottom() + 6.0),
                Align2::CENTER_TOP,
                &name,
                self.ui_text(),
                c(t.fg_dim),
                PLAIN,
            );
        }
        self.ui_look_unreadable(&p, rect, e);
        let plate = Color32::from_black_alpha(150);
        if video {
            let mark = Rect::from_min_size(rect.left_bottom() + vec2(7.0, -29.0), vec2(22.0, 22.0));
            p.circle_filled(mark.center(), 11.0, plate);
            lineicons::paint(&p, mark.shrink(4.0), "play", Color32::WHITE);
        }
        let guessed = self.gallery.guessed.get(i).copied().unwrap_or(false);
        if guessed {
            let mark = rect.right_top() + vec2(-13.0, 13.0);
            p.circle_filled(mark, 8.0, plate);
            self.text(&p, mark, Align2::CENTER_CENTER, "?", 11.0, Color32::WHITE, BOLD);
        }
        if self.selection.contains(&e.path) {
            p.rect_filled(rect, 0.0, alpha(t.accent, 50));
            p.rect_stroke(rect, 2.0, Stroke::new(3.0, c(t.accent)), egui::StrokeKind::Inside);
        } else if resp.hovered() {
            p.rect_stroke(rect, 2.0, Stroke::new(2.0, alpha(t.accent, 150)), egui::StrokeKind::Inside);
        }
        self.current_mark(&p, rect, e);
        self.ui_places_dot(&p, rect.shrink(6.0), e); // TAG-07
        self.ui_sync_mark(&p, rect.shrink(6.0), e); // SYN-10
        self.ui_drive_mark(&p, rect.shrink(6.0), e); // TDV-13
        if self.renaming.as_ref().is_some_and(|r| r.path == e.path) {
            let h = self.ui_text() + 12.0;
            let field = Rect::from_min_max(pos2(rect.left(), rect.bottom() - h), rect.right_bottom());
            self.rename_field(ui, field, true);
            return;
        }
        let mut tip = self.tip(e);
        if guessed {
            tip = format!("{tip}\n{}", self.t("No dice cuándo se hizo: se usa la fecha del archivo."));
        }
        let resp = resp.on_hover_text(tip);
        self.item_clicks(&resp, e, shown);
    }

    /// GAL-06: the thumbnail, and one of twice the size where it would be
    /// blurred. `false`: there is none yet, or there will not be.
    fn gallery_picture(&self, p: &Painter, rect: Rect, e: &Entry, video: bool) -> bool {
        let paint = |p: &Painter, rect: Rect, tex: &egui::TextureHandle| {
            paint_texture(p, rect, tex);
            // GAL-05: a phone's video lies on its side, a HEIC has no
            // header read here: the picture tells the shape.
            let known = self.gallery.facts.get(&e.path).map(|(_, f)| f.aspect);
            let [w, h] = tex.resolution();
            let is = w.max(1) as f32 / h.max(1) as f32;
            let off = |a: f32| (a / is).max(is / a) > 1.05;
            if known.is_some_and(|a| a.is_none() || (video && a.is_some_and(off))) {
                self.gallery.learned.borrow_mut().push((e.path.clone(), is));
                p.ctx().request_repaint();
            }
        };
        let small = |p: &Painter| self.ui_media_icon_with(p, rect, e, &paint);
        if video || rect.width().max(rect.height()) * p.ctx().pixels_per_point() <= luna_media::cache::SIZE as f32 {
            return small(p);
        }
        let mime = mime_of(e);
        let o = self.ui_media.options;
        let may = thumb::may_ask(e.is_dir || e.broken, self.ui_remote_is_remote(&e.path), self.ui_look_readable(e), &o);
        let Some(folders) = self.media_folders().filter(|_| may && thumb::can_thumb(&mime, e.size.unwrap_or(0), &o)) else {
            return small(p);
        };
        let key = format!("{}|512", thumb::key(&e.path, e.mtime));
        {
            let mut thumbs = self.ui_media.thumbs.borrow_mut();
            if let Some(tex) = thumbs.pictures.get(&key) {
                paint(p, rect, tex);
                return true;
            }
            if !thumbs.failed.contains(&key) {
                let req = Req {
                    key,
                    path: e.path.clone(),
                    mime,
                    peek: false,
                    sharp: true,
                };
                thumbs.ask(p.ctx(), &folders, self.programs(), req);
                // The small one meanwhile, if some view made it.
                return match thumbs.pictures.get(&thumb::key(&e.path, e.mtime)) {
                    Some(tex) => {
                        paint(p, rect, tex);
                        true
                    }
                    None => false,
                };
            }
        }
        small(p)
    }

    // ---- the whole screen (GAL-10 to 14) ----

    /// GAL-10: Intro or a double click in the gallery on a photo, and not
    /// on a video, which its player opens. Says whether it was one.
    pub(in crate::app) fn ui_media_gallery_opens(&mut self, e: &Entry) -> bool {
        if self.view != View::Gallery || e.is_dir || !mime_of(e).starts_with("image/") || self.ui_chooser.dialog.is_some() {
            return false;
        }
        self.selection.only(&e.path);
        self.acts.push(super::super::Act::UiMedia(Act::Full(Do::Open)));
        true
    }

    pub(super) fn full_act(&mut self, ctx: &egui::Context, what: Do) {
        match what {
            Do::Open => {
                self.open_preview(ctx);
                if self.ui_media.preview.is_some() {
                    let was = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(true));
                    self.ui_media.full = Some(Full {
                        was,
                        playing: false,
                        due: None,
                        details: luna_core::setkeys::flag(&self.settings, "gallery/details"),
                        sections: None,
                        moved: ctx.input(|i| i.time),
                    });
                }
            }
            Do::Play => {
                if let Some(f) = &mut self.ui_media.full {
                    (f.playing, f.due) = (!f.playing, None);
                }
            }
            Do::Details => {
                if let Some(f) = &mut self.ui_media.full {
                    f.details = !f.details;
                    self.settings.set("gallery/details", f.details);
                    self.save_settings();
                }
            }
        }
    }

    /// GAL-10: the window as it was.
    pub(super) fn full_over_with(&mut self, ctx: &egui::Context) {
        if self.ui_media.full.take().is_some_and(|f| !f.was) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
        }
    }

    /// GAL-11: with a photo on the whole screen every key is its own: a
    /// letter does not filter the folder under it, nor Supr delete there.
    pub(in crate::app) fn ui_media_full_keys(&mut self, ctx: &egui::Context) -> bool {
        if self.ui_media.full.is_none() {
            return false;
        }
        ctx.memory_mut(|m| m.stop_text_input());
        self.preview_keys(ctx);
        true
    }

    /// GAL-11: the keys that are not those of the preview: Space plays and
    /// stops, I shows the details, F11 leaves.
    pub(super) fn full_keys(&mut self, ctx: &egui::Context) {
        if self.ui_media.full.is_none() {
            return;
        }
        let pressed = |k: Key| ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, k));
        let mut ask = |act: Act| self.acts.push(super::super::Act::UiMedia(act));
        if pressed(Key::Space) {
            ask(Act::Full(Do::Play));
        } else if pressed(Key::I) {
            ask(Act::Full(Do::Details));
        } else if pressed(Key::F11) {
            ask(Act::Close);
        }
    }

    /// GAL-13: the next one when its time is up; after the last, the first.
    fn full_slides(&mut self, ctx: &egui::Context, shown: &Path, there: bool) {
        let seconds = luna_core::setkeys::int(&self.settings, "gallery/slideSeconds") as u64;
        let Some(f) = self.ui_media.full.as_mut().filter(|f| f.playing) else { return };
        if !there {
            f.due = None; // its time starts when it can be seen
            return;
        }
        let now = Instant::now();
        let due = *f.due.get_or_insert(now + Duration::from_secs(seconds));
        if now < due {
            ctx.request_repaint_after(due - now);
            return;
        }
        f.due = None;
        let at = self.shown.iter().position(|e| e.path == shown);
        let last = at.is_some_and(|at| at + 1 == self.shown.len());
        let by = if last { -(self.shown.len() as i64 - 1) } else { 1 };
        self.acts.push(super::super::Act::UiMedia(Act::Step(by)));
    }

    /// GAL-14: asks for the details of the photo shown, once.
    fn full_ask_details(&mut self, ctx: &egui::Context, e: &Entry) {
        let (programs, lang, tx) = (self.programs(), self.lang, self.ui_media.tx.clone());
        let Some(f) = self.ui_media.full.as_mut().filter(|f| f.details) else { return };
        if f.sections.as_ref().is_some_and(|(p, _)| *p == e.path) {
            return;
        }
        f.sections = Some((e.path.clone(), None));
        let (path, mime, ctx) = (e.path.clone(), mime_of(e), ctx.clone());
        std::thread::spawn(move || {
            let cancel = Cancel::new();
            let sections = if mime.starts_with("image/") || programs.real {
                meta::sections(&path, &mime, lang, &cancel)
            } else {
                Vec::new()
            };
            if tx.send(Msg::Details { path, sections }).is_ok() {
                ctx.request_repaint();
            }
        });
    }

    pub(super) fn full_got_details(&mut self, path: PathBuf, sections: Vec<luna_media::Section>) {
        if let Some(slot) = self.ui_media.full.as_mut().and_then(|f| f.sections.as_mut()).filter(|s| s.0 == path) {
            slot.1 = Some(sections);
        }
    }

    /// GAL-10, GAL-12: the photo on black, and over it, while the mouse
    /// moves, its name, its place among the rest and the buttons.
    pub(super) fn full_ui(&mut self, ui: &mut egui::Ui, win: egui::Vec2) {
        let Some(mut p) = self.ui_media.preview.take() else { return };
        p.win = win;
        let ctx = ui.ctx().clone();
        let (all, _) = ui.allocate_exact_size(win, Sense::click_and_drag());
        ui.painter().rect_filled(all, 0.0, Color32::BLACK);
        self.full_ask_details(&ctx, &p.entry);
        let details = self.ui_media.full.as_ref().is_some_and(|f| f.details);
        let side = if details { (win.x * 0.4).min(self.scaled(330.0)) } else { 0.0 };
        let room = Rect::from_min_max(all.min, pos2(all.right() - side, all.bottom()));
        let there = p.picture.is_some();
        let mut child = ui.new_child(egui::UiBuilder::new().id_salt("foto-entera").max_rect(room));
        if there {
            self.preview_content(&mut child, &mut p, true);
        } else {
            // What the gallery showed, until the photo is read.
            let key = thumb::key(&p.entry.path, p.entry.mtime);
            let mut thumbs = self.ui_media.thumbs.borrow_mut();
            let sharp = format!("{key}|512");
            let known = if thumbs.pictures.get(&sharp).is_some() { sharp } else { key };
            if let Some(tex) = thumbs.pictures.get(&known) {
                paint_texture(&child.painter_at(room), room, tex);
            } else if !p.message.is_empty() {
                let at = room.center();
                self.text(child.painter(), at, Align2::CENTER_CENTER, &p.message, self.ui_text(), Color32::GRAY, PLAIN);
            }
        }
        // A picture that cannot be read does not stop the slideshow.
        self.full_slides(&ctx, &p.entry.path, there || !p.message.is_empty());
        let (now, delta) = ctx.input(|i| (i.time, i.pointer.delta()));
        let mut awake = false;
        if let Some(f) = &mut self.ui_media.full {
            if delta != egui::Vec2::ZERO {
                f.moved = now;
            }
            awake = now - f.moved < IDLE;
        }
        if awake {
            ctx.request_repaint_after(Duration::from_millis(300));
            self.full_over(ui, room, &p.entry);
        } else {
            ctx.set_cursor_icon(egui::CursorIcon::None);
        }
        if details {
            self.full_details(ui, Rect::from_min_max(pos2(room.right(), all.top()), all.max), &p.entry);
        }
        self.ui_media.preview = Some(p);
    }

    /// GAL-12.
    fn full_over(&mut self, ui: &mut egui::Ui, room: Rect, e: &Entry) {
        let plate = Color32::from_black_alpha(170);
        let playing = self.ui_media.full.as_ref().is_some_and(|f| f.playing);
        let at = self.shown.iter().position(|s| s.path == e.path).map_or(0, |i| i + 1);
        let top = Rect::from_min_size(room.min, vec2(room.width(), 44.0));
        ui.painter().rect_filled(top, 0.0, plate);
        let buttons: [(&str, &'static str, Act); 5] = [
            ("back", "Anterior (←)", Act::Step(-1)),
            (
                if playing { "pause" } else { "play" },
                if playing {
                    "Parar la presentación (Espacio)"
                } else {
                    "Presentación (Espacio)"
                },
                Act::Full(Do::Play),
            ),
            ("forward", "Siguiente (→)", Act::Step(1)),
            ("info", "Detalles (I)", Act::Full(Do::Details)),
            ("close", "Cerrar (Esc)", Act::Close),
        ];
        let mut x = top.right() - 8.0 - 38.0 * buttons.len() as f32;
        let text = Rect::from_min_max(top.min + vec2(16.0, 0.0), pos2(x - 10.0, top.bottom()));
        for (icon, tip, act) in buttons {
            let rect = Rect::from_min_size(pos2(x, top.top() + 6.0), vec2(34.0, 32.0));
            let resp = ui.interact(rect, ui.scope_id().with(("foto-boton", tip)), Sense::click());
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, self.t(tip)));
            if resp.hovered() {
                ui.painter().rect_filled(rect, 4.0, Color32::from_white_alpha(40));
            }
            lineicons::paint(ui.painter(), rect.shrink2(vec2(8.0, 7.0)), icon, Color32::WHITE);
            if resp.on_hover_text(self.t(tip)).clicked() {
                self.acts.push(super::super::Act::UiMedia(act));
            }
            x += 38.0;
        }
        let line = format!("{at} / {}   {}", self.shown.len(), e.display_name());
        let line = self.elide_middle(ui.painter(), &line, text.width(), self.ui_text(), PLAIN);
        self.text_in(ui.painter(), text, false, &line, self.ui_text(), Color32::WHITE, PLAIN);
    }

    /// GAL-14: what the camera wrote, and a button to the map: nothing is
    /// asked of the network until it is pressed.
    fn full_details(&mut self, ui: &mut egui::Ui, rect: Rect, e: &Entry) {
        let t = self.theme.clone();
        ui.painter().rect_filled(rect, 0.0, c(t.bg_dark));
        let mut child = ui.new_child(egui::UiBuilder::new().id_salt("foto-detalles").max_rect(rect.shrink(16.0)));
        self.dialog_style(&mut child);
        let sections = self.ui_media.full.as_ref().and_then(|f| f.sections.clone()).and_then(|s| s.1);
        let mut map = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(&mut child, |ui| {
            let text = |s: &str, size: f32, color| RichText::new(s).size(size).color(color);
            let bold = FontFamily::Name(fonts::BOLD.into());
            ui.add(egui::Label::new(text(&e.display_name(), self.scaled(15.0), c(t.fg)).family(bold.clone())).wrap());
            let mut line = vec![format::date(e.mtime, self.dates, self.lang)];
            line.extend(e.size.map(|s| format::size(s, self.size_iec, self.lang)));
            ui.add(egui::Label::new(text(&line.join("  ·  "), self.ui_text(), c(t.fg_dim))).wrap());
            let Some(sections) = sections else {
                ui.add_space(10.0);
                ui.label(text(meta::reading_text(self.lang), self.ui_text(), c(t.fg_dim)));
                return;
            };
            if sections.is_empty() {
                ui.add_space(10.0);
                ui.label(text(meta::nothing_text(self.lang), self.ui_text(), c(t.fg_dim)));
            }
            for s in &sections {
                ui.add_space(12.0);
                ui.label(text(&s.title, self.ui_text(), c(t.accent)).family(bold.clone()));
                for row in &s.rows {
                    ui.add(egui::Label::new(text(&row.label, self.scaled(11.0), c(t.fg_dim))));
                    ui.add(egui::Label::new(text(&row.value, self.ui_text(), c(t.fg))).wrap().selectable(true));
                    if let Some(link) = &row.link {
                        let button = ui.button(self.t("Abrir en el mapa"));
                        if button
                            .on_hover_text(self.t("Abre openstreetmap.org en el navegador con estas coordenadas"))
                            .clicked()
                        {
                            map = Some(link.clone());
                        }
                    }
                }
            }
        });
        if let Some(link) = map {
            self.md_open_link(link, &e.path);
        }
    }
}

#[cfg(test)]
impl App {
    pub(super) fn gallery_read(&self) -> bool {
        self.gallery.scan.is_none() && self.gallery.of.is_some()
    }

    pub(super) fn gallery_months(&self) -> &[String] {
        &self.gallery.titles
    }

    pub(super) fn gallery_guessed(&self) -> &[bool] {
        &self.gallery.guessed
    }

    pub(super) fn full(&self) -> Option<(bool, bool)> {
        self.ui_media.full.as_ref().map(|f| (f.playing, f.details))
    }
}
