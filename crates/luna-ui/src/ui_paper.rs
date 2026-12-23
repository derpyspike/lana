//! Paperless-ngx in the window (PLX): `paperless:///…` as places, what may
//! be done there, its dialog, and the bar with its search.
//!
//! Part of `App` (see `app.rs`). A document is an item whose path is where
//! it is, or will be, in Lana's cache: it is brought when something needs
//! it. An act that needs documents not here yet waits for them in `held`.

use super::*;
use luna_core::paperless::{self as core, Doc, Kind as By, Place};
use luna_platform::paperless::{self as server, Client, Trouble};
use luna_platform::secrets;
use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::Mutex;

#[cfg(test)]
#[path = "ui_paper_tests.rs"]
mod tests;

const ADDRESS: &str = "paperless/address";
/// PLX-06: a selection of up to this many is brought as it is made, so
/// that it can be dragged to another program.
const AHEAD: usize = 5;

/// What the listing threads learn, for every panel.
#[derive(Default)]
struct Known {
    docs: HashMap<PathBuf, Doc>,
    names: HashMap<(By, u64), String>,
}

/// What waits for its documents.
enum Then {
    Act(Box<super::Act>, Vec<PathBuf>),
    CopyTo(Vec<PathBuf>, PathBuf),
    /// Nothing: they were brought ahead.
    Nothing,
}

enum Done {
    Connected(Result<Arc<Client>, Trouble>, Option<String>),
    Fetched(Then, Vec<PathBuf>, Option<Trouble>),
    Thumb(PathBuf, Option<egui::ColorImage>),
    Sent(usize, Vec<String>),
}

struct Dialog {
    address: String,
    token: String,
    busy: bool,
    error: Option<String>,
    fresh: bool,
}

pub(super) struct State {
    /// Shared with the listing threads: made by the first that needs it.
    client: Arc<Mutex<Option<Arc<Client>>>>,
    known: Arc<Mutex<Known>>,
    dialog: Option<Dialog>,
    search: String,
    coming: HashSet<PathBuf>,
    ahead: Vec<PathBuf>,
    /// PLX-07: asked before anything is sent.
    sending: Option<(Vec<PathBuf>, Option<u64>)>,
    pictures: RefCell<HashMap<PathBuf, Option<egui::TextureHandle>>>,
    asked: Sender<Doc>,
    /// The thread of the pictures starts with the first place shown.
    asks: Option<Receiver<Doc>>,
    /// The tests' own cache.
    pub(super) cache: Option<PathBuf>,
    tidied: bool,
    tx: Sender<Done>,
    rx: Receiver<Done>,
}

impl Default for State {
    fn default() -> State {
        let (tx, rx) = channel();
        let (asked, asks) = channel();
        State {
            client: Arc::default(),
            known: Arc::default(),
            dialog: None,
            search: String::new(),
            coming: HashSet::new(),
            ahead: Vec::new(),
            sending: None,
            pictures: RefCell::default(),
            asked,
            asks: Some(asks),
            cache: None,
            tidied: false,
            tx,
            rx,
        }
    }
}

pub(super) enum Act {
    Dialog,
    Forget,
    Go(Place),
}

fn place(path: &Path) -> Option<Place> {
    Place::parse(path.to_str()?)
}

/// The client in use, or one with the token of the keyring.
fn client_for(slot: &Mutex<Option<Arc<Client>>>, address: &str, cache: &Path) -> Result<Arc<Client>, Trouble> {
    if let Some(client) = slot.lock().ok().and_then(|c| c.clone()) {
        return Ok(client);
    }
    let token = secrets::get(address).map_err(|e| Trouble("No se pudo leer el llavero", e))?;
    let token = token.ok_or(Trouble("Falta el token de Paperless: vuelve a conectar", String::new()))?;
    let client = Arc::new(Client::new(address, &token, cache.to_owned()));
    if let Ok(mut slot) = slot.lock() {
        *slot = Some(client.clone());
    }
    Ok(client)
}

fn say(lang: Lang, t: &Trouble) -> String {
    let text = luna_core::i18n::tr(lang, t.0);
    // The keyring's own words are texts of ours too.
    let why = match t.1.as_str() {
        secrets::NONE => luna_core::i18n::tr(lang, secrets::NONE),
        why => why,
    };
    if why.is_empty() {
        text.to_string()
    } else {
        format!("{text}: {why}")
    }
}

fn item(name: &str, path: PathBuf, is_dir: bool) -> Entry {
    Entry {
        name: name.into(),
        path,
        is_dir,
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

fn folder(name: &str, to: Place, items: Option<u64>) -> Entry {
    Entry {
        items,
        ..item(name, PathBuf::from(to.uri()), true)
    }
}

/// PLX-03: the items of a place.
fn list(client: &Client, place: &Place, known: &Mutex<Known>, lang: Lang) -> Result<Vec<Entry>, Trouble> {
    let t = |es| luna_core::i18n::tr(lang, es);
    let learn = |by: By| -> Result<Vec<core::Named>, Trouble> {
        let all = client.named(by)?;
        if let Ok(mut known) = known.lock() {
            known.names.extend(all.iter().map(|n| ((by, n.id), n.name.clone())));
        }
        Ok(all)
    };
    match place {
        Place::Root => {
            client.check()?;
            let lists = By::ALL.map(|k| folder(k.name(lang), Place::List(k), None));
            let mut all = vec![
                folder(t("Bandeja de entrada"), Place::Inbox, None),
                folder(t("Todos los documentos"), Place::All, None),
            ];
            all.extend(lists);
            Ok(all)
        }
        Place::List(by) => Ok(learn(*by)?.into_iter().map(|n| folder(&n.name, Place::Of(*by, n.id), Some(n.count))).collect()),
        _ => {
            learn(By::Type)?; // for the Type column
            if let Place::Of(by @ (By::Tag | By::Correspondent), id) = place {
                // Its name, when it was come to straight.
                if known.lock().is_ok_and(|k| !k.names.contains_key(&(*by, *id))) {
                    learn(*by)?;
                }
            }
            let docs = client.docs(place)?;
            let mut known = known.lock().unwrap_or_else(|e| e.into_inner());
            Ok(docs
                .into_iter()
                .map(|doc| {
                    let path = client.place_of(&doc);
                    let e = Entry {
                        mtime: core::day(&doc.created),
                        size: std::fs::metadata(&path).ok().map(|m| m.len()),
                        ..item(&doc.file_name, path.clone(), false)
                    };
                    known.docs.insert(path, doc);
                    e
                })
                .collect())
        }
    }
}

/// Brings a document that is not here, for the threads that read files.
#[derive(Clone)]
pub(super) struct Bring {
    client: Arc<Mutex<Option<Arc<Client>>>>,
    known: Arc<Mutex<Known>>,
}

impl Bring {
    pub(super) fn bring(&self, path: &Path) -> Result<(), Trouble> {
        let doc = self.known.lock().ok().and_then(|k| k.docs.get(path).cloned());
        let client = self.client.lock().ok().and_then(|c| c.clone());
        if let (Some(doc), Some(client)) = (doc, client) {
            client.fetch(&doc)?;
        }
        Ok(())
    }
}

impl App {
    pub(super) fn ui_paper_here(&self) -> bool {
        self.path.to_str().is_some_and(|p| p.starts_with("paperless://"))
    }

    fn ui_paper_place(&self) -> Option<Place> {
        place(&self.path)
    }

    pub(super) fn ui_paper_is_place(path: &Path) -> bool {
        place(path).is_some()
    }

    fn ui_paper_address(&self) -> Option<String> {
        self.settings.get(ADDRESS).and_then(core::address)
    }

    fn ui_paper_cache(&self) -> Option<PathBuf> {
        match self.fake_bin {
            Some(_) => self.ui_paper.cache.clone(),
            None => server::cache_root(),
        }
    }

    /// A document of Paperless, here or not yet.
    pub(super) fn ui_paper_doc(&self, path: &Path) -> bool {
        self.ui_paper_cache().is_some_and(|root| path.starts_with(root))
    }

    pub(super) fn ui_paper_bring(&self) -> Bring {
        Bring {
            client: self.ui_paper.client.clone(),
            known: self.ui_paper.known.clone(),
        }
    }

    // ---- as a place ----

    /// PLX-03: listed on a thread, as a folder. `false` when it is not one.
    pub(super) fn ui_paper_request(&mut self, ctx: &egui::Context, path: &Path) -> bool {
        let Some(place) = place(path) else { return false };
        self.free = None;
        let (Some(address), Some(cache)) = (self.ui_paper_address(), self.ui_paper_cache()) else {
            self.loading = false;
            self.error = Some(self.t("Todavía no hay ningún Paperless-ngx conectado.").to_string());
            self.ui_paper_open_dialog();
            return true;
        };
        if !std::mem::replace(&mut self.ui_paper.tidied, true) {
            let cache = cache.clone();
            std::thread::spawn(move || server::tidy(&cache));
        }
        self.ui_paper_pictures(ctx);
        let (generation, tx, ctx) = (self.generation, self.tx.clone(), ctx.clone());
        let (slot, known, lang, path) = (self.ui_paper.client.clone(), self.ui_paper.known.clone(), self.lang, path.to_owned());
        std::thread::spawn(move || {
            let started = Instant::now();
            let result = client_for(&slot, &address, &cache).and_then(|client| list(&client, &place, &known, lang));
            let sent = tx.send(Msg::Listed {
                generation,
                path,
                result: result.map_err(|e| say(lang, &e)),
                took: started.elapsed(),
            });
            if sent.is_ok() {
                ctx.request_repaint();
            }
        });
        true
    }

    pub(super) fn ui_paper_name(&self, path: &Path) -> Option<String> {
        Some(match place(path)? {
            Place::Root => "Paperless".to_string(),
            Place::Inbox => self.t("Bandeja de entrada").to_string(),
            Place::All => self.t("Todos los documentos").to_string(),
            Place::List(by) => by.name(self.lang).to_string(),
            Place::Of(by, id) => {
                let known = self.ui_paper.known.lock().ok()?;
                known.names.get(&(by, id)).cloned().unwrap_or_else(|| by.name(self.lang).to_string())
            }
            Place::Search(text) => format!("«{text}»"),
        })
    }

    pub(super) fn ui_paper_up(&self) -> Option<PathBuf> {
        match self.ui_paper_place()?.parent() {
            Some(up) => Some(PathBuf::from(up.uri())),
            None => self.home.clone(),
        }
    }

    /// The Type column says the type Paperless gives it.
    pub(super) fn ui_paper_type(&self, e: &Entry) -> Option<String> {
        if !self.ui_paper_here() || e.is_dir {
            return None;
        }
        let known = self.ui_paper.known.lock().ok()?;
        let kind = known.docs.get(&e.path)?.kind?;
        known.names.get(&(By::Type, kind)).cloned()
    }

    // ---- pictures ----

    /// PLX-04: one thread asks for them, the last asked for first.
    fn ui_paper_pictures(&mut self, ctx: &egui::Context) {
        let Some(asks) = self.ui_paper.asks.take() else { return };
        let (slot, tx, ctx) = (self.ui_paper.client.clone(), self.ui_paper.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            while let Ok(first) = asks.recv() {
                let mut waiting = vec![first];
                while let Some(doc) = {
                    waiting.extend(asks.try_iter());
                    waiting.pop()
                } {
                    let Some(client) = slot.lock().ok().and_then(|c| c.clone()) else { continue };
                    let image = client
                        .thumb(doc.id)
                        .ok()
                        .and_then(|bytes| luna_media::decode::load_bytes(&bytes, 512, 512).ok());
                    let image = image
                        .map(|l| l.image)
                        .map(|i| egui::ColorImage::from_rgba_unmultiplied([i.width as usize, i.height as usize], &i.rgba));
                    if tx.send(Done::Thumb(client.place_of(&doc), image)).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
            }
        });
    }

    /// The server's picture of a document; `None`, not one of its documents.
    pub(super) fn ui_paper_icon(&self, p: &Painter, rect: Rect, e: &Entry, paint: &dyn Fn(&Painter, Rect, &egui::TextureHandle)) -> Option<bool> {
        if e.is_dir || !self.ui_paper_doc(&e.path) {
            return None;
        }
        let mut pictures = self.ui_paper.pictures.borrow_mut();
        match pictures.get(&e.path) {
            Some(Some(texture)) => {
                paint(p, rect, texture);
                return Some(true);
            }
            Some(None) => {}
            None => {
                let doc = self.ui_paper.known.lock().ok().and_then(|k| k.docs.get(&e.path).cloned());
                if let Some(doc) = doc {
                    pictures.insert(e.path.clone(), None);
                    let _ = self.ui_paper.asked.send(doc);
                }
            }
        }
        Some(false)
    }

    // ---- what is done there ----

    /// PLX-05: brings what is not here and then does `then`.
    fn ui_paper_fetch(&mut self, ctx: &egui::Context, paths: Vec<PathBuf>, then: Then) {
        self.ui_paper.coming.extend(paths.iter().cloned());
        if !matches!(then, Then::Nothing) {
            self.note = Some(self.t("Descargando de Paperless…").to_string());
        }
        let (bring, tx, ctx) = (self.ui_paper_bring(), self.ui_paper.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let trouble = paths.iter().find_map(|p| bring.bring(p).err());
            if tx.send(Done::Fetched(then, paths, trouble)).is_ok() {
                ctx.request_repaint();
            }
        });
    }

    pub(super) fn ui_paper_missing(&self, paths: &[PathBuf]) -> Vec<PathBuf> {
        paths.iter().filter(|p| self.ui_paper_doc(p) && !p.is_file()).cloned().collect()
    }

    /// PLX-06, PLX-09: an act in a place of Paperless: done, held until its
    /// documents are here, or not for here at all.
    pub(super) fn ui_paper_take(&mut self, ctx: &egui::Context, act: super::Act) -> Option<super::Act> {
        use super::Act as A;
        if !self.ui_paper_here() {
            return Some(act);
        }
        let act = match act {
            A::Cut => A::Copy, // nothing leaves the server
            A::Paste => {
                if let Some((files, _)) = self.pasting() {
                    self.ui_paper_offer(files, None);
                }
                return None;
            }
            act => act,
        };
        let needs = match &act {
            A::UiOpen(o) if !o.for_documents() => {
                self.note = Some(self.t("Eso no se puede hacer en Paperless desde aquí.").to_string());
                return None;
            }
            // Entered in every view: the tree and the columns list folders.
            A::Open(e) if e.is_dir => {
                self.go(ctx, e.path.clone());
                return None;
            }
            A::Choose(path) if place(path).is_some() => {
                self.go(ctx, path.clone());
                return None;
            }
            A::Open(e) if !self.selection.contains(&e.path) => vec![e.path.clone()],
            A::Open(_) | A::OpenSelected | A::OpenInTabs | A::Copy | A::CopyPaths | A::UiOpen(_) => {
                self.selected().into_iter().filter(|e| !e.is_dir).map(|e| e.path).collect()
            }
            A::SelectAll | A::Invert | A::Reload | A::NewTab(_) | A::OpenInOther(_) | A::Choose(_) => return Some(act),
            A::Undo | A::Redo | A::UiMedia(_) | A::UiSync(_) | A::UiRemote(_) | A::UiPaper(_) => return Some(act),
            A::UiPlaces(p) if p.for_paperless() => return Some(act),
            _ => {
                self.note = Some(self.t("Eso no se puede hacer en Paperless desde aquí.").to_string());
                return None;
            }
        };
        let missing = self.ui_paper_missing(&needs);
        if missing.is_empty() {
            return Some(act);
        }
        self.ui_paper_fetch(ctx, missing, Then::Act(Box::new(act), needs));
        None
    }

    /// Things let go: on Paperless they are sent, from it they are copied.
    /// `false` when it has nothing to do with it.
    pub(super) fn ui_paper_dropped(&mut self, ctx: &egui::Context, paths: &[PathBuf], folder: &Path) -> bool {
        let from_here = paths.iter().any(|p| self.ui_paper_doc(p) || place(p).is_some());
        if let Some(to) = place(folder) {
            if !from_here {
                let tag = match to {
                    Place::Of(By::Tag, id) => Some(id),
                    _ => None,
                };
                self.ui_paper_offer(paths.to_vec(), tag);
            }
            return true;
        }
        if !from_here {
            return false;
        }
        if self.trash.as_deref().is_some_and(|t| folder.starts_with(t)) || !folder.is_dir() {
            self.note = Some(self.t("Eso no se puede hacer en Paperless desde aquí.").to_string());
            return true;
        }
        let docs: Vec<PathBuf> = paths.iter().filter(|p| self.ui_paper_doc(p)).cloned().collect();
        if docs.is_empty() {
            self.note = Some(self.t("Eso no se puede hacer en Paperless desde aquí.").to_string());
            return true; // a tag, not a document
        }
        let missing = self.ui_paper_missing(&docs);
        self.ui_paper_fetch(ctx, missing, Then::CopyTo(docs, folder.to_owned()));
        true
    }

    /// PLX-06: a copy of a document is an ordinary file: it can be written.
    pub(super) fn ui_paper_job_over(&self, out: &Outcome) {
        for d in out.done.iter().filter(|d| self.ui_paper_doc(&d.from) && !self.ui_paper_doc(&d.to)) {
            if let Ok(mode) = std::fs::metadata(&d.to).map(|m| m.permissions()) {
                #[cfg(unix)]
                let mode = {
                    use std::os::unix::fs::PermissionsExt as _;
                    std::fs::Permissions::from_mode(mode.mode() | 0o200)
                };
                #[cfg(not(unix))]
                let mode = {
                    let mut mode = mode;
                    #[allow(clippy::permissions_set_readonly_false)]
                    mode.set_readonly(false);
                    mode
                };
                let _ = std::fs::set_permissions(&d.to, mode);
            }
        }
    }

    /// PLX-07: asks before sending: what is sent cannot be undone here.
    fn ui_paper_offer(&mut self, paths: Vec<PathBuf>, tag: Option<u64>) {
        let tag = tag.or(match self.ui_paper_place() {
            Some(Place::Of(By::Tag, id)) => Some(id),
            _ => None,
        });
        let files: Vec<PathBuf> = paths.into_iter().filter(|p| p.is_file() && !self.ui_paper_doc(p)).collect();
        if files.is_empty() {
            self.note = Some(self.t("A Paperless solo se pueden subir archivos, no carpetas.").to_string());
        } else {
            self.ui_paper.sending = Some((files, tag));
        }
    }

    fn ui_paper_send(&mut self, ctx: &egui::Context, files: Vec<PathBuf>, tag: Option<u64>) {
        let Some(client) = self.ui_paper.client.lock().ok().and_then(|c| c.clone()) else {
            return;
        };
        self.note = Some(self.t("Subiendo a Paperless…").to_string());
        let (tx, ctx, lang) = (self.ui_paper.tx.clone(), ctx.clone(), self.lang);
        std::thread::spawn(move || {
            let mut errors = Vec::new();
            for file in &files {
                let done = client.upload(file, tag).and_then(|task| client.wait(&task, &|| false));
                if let Err(e) = done {
                    let name = file.file_name().unwrap_or_default().to_string_lossy();
                    errors.push(format!("«{name}»: {}", say(lang, &e)));
                }
            }
            if tx.send(Done::Sent(files.len() - errors.len(), errors)).is_ok() {
                ctx.request_repaint();
            }
        });
    }

    pub(super) fn ui_paper_act(&mut self, ctx: &egui::Context, act: Act) {
        match act {
            Act::Dialog => self.ui_paper_open_dialog(),
            Act::Go(place) => self.go(ctx, PathBuf::from(place.uri())),
            Act::Forget => {
                let Some(address) = self.ui_paper_address() else { return };
                self.settings.remove(ADDRESS);
                self.save_settings();
                self.ui_paper_clear();
                if self.fake_bin.is_none() {
                    let (tx, ctx) = (self.ui_paper.tx.clone(), ctx.clone());
                    std::thread::spawn(move || {
                        if let Err(e) = secrets::remove(&address) {
                            let _ = tx.send(Done::Sent(0, vec![e]));
                            ctx.request_repaint();
                        }
                    });
                }
                if self.ui_paper_here() {
                    if let Some(home) = self.home.clone() {
                        self.go(ctx, home);
                    }
                }
            }
        }
    }

    fn ui_paper_clear(&mut self) {
        if let Ok(mut client) = self.ui_paper.client.lock() {
            *client = None;
        }
        if let Ok(mut known) = self.ui_paper.known.lock() {
            *known = Known::default();
        }
        self.ui_paper.pictures.borrow_mut().clear();
    }

    pub(super) fn ui_paper_poll(&mut self, ctx: &egui::Context) {
        while let Ok(done) = self.ui_paper.rx.try_recv() {
            match done {
                Done::Connected(Ok(client), kept) => {
                    self.ui_paper_clear();
                    self.settings.set(ADDRESS, &client.address);
                    self.save_settings();
                    if let Ok(mut slot) = self.ui_paper.client.lock() {
                        *slot = Some(client);
                    }
                    self.ui_paper.dialog = None;
                    self.go(ctx, PathBuf::from(Place::Root.uri()));
                    // It works now, but will be asked for the next time.
                    self.note = kept.map(|why| say(self.lang, &Trouble("El token no se pudo guardar en el llavero", why)));
                }
                Done::Connected(Err(e), _) => {
                    let text = say(self.lang, &e);
                    if let Some(d) = &mut self.ui_paper.dialog {
                        d.busy = false;
                        d.error = Some(text);
                    }
                }
                Done::Fetched(then, paths, trouble) => {
                    self.ui_paper.coming.retain(|p| !paths.contains(p));
                    for e in self.listed.iter_mut().chain(self.shown.iter_mut()).filter(|e| paths.contains(&e.path)) {
                        e.size = std::fs::metadata(&e.path).ok().map(|m| m.len());
                    }
                    if matches!(then, Then::Nothing) {
                        continue;
                    }
                    self.note = trouble.as_ref().map(|t| say(self.lang, t));
                    if trouble.is_some() {
                        continue;
                    }
                    match then {
                        Then::Act(act, needs) => {
                            // Only if it is still what is chosen.
                            let chosen: Vec<PathBuf> = self.selected().into_iter().filter(|e| !e.is_dir).map(|e| e.path).collect();
                            if self.ui_paper_here() && (chosen == needs || matches!(*act, super::Act::Open(_))) {
                                self.acts.push(*act);
                            }
                        }
                        Then::CopyTo(sources, dest) => {
                            let request = Request {
                                kind: Kind::Copy,
                                sources,
                                dest,
                                lang: self.lang,
                                exact: Vec::new(),
                            };
                            self.start_job(ctx, request, Purpose::Plain);
                        }
                        Then::Nothing => {}
                    }
                }
                Done::Thumb(path, image) => {
                    let texture = image.map(|i| ctx.load_texture(path.to_string_lossy(), i, egui::TextureOptions::LINEAR));
                    self.ui_paper.pictures.borrow_mut().insert(path, texture);
                }
                Done::Sent(sent, errors) => {
                    self.note = match sent {
                        0 => None,
                        1 => Some(self.t("1 archivo está en Paperless.").to_string()),
                        n => Some(self.t("%1 archivos están en Paperless.").replace("%1", &n.to_string())),
                    };
                    if !errors.is_empty() {
                        self.problems = errors;
                    }
                    if self.ui_paper_here() {
                        self.refresh(ctx);
                    }
                }
            }
        }
        // PLX-06: a small selection is brought as it is made.
        if self.ui_paper_here() {
            let chosen: Vec<PathBuf> = self.selection.paths().cloned().collect();
            if chosen != self.ui_paper.ahead && !ctx.input(|i| i.pointer.any_down()) {
                self.ui_paper.ahead = chosen.clone();
                let mut missing = self.ui_paper_missing(&chosen);
                missing.retain(|p| !self.ui_paper.coming.contains(p));
                if !missing.is_empty() && missing.len() <= AHEAD {
                    self.ui_paper_fetch(ctx, missing, Then::Nothing);
                }
            }
        }
    }

    // ---- drawing ----

    /// PLX-09: the menu of its items has only what can be done with them.
    pub(super) fn ui_paper_item_menu(&mut self, ui: &mut egui::Ui) -> bool {
        if !self.ui_paper_here() {
            return false;
        }
        let paths: Vec<PathBuf> = self.selection.paths().cloned().collect();
        let folders = paths.iter().any(|p| place(p).is_some());
        let ready = !folders && self.ui_open_open_row(ui);
        if !ready && self.menu_row(ui, "open", self.t("Abrir"), "Intro", true) {
            self.acts.push(super::Act::OpenSelected);
        }
        if let ([one], true) = (paths.as_slice(), folders) {
            if self.menu_row(ui, "newtab", self.t("Abrir en pestaña nueva"), "Ctrl+Intro", true) {
                self.acts.push(super::Act::NewTab(one.clone()));
            }
            if self.menu_row(ui, "split", self.t("Abrir en el otro panel"), "", true) {
                self.acts.push(super::Act::OpenInOther(one.clone()));
            }
        }
        self.menu_line(ui);
        if self.menu_row(ui, "copy", self.t("Copiar"), "Ctrl+C", !folders) {
            self.acts.push(super::Act::Copy);
        }
        true
    }

    /// The same for the empty part of the view.
    pub(super) fn ui_paper_folder_menu(&mut self, ui: &mut egui::Ui) -> bool {
        if !self.ui_paper_here() {
            return false;
        }
        let files = self.clip.is_some() || self.system_clip.as_mut().is_some_and(|clip| !clip.files().is_empty());
        if self.menu_row(ui, "paste", self.t("Subir a Paperless"), "Ctrl+V", files) {
            self.acts.push(super::Act::Paste);
        }
        self.menu_line(ui);
        if self.menu_row(ui, "refresh", self.t("Recargar"), "F5", true) {
            self.acts.push(super::Act::Reload);
        }
        if self.menu_row(ui, "check", self.t("Seleccionar todo"), "Ctrl+A", true) {
            self.acts.push(super::Act::SelectAll);
        }
        true
    }

    /// PLX-10: over its places: the search of Paperless itself.
    pub(super) fn ui_paper_bar(&mut self, ui: &mut egui::Ui) {
        if !self.ui_paper_here() {
            return;
        }
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
        let field = Rect::from_min_size(rect.left_top() + vec2(8.0, 4.0), vec2((rect.width() - 16.0).min(420.0), 26.0));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(field));
        self.dialog_style(&mut child);
        let hint = self.t("Buscar en los documentos de Paperless…");
        let edit = egui::TextEdit::singleline(&mut self.ui_paper.search)
            .hint_text(hint)
            .desired_width(field.width());
        let resp = child.add(edit);
        ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, c(self.theme.muted)));
        if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            let text = self.ui_paper.search.trim().to_string();
            let to = if text.is_empty() { Place::Root } else { Place::Search(text) };
            self.acts.push(super::Act::UiPaper(Act::Go(to)));
        }
    }

    /// Under «Red», once connected.
    pub(super) fn ui_paper_sidebar(&mut self, ui: &mut egui::Ui, target: &mut Option<PathBuf>) {
        if self.ui_paper_address().is_none() {
            return;
        }
        let path = PathBuf::from(Place::Root.uri());
        let tip = self.ui_paper_address().unwrap_or_default();
        let (row, _) = self.ui_remote_row(ui, "x-office-document-symbolic", "documents", "Paperless", self.ui_paper_here(), &tip, false);
        egui::Popup::context_menu(&row).show(|ui| {
            self.menu_size(ui);
            if self.menu_row(ui, "newtab", self.t("Abrir en pestaña nueva"), "", true) {
                self.acts.push(super::Act::NewTab(path.clone()));
            }
            self.menu_line(ui);
            if self.menu_row(ui, "edit", self.t("Cambiar la conexión…"), "", true) {
                self.acts.push(super::Act::UiPaper(Act::Dialog));
            }
            if self.menu_row(ui, "close", self.t("Olvidar este Paperless"), "", true) {
                self.acts.push(super::Act::UiPaper(Act::Forget));
            }
        });
        if row.clicked() {
            *target = Some(path);
        }
    }

    fn ui_paper_open_dialog(&mut self) {
        self.ui_paper.dialog = Some(Dialog {
            address: self.ui_paper_address().unwrap_or_default(),
            token: String::new(),
            busy: false,
            error: None,
            fresh: true,
        });
    }

    pub(super) fn ui_paper_keys(&self) -> bool {
        self.ui_paper.dialog.is_some() || self.ui_paper.sending.is_some()
    }

    pub(super) fn ui_paper_windows(&mut self, ctx: &egui::Context) {
        self.ui_paper_confirm(ctx);
        self.ui_paper_dialog(ctx);
    }

    fn ui_paper_confirm(&mut self, ctx: &egui::Context) {
        let Some((files, tag)) = self.ui_paper.sending.take() else { return };
        let mut answer = None;
        egui::Modal::new(egui::Id::unique("subir-paperless"))
            .frame(self.dialog_frame())
            .show(ctx, |ui| {
                self.dialog_style(ui);
                ui.set_width(420.0);
                let what = match files.as_slice() {
                    [one] => format!("«{}»", one.file_name().unwrap_or_default().to_string_lossy()),
                    more => format!("{} {}", more.len(), self.t("elementos")),
                };
                ui.add(egui::Label::new(self.t("¿Subir %1 a Paperless?").replace("%1", &what)).wrap());
                let to = tag.and_then(|id| self.ui_paper_name(Path::new(&Place::Of(By::Tag, id).uri())));
                if let Some(tag) = to {
                    ui.label(self.t("Con la etiqueta «%1».").replace("%1", &tag));
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button(self.t("Subir a Paperless")).clicked() {
                        answer = Some(true);
                    }
                    if ui.button(self.t("Cancelar")).clicked() {
                        answer = Some(false);
                    }
                });
                ui.input(|i| {
                    if i.key_pressed(Key::Escape) {
                        answer = Some(false);
                    } else if i.key_pressed(Key::Enter) && answer.is_none() {
                        answer = Some(true);
                    }
                });
            });
        match answer {
            Some(true) => self.ui_paper_send(ctx, files, tag),
            Some(false) => {}
            None => self.ui_paper.sending = Some((files, tag)),
        }
    }

    /// PLX-01.
    fn ui_paper_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.ui_paper.dialog.take() else { return };
        let token_id = egui::Id::unique("paperless-token");
        let (mut connect, mut close) = (false, false);
        egui::Modal::new(egui::Id::unique("conectar-paperless"))
            .frame(self.dialog_frame())
            .show(ctx, |ui| {
                self.dialog_style(ui);
                ui.set_width(440.0);
                ui.label(RichText::new(self.t("Conectar con Paperless-ngx")).size(self.scaled(15.0)).strong());
                ui.add_space(6.0);
                ui.label(self.t("Dirección:"));
                let field = egui::TextEdit::singleline(&mut d.address)
                    .hint_text("https://paperless.ejemplo.org")
                    .desired_width(420.0);
                let field = ui.add_enabled(!d.busy, field);
                if std::mem::take(&mut d.fresh) {
                    field.request_focus();
                }
                ui.label(self.t("Token de la API (en Paperless: Mi perfil):"));
                ui.add_enabled(
                    !d.busy,
                    egui::TextEdit::singleline(&mut d.token).id(token_id).password(true).desired_width(420.0),
                );
                ui.add(egui::Label::new(RichText::new(self.t("Se guarda en el llavero del sistema.")).color(c(self.theme.fg_dim))).wrap());
                if core::address(&d.address).is_some_and(|a| core::in_the_clear(&a)) {
                    let text = self.t("Sin https, cualquiera en esa red puede leer el token y los documentos.");
                    ui.add(egui::Label::new(RichText::new(text).color(c(self.theme.yellow))).wrap());
                }
                if let Some(e) = &d.error {
                    ui.add(egui::Label::new(RichText::new(e).color(c(self.theme.red))).wrap());
                }
                ui.add_space(8.0);
                let ready = !d.busy && core::address(&d.address).is_some() && !d.token.trim().is_empty();
                ui.horizontal(|ui| {
                    let text = if d.busy { "Conectando…" } else { "Conectar" };
                    connect = ui.add_enabled(ready, egui::Button::new(self.t(text))).clicked();
                    close = ui.button(self.t("Cancelar")).clicked();
                });
                ui.input(|i| {
                    connect |= ready && i.key_pressed(Key::Enter);
                    close |= i.key_pressed(Key::Escape);
                });
            });
        if connect || close {
            // What the field remembers (its undo steps) goes too.
            ctx.data_mut(|data| data.remove::<egui::text_edit::TextEditState>(token_id));
        }
        if close {
            return;
        }
        if let (true, Some(address), Some(cache)) = (connect, core::address(&d.address), self.ui_paper_cache()) {
            (d.busy, d.error) = (true, None);
            let token = std::mem::take(&mut d.token);
            let (tx, ctx, test) = (self.ui_paper.tx.clone(), ctx.clone(), self.fake_bin.is_some());
            std::thread::spawn(move || {
                let client = Arc::new(Client::new(&address, &token, cache));
                let result = client.check();
                // Kept only once it is known to be good.
                let kept = match &result {
                    Ok(()) if !test => secrets::set(&address, "Lana: Paperless-ngx", token.trim()).err(),
                    _ => None,
                };
                if tx.send(Done::Connected(result.map(|()| client), kept)).is_ok() {
                    ctx.request_repaint();
                }
            });
        }
        self.ui_paper.dialog = Some(d);
    }
}
