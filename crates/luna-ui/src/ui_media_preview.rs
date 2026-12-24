//! The preview of the space bar (PRV-01 to 41): a window of its own
//! (an immediate viewport of egui; where the toolkit cannot open a second
//! window, as in the tests, the same drawing inside the main one).
//!
//! What it shows is read on a thread for each request; only the answers to
//! the latest request are used (PRV-12, `luna_media::preview::Requests`).

use super::*;
use luna_media::archive::{self, Column as TreeColumn, Listing, Node, Tree};
use luna_media::highlight::{Piece, Role};
use luna_media::markdown::{Block, Span};
use luna_media::preview::{self as pv, Kind};
use luna_media::zoom::{self, View};
use luna_media::{clip, font, office, pdf};

/// The preview while it is open.
pub(super) struct Preview {
    /// The item shown.
    pub(super) entry: Entry,
    pub(super) mime: String,
    /// `None` until the thread has looked at the file.
    pub(super) kind: Option<Kind>,
    /// Calls off what the last request still has running.
    pub(super) cancel: Cancel,
    /// PRV-03: the size it opens with, in points.
    pub(super) size: (f32, f32),
    /// The size of its window at the last frame: what pictures are
    /// decoded for (PRV-14).
    pub(super) win: egui::Vec2,
    pub(super) picture: Option<egui::TextureHandle>,
    /// PRV-25: pages arrived; the picture inside the document no longer
    /// takes their place.
    pub(super) has_pages: bool,
    /// The line of data (PRV-04): the size of a picture, the count of a
    /// folder, the page…
    pub(super) facts: String,
    /// PRV-23: «label: value» of a film or a song.
    pub(super) av_facts: Vec<(String, String)>,
    /// Under the icon when there is nothing else: reading, preparing, why not.
    pub(super) message: String,
    pub(super) text: Option<String>,
    pub(super) blocks: Option<Vec<Block>>,
    /// PRV-60: `text` in colour, when it is code a grammar knows.
    pub(super) code: Option<Vec<Piece>>,
    pub(super) archive: Option<ArchiveView>,
    /// PRV-19: from 1; 0 while there are none.
    pub(super) page: u32,
    pub(super) pages: u32,
    /// The PDF the pages come from: the file, or the conversion of an
    /// office document.
    pub(super) pdf: Option<PathBuf>,
    /// PRV-08: RePág/AvPág on a text or a tree: a page up or down.
    pub(super) scroll: Option<bool>,
    /// PRV-37: what happened to the last member taken out.
    pub(super) note: String,
    /// PRV-62: the whole size of a picture file, as it is seen; only
    /// pictures that can be looked at closer have it.
    pub(super) whole: Option<(u32, u32)>,
    /// PRV-62 to 66: zoom, place and turns; each file starts fitted.
    pub(super) view: View,
    /// The scale that fitted at the last frame, for the keys, and the room
    /// the picture had.
    pub(super) fit: f32,
    pub(super) room: Rect,
    /// PRV-66: the whole file was asked for already.
    pub(super) full_asked: bool,
    /// PRV-80: the whole document, in the Space window.
    pub(super) doc: Option<super::pdfview::Doc>,
}

impl Preview {
    pub(super) fn new(entry: Entry, size: (f32, f32)) -> Preview {
        Preview {
            entry,
            mime: String::new(),
            kind: None,
            cancel: Cancel::new(),
            size,
            win: vec2(size.0, size.1),
            picture: None,
            has_pages: false,
            facts: String::new(),
            av_facts: Vec::new(),
            message: String::new(),
            text: None,
            blocks: None,
            code: None,
            archive: None,
            page: 0,
            pages: 0,
            pdf: None,
            scroll: None,
            note: String::new(),
            whole: None,
            view: View::default(),
            fit: 1.0,
            room: Rect::NOTHING,
            full_asked: false,
            doc: None,
        }
    }

    /// PRV-13: all that belonged to the file before.
    pub(super) fn clear(&mut self) {
        self.cancel.cancel();
        self.cancel = Cancel::new();
        let (entry, size, win) = (self.entry.clone(), self.size, self.win);
        *self = Preview::new(entry, size);
        self.win = win;
    }
}

impl Drop for Preview {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

/// PRV-33: the tree of an archive and how it is shown.
pub(super) struct ArchiveView {
    pub(super) tree: Tree,
    /// The folders shown open, by their path inside.
    pub(super) open: HashSet<String>,
    pub(super) by: TreeColumn,
    pub(super) descending: bool,
}

/// What the thread of a request sends.
pub(super) enum Loaded {
    /// PRV-15: what kind of preview, and the type the file turned out to be.
    Kind(Kind, String),
    Picture(Image),
    /// PRV-62: a picture file, and its whole size as it is seen.
    Photo(Image, (u32, u32)),
    /// PRV-66: the same picture, decoded larger for the zoom.
    Full(Image),
    Facts(String),
    AvFacts(Vec<(String, String)>),
    Message(String),
    Text(Option<String>),
    Markdown(Option<Vec<Block>>),
    /// PRV-60: the text, in colour; it comes after the text itself.
    Code(Vec<Piece>),
    /// PRV-19: a page drawn.
    Pages {
        pdf: PathBuf,
        page: u32,
        pages: u32,
        image: Image,
    },
    /// PRV-20: no pages, and why.
    NoPages(String),
    /// PRV-80: the size of every page of the PDF shown.
    Doc(PathBuf, Vec<(f32, f32)>),
    /// PRV-82: a page drawn (`small`: for the strip), or not.
    DocPage {
        page: u32,
        small: bool,
        pixels: u32,
        image: Option<Image>,
    },
    /// PRV-83: the words of the document; none when it has none.
    DocWords(Vec<luna_media::pdfdoc::PageWords>),
    Archive(Listing, Tree),
}

/// What is needed to answer a request on its thread.
pub(super) struct Load {
    pub(super) request: u64,
    /// For the pane (PRV-70).
    pub(super) pane: bool,
    pub(super) tx: Sender<Msg>,
    pub(super) ctx: egui::Context,
    pub(super) programs: Programs,
    pub(super) lang: Lang,
    pub(super) cancel: Cancel,
    /// PRV-14: the box pictures are decoded for, in pixels.
    pub(super) area: (u32, u32),
}

impl Load {
    pub(super) fn send(&self, loaded: Loaded) {
        let (request, pane) = (self.request, self.pane);
        if self.tx.send(Msg::Preview { request, pane, loaded }).is_ok() {
            self.ctx.request_repaint();
        }
    }

    /// PRV-19, PRV-20: page `page` of `file`.
    fn pages(&self, file: &Path, page: u32) {
        match self.programs.page(file, page, self.area, &self.cancel) {
            Ok((image, info)) => {
                self.send(Loaded::Pages {
                    pdf: file.to_path_buf(),
                    page,
                    pages: info.pages,
                    image,
                });
                // PRV-80: then the whole document, in the Space window.
                if !self.pane && page == 1 {
                    if let Ok(sizes) = self.programs.pdf_sizes(file, &self.cancel) {
                        self.send(Loaded::Doc(file.to_path_buf(), sizes));
                    }
                }
            }
            Err(pdf::PdfError::Cancelled) => {}
            Err(pdf::PdfError::Unreadable) => self.send(Loaded::NoPages(pdf::unreadable_text(self.lang).to_string())),
            Err(pdf::PdfError::Missing(program)) => self.send(Loaded::NoPages(tr(self.lang, "Hace falta %1 para ver las páginas").replace("%1", program))),
        }
    }

    /// PRV-15 to 41: everything a file shows, in the order it can be shown.
    pub(super) fn file(&self, path: &Path, fallback_mime: String, user_cache: Option<PathBuf>, requests: &luna_media::preview::Requests) {
        let lang = self.lang;
        // PRV-16: by name and content where the system can tell.
        let mime = match kind::database() {
            Some(db) => db.for_file(path).to_string(),
            None => fallback_mime,
        };
        let kind = pv::kind_of(path, &mime);
        self.send(Loaded::Kind(kind, mime.clone()));
        match kind {
            Kind::Folder => self.send(Loaded::Facts(pv::folder_text(path, lang))),
            Kind::Image => {
                if let Ok((image, size, whole)) = pv::image(path, self.area) {
                    self.send(Loaded::Photo(image, whole));
                    self.send(Loaded::Facts(size));
                }
            }
            Kind::Pdf => self.pages(path, 1),
            Kind::Media => {
                if let Some(image) = self.programs.frame(path, self.area, &self.cancel) {
                    self.send(Loaded::Picture(image));
                }
                if let Some(probe) = self.programs.probe(path, &self.cancel) {
                    let ext = path.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
                    let sections = av::sections(&probe, &ext, lang);
                    self.send(Loaded::AvFacts(av::preview_facts(&sections, lang)));
                }
            }
            Kind::Office => {
                // PRV-25: the PDF made before; else the picture inside
                // while LibreOffice makes it.
                let Some(cache) = user_cache else { return };
                if let Some(made) = office::cached_pdf(&cache, path) {
                    return self.pages(&made, 1);
                }
                if let Some(image) = office::embedded_thumbnail(path, &self.cancel) {
                    self.send(Loaded::Picture(image));
                }
                self.send(Loaded::Message(office::preparing_text(lang).to_string()));
                let request = self.request;
                match self.programs.office_pdf(&cache, path, &|| requests.is_current(request), &self.cancel) {
                    Ok(made) => self.pages(&made, 1),
                    Err(e) => self.send(Loaded::Message(e.text(lang))),
                }
            }
            Kind::Archive => {
                self.send(Loaded::Message(pv::reading_text(lang).to_string()));
                let listing = self.programs.list(path, &self.cancel);
                let tree = archive::tree(&listing);
                self.send(Loaded::Archive(listing, tree));
            }
            Kind::Markdown => self.send(Loaded::Markdown(pv::markdown_blocks(path))),
            Kind::Text => {
                let text = luna_media::text::load(path, lang);
                self.send(Loaded::Text(text.clone()));
                // The text at once; its colours when they are worked out.
                if let Some(code) = text.and_then(|t| luna_media::highlight::file(path, &t)) {
                    self.send(Loaded::Code(code));
                }
            }
            Kind::Icon => {
                // A type face shows a sample of itself.
                if thumb::is_font(&mime) {
                    if let Ok(image) = font::sample(path) {
                        self.send(Loaded::Picture(image));
                    }
                }
            }
        }
    }
}

/// `text`, or `instead` when the interface font cannot draw all of it
/// (a padlock, a bullet).
fn shown_text(ctx: &egui::Context, text: String, instead: &str) -> String {
    if ctx.fonts_mut(|f| f.has_glyphs(&FontId::proportional(TEXT), &text)) {
        text
    } else {
        instead.to_string()
    }
}

/// An item of an archive, for the icon of its kind (PRV-34).
fn member_entry(node: &Node) -> Entry {
    Entry {
        name: node.name.clone().into(),
        path: PathBuf::from(&node.path),
        is_dir: node.is_dir,
        is_link: false,
        broken: false,
        hidden: false,
        size: None,
        items: None,
        mode: 0,
        uid: None,
        gid: None,
        mtime: 0,
        link_target: None,
    }
}

/// The rows of the tree that are in sight: each node with its depth.
fn visible_rows<'a>(nodes: &'a [Node], open: &HashSet<String>, depth: usize, out: &mut Vec<(usize, &'a Node)>) {
    for n in nodes {
        out.push((depth, n));
        if n.is_dir && open.contains(&n.path) {
            visible_rows(&n.children, open, depth + 1, out);
        }
    }
}

impl App {
    fn media_act(&mut self, act: Act) {
        self.acts.push(super::super::Act::UiMedia(act));
    }

    /// PRV-01, PRV-02: the current item if it is selected, else the first
    /// of the selection; with none, nothing. Only one at a time.
    pub(super) fn open_preview(&mut self, ctx: &egui::Context) {
        if self.ui_media.preview.is_some() {
            return;
        }
        let picked = self.selected();
        let current = self.selection.current().map(Path::to_path_buf);
        let Some(e) = current.and_then(|c| picked.iter().find(|e| e.path == c)).or(picked.first()).cloned() else {
            return;
        };
        let owner = ctx.content_rect().size();
        let (w, h) = pv::window_size(Some((owner.x as u32, owner.y as u32)));
        self.ui_media.preview = Some(Preview::new(e, (w as f32, h as f32)));
        self.load_preview(ctx);
    }

    /// PAN-27 in an administrator's folder: the read-only copy of one
    /// file, with no walking to the others (ui_admin.rs).
    pub(in crate::app) fn ui_media_preview_copy(&mut self, ctx: &egui::Context, e: Entry) {
        if self.ui_media.preview.is_some() {
            return;
        }
        let owner = ctx.content_rect().size();
        let (w, h) = pv::window_size(Some((owner.x as u32, owner.y as u32)));
        self.ui_media.preview = Some(Preview::new(e, (w as f32, h as f32)));
        self.load_preview(ctx);
    }

    pub(super) fn close_preview(&mut self, ctx: &egui::Context) {
        self.ui_media.player.stop();
        self.ui_media.preview = None;
        self.full_over_with(ctx);
        self.ui_media.requests.next(); // what is still coming is for nobody
    }

    /// PRV-08: the item before or after in the view, which the selection
    /// follows; at the ends nothing happens.
    pub(super) fn step_preview(&mut self, ctx: &egui::Context, by: i64) {
        let Some(p) = &self.ui_media.preview else { return };
        let Some(at) = self.shown.iter().position(|e| e.path == p.entry.path) else {
            return;
        };
        let to = at as i64 + by;
        if to < 0 || to >= self.shown.len() as i64 {
            return;
        }
        let e = self.shown[to as usize].clone();
        self.selection.only(&e.path);
        self.scroll_to_current = true;
        if let Some(p) = &mut self.ui_media.preview {
            p.entry = e;
        }
        self.load_preview(ctx);
    }

    /// PRV-12, PRV-13: a new request for the item shown, on a thread.
    fn load_preview(&mut self, ctx: &egui::Context) {
        let bring = self.ui_paper_bring();
        let folders = self.media_folders();
        let (programs, lang, audio) = (self.programs(), self.lang, self.settings.bool("behavior/previewAudio", true));
        self.ui_media_choose_sound(ctx);
        self.ui_media.player.stop();
        let request = self.ui_media.requests.next();
        let Some(p) = &mut self.ui_media.preview else { return };
        p.clear();
        let load = Load {
            request,
            pane: false,
            tx: self.ui_media.tx.clone(),
            ctx: ctx.clone(),
            programs,
            lang,
            cancel: p.cancel.clone(),
            area: pv::decode_box(p.win.x as u32, p.win.y as u32, ctx.pixels_per_point()),
        };
        let (path, mime) = (p.entry.path.clone(), mime_of(&p.entry));
        // PRV-42: a song sounds as it is shown.
        if clip::wanted(&mime, audio) {
            self.ui_media.player.start(&path);
        }
        let requests = self.ui_media.requests.clone();
        std::thread::spawn(move || {
            let _ = bring.bring(&path); // PLX-05: a document not here yet
            load.file(&path, mime, folders.map(|f| f.user), &requests);
        });
    }

    /// PRV-08, PRV-19: the page before or after; on a text or a tree, a
    /// page of scrolling.
    pub(super) fn turn_preview_page(&mut self, ctx: &egui::Context, forward: bool) {
        let programs = self.programs();
        let Some(p) = &mut self.ui_media.preview else { return };
        // PRV-81: in the whole document, to the page before or after.
        if let Some(d) = &mut p.doc {
            d.go_to = Some((pdf::turn_page(d.shown, d.sizes.len() as u32, forward), None));
            return;
        }
        let (Some(file), true) = (p.pdf.clone(), p.pages > 1) else {
            p.scroll = Some(forward);
            return;
        };
        let page = pdf::turn_page(p.page, p.pages, forward);
        if page == p.page {
            return;
        }
        p.cancel.cancel();
        p.cancel = Cancel::new();
        let load = Load {
            request: self.ui_media.requests.next(),
            pane: false,
            tx: self.ui_media.tx.clone(),
            ctx: ctx.clone(),
            programs,
            lang: self.lang,
            cancel: p.cancel.clone(),
            area: pv::decode_box(p.win.x as u32, p.win.y as u32, ctx.pixels_per_point()),
        };
        std::thread::spawn(move || load.pages(&file, page));
    }

    /// What the thread of the request in force sent.
    pub(super) fn preview_loaded(&mut self, ctx: &egui::Context, loaded: Loaded, pane: bool) {
        let lang = self.lang;
        let iec = self.size_iec;
        let shown = if pane { &mut self.ui_media.pane } else { &mut self.ui_media.preview };
        let Some(p) = shown else { return };
        match loaded {
            Loaded::Kind(kind, mime) => {
                p.kind = Some(kind);
                p.mime = mime;
            }
            Loaded::Picture(image) => {
                // PRV-25: a picture never takes the place of pages.
                if !p.has_pages {
                    p.picture = Some(texture(ctx, "vista previa".into(), &image));
                }
            }
            Loaded::Photo(image, whole) => {
                p.picture = Some(texture(ctx, "vista previa".into(), &image));
                p.whole = Some(whole);
            }
            Loaded::Full(image) => {
                if p.whole.is_some() {
                    p.picture = Some(texture(ctx, "vista previa".into(), &image));
                }
            }
            Loaded::Facts(text) => p.facts = text,
            Loaded::AvFacts(facts) => p.av_facts = facts,
            Loaded::Message(text) => p.message = text,
            Loaded::Text(text) => p.text = text,
            Loaded::Code(code) => p.code = Some(code),
            Loaded::Markdown(blocks) => p.blocks = blocks,
            Loaded::Pages { pdf: file, page, pages, image } => {
                p.has_pages = true;
                p.picture = Some(texture(ctx, "vista previa".into(), &image));
                p.message.clear();
                p.pdf = Some(file);
                (p.page, p.pages) = (page, pages);
                p.facts = pdf::page_text(page, pages, lang);
            }
            Loaded::NoPages(why) => {
                if !p.has_pages {
                    p.picture = None;
                }
                p.message = why;
            }
            Loaded::Doc(file, sizes) => p.doc = Some(super::pdfview::Doc::new(file, sizes)),
            Loaded::DocPage { page, small, pixels, image } => {
                let texture = image.map(|i| texture(ctx, format!("pdf-{page}-{small}"), &i));
                if let Some(d) = &mut p.doc {
                    d.got(page, small, pixels, texture);
                }
            }
            Loaded::DocWords(words) => {
                if let Some(d) = &mut p.doc {
                    d.got_words(words);
                }
            }
            Loaded::Archive(listing, tree) => {
                if listing.entries.is_empty() {
                    // PRV-36.
                    p.message = archive::empty_text(&listing, lang);
                } else {
                    p.message.clear();
                    p.facts = archive::facts(&listing, &tree, iec, lang);
                    let mut open = HashSet::new();
                    if tree.open_first() {
                        open.extend(tree.roots.first().map(|n| n.path.clone()));
                    }
                    p.archive = Some(ArchiveView {
                        tree,
                        open,
                        by: TreeColumn::Name,
                        descending: false,
                    });
                }
            }
        }
    }

    /// What the pane shows, or the Space window.
    fn shown_in(&mut self, pane: bool) -> Option<&mut Preview> {
        let p = if pane { &mut self.ui_media.pane } else { &mut self.ui_media.preview };
        p.as_mut()
    }

    /// PRV-33: a click on a title sorts by it; again, the other way round.
    pub(super) fn sort_preview_tree(&mut self, column: TreeColumn, pane: bool) {
        let Some(view) = self.shown_in(pane).and_then(|p| p.archive.as_mut()) else {
            return;
        };
        if view.by == column {
            view.descending = !view.descending;
        } else {
            view.by = column;
            view.descending = false;
        }
        view.tree.sort(view.by, view.descending);
    }

    /// PRV-37, PRV-38: one member taken out to a private folder, on a thread.
    pub(super) fn extract_member(&mut self, ctx: &egui::Context, inner: String, pane: bool) {
        let lang = self.lang;
        let folders = self.media_folders();
        let to = self.ui_media.tx.clone();
        let Some(p) = self.shown_in(pane) else { return };
        let name = archive::member_file_name(&inner);
        p.note = tr(lang, "Extrayendo «%1»…").replace("%1", &name);
        let (archive, tx, ctx) = (p.entry.path.clone(), to, ctx.clone());
        std::thread::spawn(move || {
            let no_room = || tr(lang, "no hay sitio para la copia temporal").to_string();
            let result = match folders.map(|f| archive::private_dir(&f.user)) {
                Some(Ok(dir)) => {
                    let dest = dir.join(&name);
                    archive::extract_member(&archive, &inner, &dest, &Cancel::new())
                        .map(|()| dest)
                        .map_err(|e| e.text(lang))
                }
                _ => Err(no_room()),
            };
            if tx.send(Msg::Extracted { pane, archive, name, result }).is_ok() {
                ctx.request_repaint();
            }
        });
    }

    /// PRV-37: the copy is opened with its application, unless the preview
    /// has moved on to another file meanwhile.
    pub(super) fn extracted(&mut self, ctx: &egui::Context, pane: bool, archive: &Path, name: &str, result: Result<PathBuf, String>) {
        let lang = self.lang;
        let Some(p) = self.shown_in(pane).filter(|p| p.entry.path == archive) else {
            return;
        };
        match result {
            Ok(dest) => {
                p.note = tr(lang, "Abierto «%1» (copia temporal)").replace("%1", name);
                self.open_all(ctx, vec![Entry::read(&dest)]);
            }
            Err(why) => p.note = tr(lang, "No se pudo extraer: %1").replace("%1", &why),
        }
    }

    /// PRV-08: the keys of the preview, from whichever window has them.
    pub(super) fn preview_keys(&mut self, ctx: &egui::Context) {
        self.clip_keys(ctx, true); // the title too can be selected
        self.full_keys(ctx); // GAL-11
                             // PRV-83: Ctrl+F and the Esc of its bar; while it is typed in, the
                             // keys are the box's.
        if self.ui_media_pdf_keys(ctx) || ctx.text_edit_focused() {
            return;
        }
        let pressed = |k: Key| ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, k));
        if pressed(Key::Space) || pressed(Key::Escape) {
            self.media_act(Act::Close);
        } else if pressed(Key::ArrowLeft) || pressed(Key::ArrowUp) {
            self.media_act(Act::Step(-1));
        } else if pressed(Key::ArrowRight) || pressed(Key::ArrowDown) {
            self.media_act(Act::Step(1));
        } else if pressed(Key::PageUp) {
            self.media_act(Act::Page(false));
        } else if pressed(Key::PageDown) {
            self.media_act(Act::Page(true));
        } else if pressed(Key::Enter) {
            self.media_act(Act::OpenShown);
        } else if let Some(p) = self.ui_media.preview.as_mut().filter(|p| p.whole.is_some()) {
            // PRV-63, PRV-65: the keys of a picture. Shift+R before R:
            // a key without Shift also answers with it.
            let shifted = |k: Key| ctx.input_mut(|i| i.consume_key(egui::Modifiers::SHIFT, k));
            let (fit, middle) = (p.fit, (0.0, 0.0));
            if shifted(Key::R) {
                p.view.turn(false);
            } else if pressed(Key::R) {
                p.view.turn(true);
            } else if pressed(Key::Plus) || pressed(Key::Equals) {
                p.view.zoom_by(zoom::STEP, middle, fit);
            } else if pressed(Key::Minus) {
                p.view.zoom_by(1.0 / zoom::STEP, middle, fit);
            } else if pressed(Key::Num0) {
                p.view = View {
                    turns: p.view.turns,
                    ..View::default()
                };
            } else if pressed(Key::Num1) {
                p.view.zoom_to(1.0, middle, fit);
            }
        } else if self.ui_media.player.status().is_some() && pressed(Key::P) {
            self.ui_media.player.toggle();
        }
    }

    /// PRV-03: «Vista previa», a window of its own.
    pub(super) fn preview_window(&mut self, ctx: &egui::Context) {
        let Some(p) = &self.ui_media.preview else { return };
        if self.ui_media.full.is_some() {
            return self.full_window(ctx);
        }
        let builder = egui::ViewportBuilder::default()
            .with_title(self.t("Vista previa"))
            .with_inner_size([p.size.0, p.size.1])
            .with_min_inner_size([520.0, 400.0]);
        let bg = c(self.theme.bg_dark);
        ctx.show_viewport_immediate(egui::ViewportId::from_hash_of("luna-vista-previa"), builder, |ui, class| {
            if class == egui::ViewportClass::EmbeddedWindow {
                // Inside the main window, whose keys it already takes.
                let size = self.ui_media.preview.as_ref().map(|p| p.size).unwrap_or_default();
                self.preview_ui(ui, vec2(size.0, size.1));
                return;
            }
            let ctx = ui.ctx().clone();
            self.preview_keys(&ctx);
            if ctx.input(|i| i.viewport().close_requested()) {
                self.media_act(Act::Close);
            }
            let margin = egui::Margin {
                left: 14,
                right: 14,
                top: 12,
                bottom: 10,
            };
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(bg).inner_margin(margin))
                .show(ui, |ui| self.preview_ui(ui, ctx.content_rect().size()));
            self.copied_out(&ctx);
        });
    }

    /// GAL-10: the photo over everything in Lana's own window, which has the
    /// whole screen meanwhile. (A window of its own came up full screen and
    /// was not drawn again: seen in sway.)
    fn full_window(&mut self, ctx: &egui::Context) {
        let all = ctx.content_rect();
        egui::Area::new(egui::Id::unique("foto-entera"))
            .order(egui::Order::Foreground)
            .fixed_pos(all.min)
            .constrain(false)
            .show(ctx, |ui| self.full_ui(ui, all.size()));
    }

    /// PRV-04: name, dimmed line, content, player, data and help, from top
    /// to bottom.
    fn preview_ui(&mut self, ui: &mut egui::Ui, win: egui::Vec2) {
        let Some(mut p) = self.ui_media.preview.take() else { return };
        p.win = win;
        let t = self.theme.clone();
        let dim = c(t.fg_dim);
        ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
        // PRV-05, PRV-06: neither line widens the window.
        let name = match p.entry.display_name() {
            n if n.is_empty() => p.entry.path.to_string_lossy().into_owned(),
            n => n,
        };
        let title = RichText::new(name)
            .size(self.scaled(15.0))
            .family(FontFamily::Name(fonts::BOLD.into()))
            .color(c(t.fg));
        ui.add(egui::Label::new(title).selectable(true).truncate())
            .on_hover_text(p.entry.path.to_string_lossy());
        ui.add(egui::Label::new(RichText::new(self.preview_line(&p)).color(dim)).truncate());
        let player = self.ui_media.player.status();
        // CLP-06: while the clip opens or sounds, the window looks again.
        if let Some(ms) = self.ui_media.player.poll_ms() {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(ms));
        }
        ui.with_layout(egui::Layout::bottom_up(Align::Center), |ui| {
            let hint = clip::hint(player.is_some(), self.lang);
            let hint = shown_text(ui.ctx(), hint.to_string(), &hint.replace('←', "<").replace('→', ">"));
            ui.label(RichText::new(hint).size(self.scaled(11.0)).color(dim));
            if p.whole.is_some() {
                let keys = shown_text(ui.ctx(), zoom::hint(self.lang).to_string(), &zoom::hint(self.lang).replace('−', "-"));
                ui.label(RichText::new(keys).size(self.scaled(11.0)).color(dim));
            }
            if p.doc.is_some() {
                let keys = self.t("Ctrl+rueda o +/− zoom  ·  0 ancho  ·  arrastrar selecciona  ·  Ctrl+C copiar  ·  Ctrl+F buscar");
                let keys = shown_text(ui.ctx(), keys.to_string(), &keys.replace('−', "-"));
                ui.label(RichText::new(keys).size(self.scaled(11.0)).color(dim));
            }
            let facts = self.facts_job(&p, dim);
            if !facts.text.is_empty() {
                ui.add(egui::Label::new(facts).wrap());
            }
            if let Some((state, position, plan)) = player {
                self.player_ui(ui, state, position, plan);
            }
            ui.with_layout(egui::Layout::top_down(Align::Center), |ui| self.preview_content(ui, &mut p, false));
        });
        self.ui_media.preview = Some(p);
    }

    /// PRV-06: type, size of a file and date, joined.
    pub(super) fn preview_line(&self, p: &Preview) -> String {
        let e = &p.entry;
        let mut parts = vec![kind::description(e, self.lang)];
        if let (false, Some(size)) = (e.is_dir, e.size) {
            parts.push(format::size(size, self.size_iec, self.lang));
        }
        let date = format::date(e.mtime, self.dates, self.lang);
        if !date.is_empty() {
            parts.push(format!("{} {date}", self.t("modificado")));
        }
        parts.retain(|s| !s.is_empty());
        parts.join("  ·  ")
    }

    /// PRV-04, PRV-23, PRV-35: the data, centred and dimmed; the values of
    /// a film or a song in bold.
    pub(super) fn facts_job(&self, p: &Preview, dim: Color32) -> LayoutJob {
        let mut job = LayoutJob::default();
        let plain = self
            .job("", self.ui_text(), dim, PLAIN)
            .sections
            .first()
            .map(|s| s.format.clone())
            .unwrap_or_default();
        let bold = self
            .job("", self.ui_text(), dim, BOLD)
            .sections
            .first()
            .map(|s| s.format.clone())
            .unwrap_or_default();
        let mut lines: Vec<String> = Vec::new();
        if !p.facts.is_empty() {
            lines.push(p.facts.clone());
        }
        for (i, (label, value)) in p.av_facts.iter().enumerate() {
            if i > 0 {
                job.append("  ·  ", 0.0, plain.clone());
            }
            job.append(&format!("{label}: "), 0.0, plain.clone());
            job.append(value, 0.0, bold.clone());
        }
        if !p.note.is_empty() {
            lines.push(p.note.clone());
        }
        if !lines.is_empty() {
            if !job.text.is_empty() {
                job.append("\n", 0.0, plain.clone());
            }
            job.append(&lines.join("\n"), 0.0, plain);
        }
        job.halign = Align::Center;
        job
    }

    /// CLP-09: button, bar and time of the clip.
    fn player_ui(&mut self, ui: &mut egui::Ui, state: clip::State, position: f64, plan: clip::Plan) {
        let lang = self.lang;
        ui.horizontal(|ui| {
            // 32 × 32 with an icon of 26, never taking the keys' focus.
            let (rect, button) = ui.allocate_exact_size(vec2(32.0, 32.0), egui::Sense::CLICK);
            if button.hovered() {
                ui.painter().rect_filled(rect, 4.0, c(self.theme.bg_light));
            }
            let icon = if state == clip::State::Playing { "pause" } else { "play" };
            lineicons::paint(ui.painter(), rect.shrink(3.0), icon, c(self.theme.fg));
            if button.on_hover_text(clip::button_tip(state, lang)).clicked() {
                self.ui_media.player.toggle();
            }
            let fraction = clip::bar_value(position, plan) as f32 / 1000.0;
            ui.add(egui::ProgressBar::new(fraction).desired_height(4.0).desired_width(200.0))
                .on_hover_text(clip::range_tip(plan, lang));
            ui.label(clip::time_text(position, plan, lang));
        });
    }

    /// What fills the middle (PRV-15 to 41).
    /// `pane`: not the Space window, but the pane (PRV-70), where a PDF is
    /// its first page only (PRV-84).
    pub(super) fn preview_content(&mut self, ui: &mut egui::Ui, p: &mut Preview, pane: bool) {
        let area = ui.available_size();
        let scroll = p.scroll.take().map(|down| if down { -area.y } else { area.y });
        match p.kind {
            Some(Kind::Text) if p.text.is_some() => {
                egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
                    if let Some(dy) = scroll {
                        ui.scroll_with_delta(vec2(0.0, dy));
                    }
                    match &p.code {
                        Some(code) => {
                            // Each line from the left, as the plain text is.
                            let job = self.code_job(code, self.ui_text());
                            ui.with_layout(egui::Layout::top_down(Align::Min), |ui| {
                                ui.add(egui::Label::new(job).wrap_mode(egui::TextWrapMode::Extend));
                            });
                        }
                        None => {
                            let text = RichText::new(p.text.as_deref().unwrap_or_default())
                                .family(FontFamily::Monospace)
                                .size(self.ui_text())
                                .color(c(self.theme.fg));
                            ui.add(egui::Label::new(text).wrap_mode(egui::TextWrapMode::Extend));
                        }
                    }
                });
            }
            Some(Kind::Markdown) if p.blocks.is_some() => {
                // Both ways: a table or a code line wider than the room
                // scrolls instead of widening what holds it (in the pane,
                // the whole window: PRV-73).
                egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
                    if let Some(dy) = scroll {
                        ui.scroll_with_delta(vec2(0.0, dy));
                    }
                    ui.with_layout(egui::Layout::top_down(Align::Min), |ui| {
                        for block in p.blocks.as_deref().unwrap_or_default() {
                            self.markdown_block(ui, block);
                        }
                    });
                });
                let clicked = self.ui_media.md_link.borrow_mut().take();
                if let Some(link) = clicked {
                    let md = p.entry.path.clone();
                    self.md_open_link(link, &md);
                }
            }
            Some(Kind::Archive) if p.archive.is_some() => {
                if let Some(view) = &mut p.archive {
                    self.archive_tree(ui, view, scroll, pane);
                }
            }
            Some(Kind::Pdf | Kind::Office) if !pane && p.doc.is_some() => self.ui_media_pdf(ui, p),
            _ => match p.picture.clone() {
                Some(tex) if p.whole.is_some() => self.closer_picture(ui, p, &tex, area, pane),
                Some(tex) => {
                    // PRV-10: fitted again as the window changes, never enlarged.
                    let ppp = ui.ctx().pixels_per_point();
                    let [w, h] = tex.resolution();
                    let (dw, dh) = pv::drawn_size((w as u32, h as u32), ((area.x * ppp) as u32, (area.y * ppp) as u32));
                    let (rect, _) = ui.allocate_exact_size(area, Sense::hover());
                    let shown = Rect::from_center_size(rect.center(), vec2(dw as f32 / ppp, dh as f32 / ppp));
                    ui.painter()
                        .image(tex.id(), shown, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                }
                None => {
                    // PRV-17, PRV-20, PRV-21: the icon of its kind at 160 × 160.
                    let (rect, _) = ui.allocate_exact_size(area, Sense::hover());
                    let icon = Rect::from_center_size(rect.center() - vec2(0.0, 20.0), vec2(160.0, 160.0));
                    self.file_icon(ui.painter(), icon, &p.entry);
                    if !p.message.is_empty() {
                        let mut job = self.job(&p.message, self.ui_text(), c(self.theme.fg_dim), PLAIN);
                        job.halign = Align::Center;
                        job.wrap.max_width = (rect.width() - 20.0).max(10.0);
                        let g = ui.painter().layout_job(job);
                        ui.painter().galley(pos2(rect.center().x, icon.bottom() + 12.0), g, c(self.theme.fg_dim));
                    }
                }
            },
        }
    }

    /// PRV-62 to 66: a picture to look at closer: the wheel or a pinch
    /// zooms at the pointer, a double click goes to 100 % and back, a drag
    /// moves it, and it turns by quarters. Only the view changes.
    fn closer_picture(&mut self, ui: &mut egui::Ui, p: &mut Preview, tex: &egui::TextureHandle, area: egui::Vec2, pane: bool) {
        let Some(whole) = p.whole else { return };
        let ppp = ui.ctx().pixels_per_point();
        let (rect, response) = ui.allocate_exact_size(area, Sense::click_and_drag());
        let room = (area.x * ppp, area.y * ppp);
        let size = zoom::turned(whole, p.view.turns);
        let fit = zoom::fit_scale(size, room);
        (p.fit, p.room) = (fit, rect);
        let at = response
            .hover_pos()
            .map_or((0.0, 0.0), |q| ((q.x - rect.center().x) * ppp, (q.y - rect.center().y) * ppp));
        if response.hovered() {
            // A notch of the wheel is about 50 points: one step of 1.25.
            let (wheel, pinch) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
            let factor = pinch * (wheel / 225.0).exp();
            if (factor - 1.0).abs() > 1e-4 {
                p.view.zoom_by(factor, at, fit);
            }
        }
        if response.double_clicked() {
            p.view.toggle(at, fit);
        }
        if response.dragged() {
            let d = response.drag_delta();
            p.view.pan = (p.view.pan.0 + d.x * ppp, p.view.pan.1 + d.y * ppp);
        }
        p.view.clamp(size, room, fit);
        let scale = p.view.scale(fit);
        // Drawn upright, then turned about its middle.
        let upright = zoom::turned(whole, 0);
        let middle = rect.center() + vec2(p.view.pan.0, p.view.pan.1) / ppp;
        let mut mesh = egui::Mesh::with_texture(tex.id());
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        mesh.add_rect_with_uv(Rect::from_center_size(middle, vec2(upright.0, upright.1) * scale / ppp), uv, Color32::WHITE);
        if p.view.turns > 0 {
            mesh.rotate(egui::emath::Rot2::from_angle(f32::from(p.view.turns) * std::f32::consts::FRAC_PI_2), middle);
        }
        let painter = ui.painter_at(rect);
        painter.add(mesh);
        // PRV-66: how large, while not fitted.
        if let Some(badge) = p.view.badge() {
            let galley = painter.layout_no_wrap(badge, FontId::proportional(self.scaled(12.0)), c(self.theme.fg));
            let at = rect.right_top() + vec2(-10.0 - galley.size().x, 10.0);
            let back = Rect::from_min_size(at, galley.size()).expand2(vec2(7.0, 3.0));
            painter.rect_filled(back, 6.0, c(self.theme.bg_dark).gamma_multiply(0.85));
            painter.galley(at, galley, c(self.theme.fg));
        }
        let movable = size.0 * scale > room.0 + 0.5 || size.1 * scale > room.1 + 0.5;
        if response.dragged() && movable {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        } else if response.hovered() && movable {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
        }
        // PRV-66: closer than the decoded picture shows, the whole file
        // (as large as a texture may be), once.
        let cap = ui.input(|i| i.max_texture_side).min(16384) as u32;
        let [tw, th] = tex.resolution();
        if !p.full_asked && zoom::needs_full((tw as u32, th as u32), whole, scale, cap) {
            p.full_asked = true;
            self.load_full(ui.ctx(), p.entry.path.clone(), cap, pane);
        }
    }

    /// PRV-66: the picture decoded again up to `cap` a side, for the same
    /// request: if the preview moved on meanwhile, it is for nobody.
    fn load_full(&self, ctx: &egui::Context, path: PathBuf, cap: u32, pane: bool) {
        let (tx, ctx) = (self.ui_media.tx.clone(), ctx.clone());
        let requests = if pane { &self.ui_media.pane_requests } else { &self.ui_media.requests };
        let request = requests.current();
        std::thread::spawn(move || {
            if let Ok((image, _, _)) = pv::image(&path, (cap, cap)) {
                let loaded = Loaded::Full(image);
                if tx.send(Msg::Preview { request, pane, loaded }).is_ok() {
                    ctx.request_repaint();
                }
            }
        });
    }

    /// PRV-33 to 35: the tree of an archive, with its titles.
    fn archive_tree(&mut self, ui: &mut egui::Ui, view: &mut ArchiveView, scroll: Option<f32>, pane: bool) {
        let t = self.theme.clone();
        let (fg, dim) = (c(t.fg), c(t.fg_dim));
        let width = ui.available_width();
        // In a narrow pane the names have the room of the dates.
        let (size_w, date_w) = (90.0, if width < 400.0 { 0.0 } else { 140.0 });
        let name_w = (width - size_w - date_w).max(80.0);
        // The titles: a click sorts.
        let (head, _) = ui.allocate_exact_size(vec2(width, 24.0), Sense::hover());
        let titles = [
            (TreeColumn::Name, "Nombre", head.left(), name_w),
            (TreeColumn::Size, "Tamaño", head.left() + name_w, size_w),
            (TreeColumn::Modified, "Modificado", head.left() + name_w + size_w, date_w),
        ];
        for (column, title, x, w) in titles.into_iter().filter(|t| t.3 > 0.0) {
            let cell = Rect::from_min_size(pos2(x, head.top()), vec2(w, head.height()));
            let resp = ui.interact(cell, ui.scope_id().with(("titulo del comprimido", title)), Sense::click());
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ColumnHeader, true, self.t(title)));
            let color = if resp.hovered() { fg } else { dim };
            let text = self.t(title);
            let room = if column == TreeColumn::Size {
                cell.shrink2(vec2(6.0, 0.0))
            } else {
                cell.shrink2(vec2(6.0, 0.0)).with_max_x(cell.right() - 18.0)
            };
            self.text_in(ui.painter(), room, column == TreeColumn::Size, text, self.ui_text(), color, PLAIN);
            if view.by == column {
                // The arrow of the column sorted by, drawn: down while ascending.
                let m = if column == TreeColumn::Size {
                    pos2(cell.left() + 8.0, cell.center().y)
                } else {
                    pos2(cell.right() - 10.0, cell.center().y)
                };
                let d = if view.descending { -1.0 } else { 1.0 };
                ui.painter().add(egui::Shape::convex_polygon(
                    vec![m + vec2(-4.0, -2.5 * d), m + vec2(4.0, -2.5 * d), m + vec2(0.0, 2.5 * d)],
                    color,
                    Stroke::NONE,
                ));
            }
            if resp.clicked() {
                self.media_act(Act::Sort { column, pane });
            }
        }
        ui.painter().hline(head.x_range(), head.bottom() - 0.5, Stroke::new(1.0, c(t.muted)));

        let mut rows = Vec::new();
        visible_rows(&view.tree.roots, &view.open, 0, &mut rows);
        let row_h = 22f32.max((self.ui_text() * 1.7).round());
        let mut toggle = None;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show_rows(ui, row_h, rows.len(), |ui, range| {
                ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                if let Some(dy) = scroll {
                    ui.scroll_with_delta(vec2(0.0, dy));
                }
                for &(depth, node) in &rows[range] {
                    let (rect, resp) = ui.allocate_exact_size(vec2(width, row_h), Sense::click());
                    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Row, true, node.name.clone()));
                    let p = ui.painter();
                    if resp.hovered() {
                        p.rect_filled(rect, look::radius_small(), alpha(t.fg, 18));
                    }
                    let indent = 16.0 * depth as f32;
                    if node.is_dir {
                        let arrow = Rect::from_center_size(pos2(rect.left() + indent + 8.0, rect.center().y), vec2(16.0, 16.0));
                        self.tree_arrow(ui, arrow, view.open.contains(&node.path), resp.hovered());
                    }
                    let icon = Rect::from_center_size(pos2(rect.left() + indent + 26.0, rect.center().y), vec2(16.0, 16.0));
                    let e = member_entry(node);
                    if !self.icons.paint(p, icon, &kind::icon_names(&e), None) {
                        draw::icon(p, icon, &e, &t);
                    }
                    let name = Rect::from_min_max(pos2(icon.right() + 6.0, rect.top()), pos2(rect.left() + name_w - 4.0, rect.bottom()));
                    self.text_in(p, name, false, &shown_text(ui.ctx(), node.label(), &node.name), self.ui_text(), fg, PLAIN);
                    let size = if node.size < 0 {
                        String::new()
                    } else {
                        format::size(node.size as u64, self.size_iec, self.lang)
                    };
                    let size_cell = Rect::from_min_size(pos2(rect.left() + name_w, rect.top()), vec2(size_w, row_h)).shrink2(vec2(6.0, 0.0));
                    self.text_in(p, size_cell, true, &size, self.ui_text(), dim, PLAIN);
                    let date = if node.mtime == 0 {
                        String::new()
                    } else {
                        format::date(node.mtime, self.dates, self.lang)
                    };
                    let date_cell = Rect::from_min_size(pos2(rect.left() + name_w + size_w, rect.top()), vec2(date_w, row_h)).shrink2(vec2(6.0, 0.0));
                    if date_w > 0.0 {
                        self.text_in(p, date_cell, false, &date, self.ui_text(), dim, PLAIN);
                    }
                    // PRV-37: a double click opens a file; a folder only
                    // opens or closes.
                    if node.is_dir && (resp.clicked() || resp.double_clicked()) {
                        toggle = Some(node.path.clone());
                    } else if !node.is_dir && resp.double_clicked() {
                        self.media_act(Act::Extract {
                            inner: node.path.clone(),
                            pane,
                        });
                    }
                }
            });
        if let Some(path) = toggle {
            if !view.open.remove(&path) {
                view.open.insert(path);
            }
        }
    }

    // ---- Markdown (PRV-39) ----

    /// The format of a run of text, in the window's fonts.
    fn span_format(&self, size: f32, color: Color32, bold: bool, italic: bool, mono: bool) -> TextFormat {
        let face = Face { bold, italic, mono };
        self.job("", size, color, face).sections.first().map(|s| s.format.clone()).unwrap_or_default()
    }

    /// PRV-60: the colour of a piece of code, from the theme's own.
    fn role_color(&self, role: Role) -> Color32 {
        let t = &self.theme;
        c(match role {
            Role::Plain => t.fg,
            Role::Comment => t.fg_dim,
            Role::String => t.green,
            Role::Escape => t.cyan,
            Role::Number | Role::Constant => t.orange,
            Role::Keyword => t.magenta,
            Role::Operator => t.cyan,
            Role::Function => t.blue,
            Role::Type => t.yellow,
            Role::Tag => t.red,
            Role::Attribute => t.yellow,
            Role::Invalid => t.red,
        })
    }

    /// PRV-60: code in colour, in the monospace font; comments in italics.
    fn code_job(&self, pieces: &[Piece], size: f32) -> LayoutJob {
        let mut formats: HashMap<Role, TextFormat> = HashMap::new();
        let mut job = LayoutJob::default();
        for (role, text) in pieces {
            let format = formats
                .entry(*role)
                .or_insert_with(|| self.span_format(size, self.role_color(*role), false, *role == Role::Comment, true))
                .clone();
            job.append(text, 0.0, format);
        }
        job
    }

    /// PRV-39, PRV-61: `base` is the colour of the text; links in the
    /// accent, `code` in its own colour on a tint.
    fn spans_job(&self, spans: &[Span], size: f32, all_bold: bool, width: f32, base: Color32) -> LayoutJob {
        let t = &self.theme;
        let mut job = LayoutJob::default();
        for s in spans {
            let color = if s.link.is_some() {
                c(t.accent)
            } else if s.code {
                c(t.orange)
            } else {
                base
            };
            let mut format = self.span_format(size, color, all_bold || s.bold, s.italic, s.code);
            if s.code {
                format.background = alpha(t.fg, 22);
            }
            if s.strike {
                format.strikethrough = Stroke::new(1.0, color);
            }
            if s.link.is_some() {
                // Links are shown as text, in the accent colour.
                format.underline = Stroke::new(1.0, color);
            }
            job.append(&s.text, 0.0, format);
        }
        job.wrap.max_width = width.max(10.0);
        job
    }

    /// PRV-39: a run of text whose links can be clicked: the hand over a
    /// link, its address as a tip, and the click kept for the end of the
    /// frame.
    fn md_label(&self, ui: &mut egui::Ui, spans: &[Span], size: f32, all_bold: bool, width: f32, base: Color32) {
        let job = self.spans_job(spans, size, all_bold, width, base);
        if spans.iter().all(|s| s.link.is_none()) {
            ui.add(egui::Label::new(job));
            return;
        }
        let galley = ui.painter().layout_job(job);
        let (rect, resp) = ui.allocate_exact_size(galley.size(), Sense::click());
        let text = galley.text().to_string();
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &text));
        let link = resp.hover_pos().and_then(|pos| {
            let at = galley.cursor_from_pos(pos - rect.min).index.0;
            let mut end = 0;
            spans
                .iter()
                .find(|s| {
                    end += s.text.chars().count();
                    at < end
                })?
                .link
                .clone()
        });
        ui.painter().galley(rect.min, galley, c(self.theme.fg));
        if let Some(link) = link {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            let clicked = resp.clicked();
            resp.on_hover_text(&link);
            if clicked {
                *self.ui_media.md_link.borrow_mut() = Some(link);
            }
        }
    }

    /// PRV-39: a clicked link opens in the browser; one with no scheme is
    /// a file next to the Markdown one.
    pub(super) fn md_open_link(&mut self, link: String, md: &Path) {
        let has_scheme = link
            .split_once(':')
            .is_some_and(|(s, _)| s.len() > 1 && s.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c)));
        let target = if has_scheme || link.starts_with('#') {
            link
        } else {
            md.parent()
                .unwrap_or(Path::new("/"))
                .join(link.split('#').next().unwrap_or_default())
                .to_string_lossy()
                .into_owned()
        };
        if target.starts_with('#') {
            return; // a place in the same text
        }
        if self.fake_bin.is_some() {
            self.ui_media.md_opened.push(target);
        } else if let Err(e) = luna_platform::open_uri(&target) {
            self.note = Some(format!("{}: {e}", self.t("No se pudo abrir")));
        }
    }

    /// PRV-39, PRV-61: a block, in the theme's colours.
    fn markdown_block(&self, ui: &mut egui::Ui, block: &Block) {
        let t = &self.theme;
        let width = ui.available_width();
        let text = self.ui_text() + 1.0;
        match block {
            Block::Heading { level, spans } => {
                let (size, color) = match level {
                    1 => (24.0, t.accent),
                    2 => (20.0, t.blue),
                    3 => (17.0, t.cyan),
                    4 => (15.0, t.green),
                    5 => (14.0, t.yellow),
                    _ => (14.0, t.magenta),
                };
                ui.add_space(if *level <= 2 { 8.0 } else { 4.0 });
                self.md_label(ui, spans, size, true, width, c(color));
                if *level <= 2 {
                    // The first two levels underlined, as GitHub does.
                    let y = ui.cursor().top() + 2.0;
                    let x = ui.max_rect().x_range();
                    ui.painter().hline(x, y, Stroke::new(1.0, alpha(color, 90)));
                    ui.add_space(6.0);
                }
            }
            Block::Paragraph(spans) => {
                self.md_label(ui, spans, text, false, width, c(t.fg));
            }
            Block::Code { lang, text: code, pieces } => {
                egui::Frame::NONE
                    .fill(alpha(t.fg, 14))
                    .stroke(Stroke::new(1.0, alpha(t.fg, 24)))
                    .corner_radius(look::radius_small())
                    .inner_margin(10)
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        if !lang.is_empty() {
                            // The language, small, in the corner.
                            let r = ui.max_rect();
                            ui.painter().text(
                                r.right_top() + vec2(0.0, -4.0),
                                Align2::RIGHT_TOP,
                                lang,
                                FontId::proportional(self.ui_text() - 2.0),
                                c(t.fg_dim),
                            );
                        }
                        if pieces.is_empty() {
                            let code = RichText::new(code.trim_end_matches('\n'))
                                .family(FontFamily::Monospace)
                                .size(self.ui_text())
                                .color(c(t.fg));
                            ui.add(egui::Label::new(code).wrap_mode(egui::TextWrapMode::Extend));
                        } else {
                            let job = self.code_job(pieces, self.ui_text());
                            ui.add(egui::Label::new(job).wrap_mode(egui::TextWrapMode::Extend));
                        }
                    });
            }
            Block::List { start, items } => {
                for (i, item) in items.iter().enumerate() {
                    let (task, blocks) = match item.split_first() {
                        Some((Block::Task(done), rest)) => (Some(*done), rest),
                        _ => (None, item.as_slice()),
                    };
                    ui.horizontal_top(|ui| {
                        let (mark_rect, _) = ui.allocate_exact_size(vec2(22.0, text * 1.3), Sense::hover());
                        let p = ui.painter();
                        match (task, start) {
                            (Some(done), _) => {
                                // PRV-61: a box, ticked in the accent.
                                let b = Rect::from_center_size(mark_rect.left_center() + vec2(7.0, 0.0), vec2(12.0, 12.0));
                                if done {
                                    p.rect_filled(b, 3.0, c(t.accent));
                                    let tick = [
                                        b.left_center() + vec2(2.5, 0.0),
                                        b.center_bottom() + vec2(-1.0, -3.0),
                                        b.right_top() + vec2(-2.5, 3.0),
                                    ];
                                    p.line(tick.to_vec(), Stroke::new(1.8, c(t.accent_text)));
                                } else {
                                    p.rect_stroke(b, 3.0, Stroke::new(1.3, c(t.fg_dim)), egui::StrokeKind::Inside);
                                }
                            }
                            (None, Some(n)) => {
                                p.text(
                                    mark_rect.left_center(),
                                    Align2::LEFT_CENTER,
                                    format!("{}.", n + i as u64),
                                    FontId::proportional(text),
                                    c(t.accent),
                                );
                            }
                            (None, None) => {
                                p.circle_filled(mark_rect.left_center() + vec2(6.0, 0.0), 2.6, c(t.accent));
                            }
                        }
                        ui.vertical(|ui| {
                            for b in blocks {
                                self.markdown_block(ui, b);
                            }
                        });
                    });
                }
            }
            Block::Task(_) => {} // drawn by its list
            Block::Quote(blocks) => {
                let shown = egui::Frame::NONE
                    .fill(alpha(t.accent, 16))
                    .corner_radius(look::radius_small())
                    .inner_margin(egui::Margin {
                        left: 14,
                        right: 8,
                        top: 6,
                        bottom: 6,
                    })
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        for b in blocks {
                            self.markdown_block(ui, b);
                        }
                    });
                let r = shown.response.rect;
                ui.painter().vline(r.left() + 2.0, r.y_range(), Stroke::new(3.0, c(t.accent)));
            }
            Block::Table { head, rows } => {
                // Each cell wraps at its share of the room, never under
                // 120 px: a long cell makes a tall row, not a wide table.
                let columns = head.len().max(rows.iter().map(Vec::len).max().unwrap_or(0)).max(1);
                let cell_w = ((width - 16.0 * (columns - 1) as f32) / columns as f32).max(120.0);
                egui::Grid::new(ui.next_auto_id()).striped(true).spacing(vec2(16.0, 6.0)).show(ui, |ui| {
                    for cell in head {
                        self.md_label(ui, cell, self.ui_text(), true, cell_w, c(t.accent));
                    }
                    ui.end_row();
                    for row in rows {
                        for cell in row {
                            self.md_label(ui, cell, self.ui_text(), false, cell_w, c(t.fg));
                        }
                        ui.end_row();
                    }
                });
            }
            Block::Rule => {
                ui.add_space(4.0);
                let y = ui.cursor().top();
                ui.painter().hline(ui.max_rect().x_range(), y, Stroke::new(1.0, alpha(t.fg, 50)));
                ui.add_space(8.0);
            }
        }
    }
}
