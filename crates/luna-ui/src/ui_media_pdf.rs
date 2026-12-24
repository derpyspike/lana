//! PRV-80 to 87: a PDF in the Space window, whole: its pages one under
//! another at the width of the window, a strip of small pages on the left,
//! and Ctrl+F to find text in it. Only the pages in sight (and one on each
//! side) are drawn, by `pdftoppm` on threads, at most three at a time;
//! those far away are let go. It can be looked at closer, and its text
//! selected by words and copied.
//!
//! The pane (PRV-70) keeps showing the first page only.

use super::preview::{Load, Loaded, Preview};
use super::*;
use luna_media::pdf;
use luna_media::pdfdoc::{self, At, Hit, PageWords};

/// PRV-82: pages drawn at the same time, main and small together.
const AT_ONCE: usize = 3;
/// PRV-81: how wide the small pages are, in points, and their strip.
const THUMB: f32 = 72.0;
const STRIP: f32 = THUMB + 2.0 * pdfdoc::GAP + 10.0;

/// The document shown, while the preview is on it.
pub(super) struct Doc {
    pub(super) pdf: PathBuf,
    /// Each page's size in points, as seen.
    pub(super) sizes: Vec<(f32, f32)>,
    /// Pages drawn, and how many pixels wide.
    pub(super) pages: HashMap<u32, (egui::TextureHandle, u32)>,
    pub(super) thumbs: HashMap<u32, egui::TextureHandle>,
    /// Being drawn now: (page, small?) and the width asked.
    pub(super) asked: HashMap<(u32, bool), u32>,
    /// That could not be drawn: never asked again.
    pub(super) failed: HashSet<(u32, bool)>,
    /// PRV-81: the page in the middle of the view (from 1).
    pub(super) shown: u32,
    /// Where to go at the next frame: a page, and a height in it (points)
    /// for a hit; without one, the top of the page.
    pub(super) go_to: Option<(u32, Option<f32>)>,
    /// The strip follows the page shown when it changes.
    strip_on: u32,
    /// PRV-83: the words, once read (empty when it has none), and Ctrl+F.
    pub(super) words: Option<Vec<PageWords>>,
    words_asked: bool,
    pub(super) find: Option<Find>,
    /// PRV-85: 1 is as wide as the window.
    pub(super) zoom: f32,
    /// The width of the pages at the last frame, and how far it was
    /// scrolled.
    seen: Option<(f32, egui::Vec2)>,
    /// PRV-86: the ends of the text selected, as they were chosen.
    pub(super) selected: Option<(At, At)>,
    /// Ctrl+A before the words were read.
    select_all: bool,
    /// Where the drag began: page, and place in it in points.
    drag: Option<(u32, Pos2)>,
}

/// PRV-83: the bar of Ctrl+F.
#[derive(Default)]
pub(super) struct Find {
    pub(super) query: String,
    /// The query the hits are for.
    searched: String,
    pub(super) hits: Vec<Hit>,
    /// The hit in force.
    pub(super) at: usize,
    focus: bool,
}

impl Doc {
    pub(super) fn new(pdf: PathBuf, sizes: Vec<(f32, f32)>) -> Doc {
        Doc {
            pdf,
            sizes,
            pages: HashMap::new(),
            thumbs: HashMap::new(),
            asked: HashMap::new(),
            failed: HashSet::new(),
            shown: 1,
            go_to: None,
            strip_on: 0,
            words: None,
            words_asked: false,
            find: None,
            zoom: 1.0,
            seen: None,
            selected: None,
            select_all: false,
            drag: None,
        }
    }

    /// PRV-87: the text selected, if there is any.
    fn text(&self) -> Option<String> {
        let text = pdfdoc::selected_text(self.words.as_ref()?, self.selected?);
        (!text.is_empty()).then_some(text)
    }

    /// PRV-86: all of it, now or when the words are read.
    fn all(&mut self) {
        match &self.words {
            Some(words) => self.selected = pdfdoc::everything(words),
            None => self.select_all = true,
        }
    }

    /// PRV-86: what the pointer does to the text; `at` is where it is, as
    /// a page and a place in it.
    fn point(&mut self, response: &egui::Response, at: Option<(u32, Pos2)>, pressed: Option<(u32, Pos2)>, shift: bool) {
        if response.drag_started_by(egui::PointerButton::Primary) {
            self.drag = pressed;
        }
        let Some(words) = &self.words else { return };
        let near = |(page, p): (u32, Pos2)| pdfdoc::nearest(words, page, p.x, p.y);
        let under = |(page, p): (u32, Pos2)| pdfdoc::under(words, page, p.x, p.y);
        if response.dragged_by(egui::PointerButton::Primary) {
            let from = match self.selected {
                Some((from, _)) if shift => Some(from),
                _ => self.drag.and_then(near),
            };
            if let (Some(from), Some(to)) = (from, at.and_then(near)) {
                self.selected = Some((from, to));
            }
        } else if response.triple_clicked() {
            self.selected = at.and_then(under).map(|w| pdfdoc::line_of(words, w));
        } else if response.double_clicked() {
            self.selected = at.and_then(under).map(|w| (w, w));
        } else if response.clicked() {
            self.selected = match (self.selected, at.and_then(near)) {
                (Some((from, _)), Some(to)) if shift => Some((from, to)),
                _ => None,
            };
        }
    }

    /// A page drawn, or `None`: it could not be.
    pub(super) fn got(&mut self, page: u32, small: bool, pixels: u32, texture: Option<egui::TextureHandle>) {
        self.asked.remove(&(page, small));
        match (texture, small) {
            (Some(t), true) => {
                self.thumbs.insert(page, t);
            }
            (Some(t), false) => {
                self.pages.insert(page, (t, pixels));
            }
            (None, _) => {
                self.failed.insert((page, small));
            }
        }
    }

    /// PRV-83: the words arrived; the hits are worked out again.
    pub(super) fn got_words(&mut self, words: Vec<PageWords>) {
        self.words = Some(words);
        if std::mem::take(&mut self.select_all) {
            self.all();
        }
        if let Some(f) = &mut self.find {
            f.searched = String::from("\u{0}");
        }
    }

    /// PRV-83: Ctrl+F: the bar, with the keys in its box.
    pub(super) fn open_find(&mut self) {
        let f = self.find.get_or_insert_with(Find::default);
        f.focus = true;
    }

    /// PRV-83: to the next hit (or the one before), round at the ends.
    pub(super) fn next_hit(&mut self, forward: bool) {
        let Some(f) = &mut self.find else { return };
        if f.hits.is_empty() {
            return;
        }
        let n = f.hits.len();
        f.at = if forward { (f.at + 1) % n } else { (f.at + n - 1) % n };
        let hit = &f.hits[f.at];
        self.go_to = Some((hit.page, hit.boxes.first().map(|b| b[1])));
    }

    /// The hits worked out again when the query changed: the first one
    /// from the page shown on.
    fn search(&mut self) {
        let (Some(f), Some(words)) = (&mut self.find, &self.words) else { return };
        if f.query == f.searched {
            return;
        }
        f.searched = f.query.clone();
        f.hits = pdfdoc::find(words, &f.query);
        f.at = f.hits.iter().position(|h| h.page >= self.shown).unwrap_or(0);
        if let Some(hit) = f.hits.get(f.at) {
            self.go_to = Some((hit.page, hit.boxes.first().map(|b| b[1])));
        }
    }

    /// PRV-82: pages far from those in sight are let go.
    fn forget(&mut self, keep: std::ops::RangeInclusive<u32>, keep_small: std::ops::RangeInclusive<u32>) {
        self.pages.retain(|n, _| keep.contains(n));
        self.thumbs.retain(|n, _| keep_small.contains(n));
    }
}

impl App {
    /// A [`Load`] for more work on the document of the preview's request
    /// in force.
    fn doc_load(&self, ctx: &egui::Context, p: &Preview) -> Load {
        Load {
            request: self.ui_media.requests.current(),
            pane: false,
            tx: self.ui_media.tx.clone(),
            ctx: ctx.clone(),
            programs: self.programs(),
            lang: self.lang,
            cancel: p.cancel.clone(),
            area: (0, 0),
        }
    }

    /// PRV-82: page `page` drawn `pixels` wide, or small, on a thread.
    fn ask_page(&self, ctx: &egui::Context, p: &mut Preview, page: u32, small: bool, pixels: u32) {
        let load = self.doc_load(ctx, p);
        let Some(d) = &mut p.doc else { return };
        let Some(&(width, _)) = d.sizes.get(page as usize - 1) else { return };
        d.asked.insert((page, small), pixels);
        let file = d.pdf.clone();
        std::thread::spawn(move || {
            let image = load.programs.pdf_page(&file, page, width, pixels, &load.cancel);
            if !matches!(image, Err(pdf::PdfError::Cancelled)) {
                load.send(Loaded::DocPage {
                    page,
                    small,
                    pixels,
                    image: image.ok(),
                });
            }
        });
    }

    /// PRV-83: the words of the document, once, on a thread.
    fn ask_words(&self, ctx: &egui::Context, p: &mut Preview) {
        let load = self.doc_load(ctx, p);
        let Some(d) = &mut p.doc else { return };
        if d.words_asked {
            return;
        }
        d.words_asked = true;
        let file = d.pdf.clone();
        std::thread::spawn(move || match load.programs.pdf_words(&file, &load.cancel) {
            Err(pdf::PdfError::Cancelled) => {}
            words => load.send(Loaded::DocWords(words.unwrap_or_default())),
        });
    }

    /// PRV-83: Ctrl+F in the preview of a document; Esc closes the bar
    /// first. `true` when the key was the document's.
    pub(super) fn ui_media_pdf_keys(&mut self, ctx: &egui::Context) -> bool {
        let Some(mut p) = self.ui_media.preview.take() else { return false };
        let mut used = false;
        if p.doc.is_some() {
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::F)) {
                self.ask_words(ctx, &mut p);
                if let Some(d) = &mut p.doc {
                    d.open_find();
                }
                used = true;
            } else if p.doc.as_ref().is_some_and(|d| d.find.is_some()) && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
                if let Some(d) = &mut p.doc {
                    d.find = None;
                }
                used = true;
            } else if !ctx.text_edit_focused() {
                used = self.pdf_plain_keys(ctx, &mut p);
            }
        }
        self.ui_media.preview = Some(p);
        used
    }

    /// PRV-85 to 87: + − 0, Ctrl+A and Ctrl+C.
    fn pdf_plain_keys(&self, ctx: &egui::Context, p: &mut Preview) -> bool {
        let pressed = |m, k: Key| ctx.input_mut(|i| i.consume_key(m, k));
        let (none, command) = (egui::Modifiers::NONE, egui::Modifiers::COMMAND);
        if pressed(command, Key::A) {
            self.ask_words(ctx, p);
            if let Some(d) = &mut p.doc {
                d.all();
            }
            return true;
        }
        let Some(d) = &mut p.doc else { return false };
        // Ctrl+C with nothing selected here may be of the title's.
        if let Some(text) = d.text() {
            let copy = ctx.input_mut(|i| {
                let before = i.events.len();
                i.events.retain(|e| !matches!(e, egui::Event::Copy));
                i.events.len() != before
            });
            if copy {
                ctx.copy_text(text);
                return true;
            }
        }
        if pressed(none, Key::Plus) || pressed(none, Key::Equals) {
            d.zoom = pdfdoc::zoomed(d.zoom, luna_media::zoom::STEP);
        } else if pressed(none, Key::Minus) {
            d.zoom = pdfdoc::zoomed(d.zoom, 1.0 / luna_media::zoom::STEP);
        } else if pressed(none, Key::Num0) {
            d.zoom = 1.0;
        } else {
            return false;
        }
        true
    }

    /// PRV-80 to 83: the strip, the bar of Ctrl+F and the pages.
    pub(super) fn ui_media_pdf(&mut self, ui: &mut egui::Ui, p: &mut Preview) {
        let ctx = ui.ctx().clone();
        let ppp = ctx.pixels_per_point();
        let (all, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
        let Some(count) = p.doc.as_ref().map(|d| d.sizes.len() as u32) else { return };
        let strip = if count > 1 { STRIP } else { 0.0 };
        let mut main = Rect::from_min_max(pos2(all.left() + strip, all.top()), all.max);
        if p.doc.as_ref().is_some_and(|d| d.find.is_some()) {
            let bar = Rect::from_min_size(main.min, vec2(main.width(), 30.0));
            self.pdf_find_bar(&mut ui.new_child(egui::UiBuilder::new().max_rect(bar)), p);
            main.min.y += 36.0;
        }
        let mut wanted: Vec<(u32, u32)> = Vec::new();
        // A highlighter's colours: the paper is white whatever the theme.
        let (yellow, orange, dim) = (Color32::from_rgb(255, 214, 0), Color32::from_rgb(255, 128, 0), c(self.theme.fg_dim));
        // Not the accent, which may be as pale as the paper.
        let blue = Color32::from_rgb(40, 120, 255);
        let (copy, select_all) = (self.t("Copiar").to_string(), self.t("Seleccionar todo").to_string());
        let mut words_wanted = false;
        let Some(d) = &mut p.doc else { return };
        d.search();
        // PRV-85: Ctrl+wheel or a pinch, at the pointer; the keys and a
        // window made wider, about the middle.
        let pointer = ui.input(|i| i.pointer.hover_pos()).filter(|at| main.contains(*at));
        let pinch = ui.input(|i| i.zoom_delta());
        let mut about = main.size() / 2.0;
        if let (Some(at), true) = (pointer, pinch != 1.0) {
            d.zoom = pdfdoc::zoomed(d.zoom, pinch);
            about = at - main.min;
        }
        let width = (main.width() - 2.0 * pdfdoc::GAP - 12.0).max(60.0) * d.zoom;
        let (tops, total) = pdfdoc::layout(&d.sizes, width);
        let across = |width: f32| (width + 2.0 * pdfdoc::GAP).max(main.width() - 12.0);
        let left = |width: f32| (across(width) - width) / 2.0;
        let mut area = egui::ScrollArea::new([across(width) > main.width() - 11.0, true])
            .id_salt("pdf-paginas")
            .auto_shrink([false, false]);
        if let Some((was, offset)) = d.seen.filter(|(was, _)| (was - width).abs() > 0.5) {
            let at = offset + about;
            let x = left(width) + (at.x - left(was)) * width / was;
            let y = pdfdoc::moved(&d.sizes, was, width, at.y);
            area = area.scroll_offset((vec2(x, y) - about).max(egui::Vec2::ZERO));
        }
        if let Some((page, y)) = d.go_to.take() {
            let at = (page.clamp(1, count) - 1) as usize;
            let offset = match y {
                // A hit a third of the way down: never under the edge, and
                // the page in the middle is its own.
                Some(y) => tops[at] + y * width / d.sizes[at].0.max(1.0) - main.height() / 3.0,
                None => tops[at] - pdfdoc::GAP / 2.0,
            };
            area = area.vertical_scroll_offset(offset.max(0.0));
        }
        let side = ui.input(|i| i.max_texture_side) as u32;
        let sizes = d.sizes.clone();
        let pixels = |n: u32| pdfdoc::pixels_for(sizes[n as usize - 1], width * ppp, side);
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(main));
        let out = area.show_viewport(&mut child, |ui, view| {
            ui.set_height(total);
            ui.set_width(across(width));
            let origin = pos2(ui.min_rect().left() + left(width), ui.min_rect().top());
            let first = pdfdoc::page_at(&tops, view.min.y);
            let last = pdfdoc::page_at(&tops, view.max.y);
            d.shown = pdfdoc::page_at(&tops, view.center().y);
            // PRV-86: the pages are one thing to the pointer, so that a
            // drag goes on when its first page is out of sight. A finger
            // scrolls, as everywhere.
            let touch = ui.input(|i| i.any_touches());
            let sense = if touch { Sense::CLICK } else { Sense::CLICK | Sense::DRAG };
            let response = ui.interact(ui.clip_rect(), ui.scope_id().with("pdf-texto"), sense);
            // A place in the window as a page and a place in it, in points.
            let place = |at: Pos2| {
                let p = at - origin;
                let n = pdfdoc::page_at(&tops, p.y);
                let i = n as usize - 1;
                let scale = d.words.as_ref().and_then(|w| w.get(i)).map_or(sizes[i].0, |w| w.width).max(1.0) / width;
                (n, pos2(p.x * scale, (p.y - tops[i]) * scale))
            };
            let (at, pressed, shift) = ui.input(|i| (i.pointer.interact_pos(), i.pointer.press_origin(), i.modifiers.shift));
            let (at, pressed) = (at.map(place), pressed.map(place));
            words_wanted = response.hovered() || response.dragged();
            let on_word = |(n, p): (u32, Pos2)| d.words.as_ref().is_some_and(|w| pdfdoc::under(w, n, p.x, p.y).is_some());
            if response.dragged() || (response.hovered() && at.is_some_and(on_word)) {
                ui.set_cursor_icon(egui::CursorIcon::Text);
            }
            d.point(&response, at, pressed, shift);
            if response.dragged_by(egui::PointerButton::Primary) {
                // Past an edge it goes on by itself, the faster the farther.
                let clip = ui.clip_rect();
                if let Some(p) = ui.input(|i| i.pointer.interact_pos()) {
                    let past = p - p.clamp(clip.min, clip.max);
                    if past != egui::Vec2::ZERO {
                        let time = ui.input(|i| i.stable_dt).min(0.1);
                        ui.scroll_with_delta_animation(
                            -past.clamp(vec2(-80.0, -80.0), vec2(80.0, 80.0)) * 12.0 * time,
                            egui::style::ScrollAnimation::none(),
                        );
                        ui.request_repaint();
                    }
                }
            }
            response.context_menu(|ui| {
                if ui.add_enabled(d.selected.is_some(), egui::Button::new(&copy)).clicked() {
                    if let Some(text) = d.text() {
                        ui.copy_text(text);
                    }
                    ui.close();
                }
                if ui.button(&select_all).clicked() {
                    d.all();
                    ui.close();
                }
            });
            for n in first..=last {
                let (w, h) = d.sizes[n as usize - 1];
                let rect = Rect::from_min_size(origin + vec2(0.0, tops[n as usize - 1]), vec2(width, width * h / w.max(1.0)));
                let painter = ui.painter();
                painter.rect_filled(rect.translate(vec2(0.0, 2.0)), 2.0, Color32::from_black_alpha(60));
                painter.rect_filled(rect, 2.0, Color32::WHITE);
                match d.pages.get(&n) {
                    Some((tex, _)) => {
                        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                        painter.image(tex.id(), rect, uv, Color32::WHITE);
                    }
                    None => {
                        painter.text(rect.center(), Align2::CENTER_CENTER, n.to_string(), FontId::proportional(28.0), dim);
                    }
                }
                // PRV-86: the text selected, a mark for each line.
                if let (Some(ends), Some(words)) = (d.selected, &d.words) {
                    let scale = words.get(n as usize - 1).map_or(0.0, |pw| width / pw.width.max(1.0));
                    for b in pdfdoc::selected_boxes(words, ends, n) {
                        let r = Rect::from_min_max(rect.min + vec2(b[0], b[1]) * scale, rect.min + vec2(b[2], b[3]) * scale);
                        painter.rect_filled(r.expand(1.0), 2.0, blue.gamma_multiply(0.35));
                    }
                }
                // PRV-83: the hits on this page in yellow; the one in force
                // in orange, framed.
                if let (Some(f), Some(words)) = (&d.find, &d.words) {
                    let scale = words.get(n as usize - 1).map_or(0.0, |pw| width / pw.width.max(1.0));
                    for (i, hit) in f.hits.iter().enumerate().filter(|(_, h)| h.page == n) {
                        let strong = i == f.at;
                        for b in &hit.boxes {
                            let r = Rect::from_min_max(rect.min + vec2(b[0], b[1]) * scale, rect.min + vec2(b[2], b[3]) * scale).expand(1.5);
                            let colour = if strong { orange } else { yellow };
                            painter.rect_filled(r, 2.0, colour.gamma_multiply(if strong { 0.5 } else { 0.4 }));
                            if strong {
                                painter.rect_stroke(r, 2.0, egui::Stroke::new(2.0, orange), egui::StrokeKind::Outside);
                            }
                        }
                    }
                }
                // PRV-82: drawn again when the width changed by a sixth.
                let stale = d
                    .pages
                    .get(&n)
                    .is_none_or(|(_, have)| (*have as f32 - pixels(n) as f32).abs() > pixels(n) as f32 / 6.0);
                if stale && !d.asked.contains_key(&(n, false)) && !d.failed.contains(&(n, false)) {
                    wanted.push((n, n.abs_diff(d.shown)));
                }
            }
            // One page on each side, too, ready for the scroll.
            for n in [first.saturating_sub(1), last + 1] {
                if n >= 1 && n <= count && !d.pages.contains_key(&n) && !d.asked.contains_key(&(n, false)) && !d.failed.contains(&(n, false)) {
                    wanted.push((n, n.abs_diff(d.shown) + 1));
                }
            }
            // Large ones take a lot of memory.
            let far = if pixels(d.shown) > 2000 { 1 } else { 4 };
            d.forget(first.saturating_sub(far)..=last + far, d.shown.saturating_sub(40)..=d.shown + 40);
        });
        d.seen = Some((width, out.state.clamped_offset()));
        if d.zoom != 1.0 {
            let said = format!("{:.0} %", d.zoom * 100.0);
            let galley = ui.painter().layout_no_wrap(said, FontId::proportional(self.scaled(12.0)), c(self.theme.fg));
            let tag = Rect::from_min_size(main.right_top() + vec2(-galley.size().x - 34.0, 8.0), galley.size() + vec2(14.0, 6.0));
            ui.painter().rect_filled(tag, 5.0, c(self.theme.bg_dark).gamma_multiply(0.85));
            ui.painter().galley(tag.min + vec2(7.0, 3.0), galley, c(self.theme.fg));
        }
        if words_wanted {
            self.ask_words(&ctx, p);
        }
        // The nearest first, while there is room.
        wanted.sort_by_key(|&(_, far)| far);
        let busy = p.doc.as_ref().map_or(0, |d| d.asked.len());
        for (n, _) in wanted.into_iter().take(AT_ONCE.saturating_sub(busy)) {
            self.ask_page(&ctx, p, n, false, pixels(n));
        }
        // PRV-81: the strip after the pages, which ask to be drawn first.
        if strip > 0.0 {
            let rect = Rect::from_min_max(all.min, pos2(all.left() + strip - 6.0, all.bottom()));
            self.pdf_strip(&mut ui.new_child(egui::UiBuilder::new().max_rect(rect)), p);
        }
        // PRV-81: the line under it: the page in the middle.
        if let Some(d) = &p.doc {
            (p.page, p.pages) = (d.shown, count);
            p.facts = pdf::page_text(d.shown, count, self.lang);
        }
    }

    /// PRV-81: the small pages; a click goes to one, and the page shown is
    /// framed in the accent.
    fn pdf_strip(&mut self, ui: &mut egui::Ui, p: &mut Preview) {
        let ctx = ui.ctx().clone();
        let pixels = ((THUMB * ctx.pixels_per_point()).round() as u32).max(16);
        let (accent, dim) = (c(self.theme.accent), c(self.theme.fg_dim));
        let mut wanted = Vec::new();
        let mut clicked = None;
        let page_name = self.t("Página %1");
        let Some(d) = &mut p.doc else { return };
        let (tops, total) = pdfdoc::layout(&d.sizes, THUMB);
        let mut area = egui::ScrollArea::vertical().id_salt("pdf-miniaturas").auto_shrink([false, false]);
        let follow = d.strip_on != d.shown;
        area = area.scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden);
        area.show_viewport(ui, |ui, view| {
            ui.set_height(total);
            ui.set_width(ui.available_width());
            let origin = pos2(ui.min_rect().left() + (ui.available_width() - THUMB) / 2.0, ui.min_rect().top());
            let first = pdfdoc::page_at(&tops, view.min.y);
            let last = pdfdoc::page_at(&tops, view.max.y);
            for n in first..=last {
                let (w, h) = d.sizes[n as usize - 1];
                let rect = Rect::from_min_size(origin + vec2(0.0, tops[n as usize - 1]), vec2(THUMB, THUMB * h / w.max(1.0)));
                let response = ui.interact(rect, ui.scope_id().with(("pdf-miniatura", n)), Sense::click());
                let name = page_name.replace("%1", &n.to_string());
                response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
                let painter = ui.painter();
                painter.rect_filled(rect, 1.0, Color32::WHITE);
                match d.thumbs.get(&n) {
                    Some(tex) => {
                        painter.image(tex.id(), rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                    }
                    None => {
                        if !d.asked.contains_key(&(n, true)) && !d.failed.contains(&(n, true)) {
                            wanted.push(n);
                        }
                    }
                }
                let galley = painter.layout_no_wrap(n.to_string(), FontId::proportional(10.0), Color32::WHITE);
                let tag = Rect::from_min_size(rect.right_bottom() - galley.size() - vec2(6.0, 4.0), galley.size() + vec2(6.0, 2.0));
                painter.rect_filled(tag, 3.0, Color32::from_black_alpha(150));
                painter.galley(tag.min + vec2(3.0, 1.0), galley, Color32::WHITE);
                if n == d.shown {
                    painter.rect_stroke(rect, 2.0, egui::Stroke::new(2.5, accent), egui::StrokeKind::Outside);
                } else if response.hovered() {
                    painter.rect_stroke(rect, 2.0, egui::Stroke::new(1.0, dim), egui::StrokeKind::Outside);
                }
                if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    clicked = Some(n);
                }
            }
            // The page shown stays in sight in the strip.
            if follow {
                let at = (d.shown as usize - 1).min(tops.len() - 1);
                let (w, h) = d.sizes[at];
                let rect = Rect::from_min_size(origin + vec2(0.0, tops[at]), vec2(THUMB, THUMB * h / w.max(1.0)));
                if !view.translate(ui.min_rect().min.to_vec2()).contains_rect(rect) {
                    ui.scroll_to_rect(rect, None);
                }
            }
        });
        d.strip_on = d.shown;
        if let Some(n) = clicked {
            d.go_to = Some((n, None));
        }
        let busy = d.asked.len();
        for n in wanted.into_iter().take(AT_ONCE.saturating_sub(busy)) {
            self.ask_page(&ctx, p, n, true, pixels);
        }
    }

    /// PRV-83: the box to type in, «3 de 12», and the way to the hit
    /// before and after (also Intro and Mayús+Intro).
    fn pdf_find_bar(&mut self, ui: &mut egui::Ui, p: &mut Preview) {
        let lang = self.lang;
        let (fg, dim) = (c(self.theme.fg), c(self.theme.fg_dim));
        let hint = self.t("Buscar en el documento").to_string();
        let Some(d) = &mut p.doc else { return };
        let reading = d.words.is_none();
        let empty = d.words.as_ref().is_some_and(|w| w.iter().all(|p| p.words.is_empty()));
        let Some(f) = &mut d.find else { return };
        let (mut step, mut close) = (None, false);
        ui.horizontal(|ui| {
            let edit = egui::TextEdit::singleline(&mut f.query)
                .hint_text(hint)
                .desired_width(260.0)
                .id_salt("pdf-buscar");
            let response = ui.add(edit);
            if std::mem::take(&mut f.focus) {
                response.request_focus();
            }
            // Esc leaves the box and closes the bar, not the preview.
            close = response.lost_focus() && ui.input(|i| i.key_pressed(Key::Escape));
            if response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                step = Some(!ui.input(|i| i.modifiers.shift));
                response.request_focus();
            }
            let said = if reading {
                tr(lang, "Leyendo el texto…").to_string()
            } else if empty {
                tr(lang, "Este documento no tiene texto").to_string()
            } else if f.query.trim().is_empty() {
                String::new()
            } else {
                pdfdoc::hits_text(f.at, f.hits.len(), lang)
            };
            for (up, tip) in [(true, "Anterior"), (false, "Siguiente")] {
                let (rect, b) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::click());
                let colour = if f.hits.is_empty() { dim } else { fg };
                let m = rect.center();
                let points = if up {
                    vec![m + vec2(-5.0, 3.0), m + vec2(5.0, 3.0), m + vec2(0.0, -4.0)]
                } else {
                    vec![m + vec2(-5.0, -3.0), m + vec2(5.0, -3.0), m + vec2(0.0, 4.0)]
                };
                if b.hovered() {
                    ui.painter().rect_filled(rect, 4.0, c(self.theme.bg_light));
                }
                ui.painter().add(egui::Shape::convex_polygon(points, colour, egui::Stroke::NONE));
                if b.on_hover_text(tr(lang, tip)).clicked() {
                    step = Some(!up);
                }
            }
            ui.label(egui::RichText::new(said).color(dim));
        });
        if let Some(forward) = step {
            d.next_hit(forward);
        }
        if close {
            d.find = None;
        }
    }
}
