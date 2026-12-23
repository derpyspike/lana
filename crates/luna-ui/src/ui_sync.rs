//! Syncthing in the window (SYN): the marks of the folders it syncs, what
//! the status bar says inside one, the «Conflictos» place and its menu.
//!
//! Part of `App` (see `app.rs`). `luna_platform::syncthing` does the asking,
//! on its own thread; this file only keeps the last it told.

use super::*;
use luna_core::syncthing::{original, Folder, State as Sync};
use luna_core::undo::Step;
use luna_platform::syncthing::Watch;

#[derive(Default)]
pub(super) struct State {
    pub(super) folders: Vec<Folder>,
    watch: Option<(Watch, Receiver<Vec<Folder>>)>,
    on: bool,
}

pub(super) enum Act {
    /// SYN-13: this copy becomes the current one.
    KeepCopy(PathBuf),
    /// SYN-13: these copies go.
    KeepCurrent(Vec<PathBuf>),
}

/// What a mark says.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Badge {
    Conflict,
    State(Sync),
}

impl App {
    /// Listening or not, as `syncthing/marks` says; and what was told.
    /// Never in the tests' windows, which are given their folders.
    pub(super) fn ui_sync_poll(&mut self, ctx: &egui::Context) {
        let wanted = luna_core::setkeys::flag(&self.settings, "syncthing/marks") && self.fake_bin.is_none();
        if wanted != self.ui_sync.on {
            self.ui_sync.on = wanted;
            self.ui_sync.watch = None;
            if wanted {
                let (tx, rx) = channel();
                let ctx = ctx.clone();
                let watch = Watch::start(None, move |folders| {
                    if tx.send(folders).is_ok() {
                        ctx.request_repaint();
                    }
                });
                self.ui_sync.watch = Some((watch, rx));
            } else if self.fake_bin.is_none() {
                self.ui_sync_told(Vec::new());
            }
        }
        let told = self.ui_sync.watch.as_ref().and_then(|(_, rx)| rx.try_iter().last());
        if let Some(folders) = told {
            self.ui_sync_told(folders);
        }
    }

    pub(super) fn ui_sync_told(&mut self, folders: Vec<Folder>) {
        let before = self.ui_sync_conflicts();
        self.ui_sync.folders = folders;
        if before != self.ui_sync_conflicts() {
            self.ui_places.relist = true;
        }
    }

    /// Every conflict copy, once (a folder can be inside another).
    pub(super) fn ui_sync_conflicts(&self) -> Vec<PathBuf> {
        let mut all: Vec<PathBuf> = self.ui_sync.folders.iter().flat_map(|f| f.conflicts.clone()).collect();
        all.sort();
        all.dedup();
        all
    }

    /// SYN-12: what the place lists: each copy and the current one.
    pub(super) fn ui_sync_place(&self) -> Vec<PathBuf> {
        let mut all = self.ui_sync_conflicts();
        all.extend(all.clone().iter().filter_map(|c| original(c)));
        all.sort();
        all.dedup();
        all
    }

    /// The innermost folder Syncthing has a path in.
    fn ui_sync_of(&self, path: &Path) -> Option<&Folder> {
        let inside = self.ui_sync.folders.iter().filter(|f| path.starts_with(&f.path));
        inside.max_by_key(|f| f.path.components().count())
    }

    /// SYN-10: the mark of an item, if it has one.
    pub(super) fn ui_sync_badge(&self, e: &Entry) -> Option<Badge> {
        if self.ui_sync.folders.is_empty() {
            return None;
        }
        if !e.is_dir {
            return (original(&e.path).is_some() && self.ui_sync_of(&e.path).is_some()).then_some(Badge::Conflict);
        }
        let folder = self.ui_sync.folders.iter().find(|f| f.path == e.path)?;
        if !folder.conflicts.is_empty() {
            return Some(Badge::Conflict);
        }
        (folder.state != Sync::Unknown).then_some(Badge::State(folder.state))
    }

    /// SYN-10: at the lower left of the icon: a circle of the state's
    /// colour, with its sign.
    pub(super) fn ui_sync_mark(&self, p: &Painter, rect: Rect, e: &Entry) {
        let Some(badge) = self.ui_sync_badge(e) else { return };
        let t = &self.theme;
        let (colour, sign) = match badge {
            Badge::Conflict => (t.red, "!"),
            Badge::State(Sync::InSync) => (t.green, "check"),
            Badge::State(Sync::Syncing) => (t.accent, "refresh"),
            Badge::State(Sync::Waiting) => (t.yellow, "recent"),
            Badge::State(Sync::Paused) => (t.fg_dim, "pause"),
            Badge::State(Sync::Error) => (t.red, "close"),
            Badge::State(Sync::Unknown) => return,
        };
        let side = rect.width().min(rect.height());
        let d = (side * 0.34).clamp(10.0, 24.0).min(side * 0.7);
        let centre = pos2(rect.left() + d / 2.0, rect.bottom() - d / 2.0);
        p.circle_filled(centre, d / 2.0 + 1.0, c(t.bg));
        p.circle_filled(centre, d / 2.0, c(colour));
        if sign == "!" {
            self.text(p, centre, Align2::CENTER_CENTER, "!", d * 0.85, c(t.bg), BOLD);
        } else {
            lineicons::paint(p, Rect::from_center_size(centre, vec2(d * 0.75, d * 0.75)), sign, c(t.bg));
        }
    }

    /// SYN-11: «Syncthing: al día, 2 conflictos», inside a synced folder.
    pub(super) fn ui_sync_status(&self) -> Option<String> {
        let folder = self.ui_sync_of(&self.path)?;
        let conflicts = match folder.conflicts.len() {
            0 => None,
            1 => Some(self.t("1 conflicto").to_string()),
            n => Some(format!("{n} {}", self.t("conflictos"))),
        };
        let state = folder.state.text(self.lang).map(str::to_string);
        let said: Vec<String> = state.into_iter().chain(conflicts).collect();
        (!said.is_empty()).then(|| format!("Syncthing: {}", said.join(", ")))
    }

    /// SYN-13: the rows of a conflict copy's menu.
    pub(super) fn ui_sync_menu(&mut self, ui: &mut egui::Ui, e: &Entry) {
        let mut copies: Vec<PathBuf> = self.selection.entries(&self.listed).map(|e| e.path.clone()).collect();
        if !copies.contains(&e.path) {
            copies = vec![e.path.clone()];
        }
        if !copies.iter().all(|p| original(p).is_some() && self.ui_sync_of(p).is_some()) {
            return;
        }
        self.menu_line(ui);
        if let [one] = copies.as_slice() {
            if self.menu_row(ui, "check", self.t("Quedarse con esta versión"), "", true) {
                self.acts.push(super::Act::UiSync(Act::KeepCopy(one.clone())));
            }
        }
        let current = copies.iter().all(|p| original(p).is_some_and(|o| o.is_file()));
        if self.menu_row(ui, "history", self.t("Quedarse con la actual"), "", current) {
            self.acts.push(super::Act::UiSync(Act::KeepCurrent(copies)));
        }
    }

    pub(super) fn ui_sync_act(&mut self, ctx: &egui::Context, act: Act) {
        let gone = match act {
            Act::KeepCopy(copy) => {
                let Some(current) = original(&copy) else { return };
                // The other version goes to the trash, never away.
                let mut trashed = false;
                if std::fs::symlink_metadata(&current).is_ok() {
                    let (gone, error) = self.send_to_trash(std::slice::from_ref(&current));
                    if gone.is_empty() {
                        self.note = error;
                        return;
                    }
                    trashed = true;
                }
                if let Err(e) = ops::rename_exact(&copy, &current) {
                    let error = self.op_error(e);
                    if trashed {
                        self.take_from_trash(std::slice::from_ref(&current));
                    }
                    self.note = Some(error);
                    self.reload(ctx);
                    return;
                }
                // Two steps, undone one after the other.
                if trashed {
                    self.history.record(Step::Trash(vec![current.clone()]));
                }
                self.history.record(Step::Rename(vec![(copy.clone(), current)]));
                vec![copy]
            }
            Act::KeepCurrent(copies) => {
                // Asked again: the current one may have gone meanwhile.
                let copies: Vec<PathBuf> = copies.into_iter().filter(|p| original(p).is_some_and(|o| o.is_file())).collect();
                let (gone, error) = self.send_to_trash(&copies);
                self.note = error;
                self.history.record(Step::Trash(gone.clone()));
                gone
            }
        };
        for f in &mut self.ui_sync.folders {
            f.conflicts.retain(|p| !gone.contains(p));
        }
        self.ui_places.relist = true;
        self.reload(ctx);
    }
}
