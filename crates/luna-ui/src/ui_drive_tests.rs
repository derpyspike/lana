//! TDV in the window. The devices are folders of the test's: nothing is
//! asked of Tailscale, and nothing is shared.

use super::super::window_tests::{window, Window as W};
use super::*;
use egui::Modifiers;
use egui_kittest::kittest::Queryable as _;
use luna_core::admin::{Failure, Item, Ops};
use luna_platform::admin::Local;

/// `taildrive:///dash/fotos/a` is `<root>/dash/fotos/a`.
struct Folder(PathBuf, Local);

impl Folder {
    fn real(&self, p: &Path) -> PathBuf {
        if adm::is_drive(p) {
            self.0.join(adm::local_part(p).strip_prefix("/").unwrap())
        } else {
            p.to_path_buf()
        }
    }
}

impl Ops for Folder {
    fn list(&self, p: &Path) -> Result<Vec<Item>, Failure> {
        self.1.list(&self.real(p))
    }
    fn stat(&self, p: &Path) -> Result<Option<Item>, Failure> {
        self.1.stat(&self.real(p))
    }
    fn remove(&self, p: &Path) -> Result<(), Failure> {
        self.1.remove(&self.real(p))
    }
    fn rename(&self, a: &Path, b: &Path) -> Result<(), Failure> {
        self.1.rename(&self.real(a), &self.real(b))
    }
    fn make_dir(&self, p: &Path) -> Result<(), Failure> {
        self.1.make_dir(&self.real(p))
    }
    fn make_file(&self, p: &Path) -> Result<(), Failure> {
        self.1.make_file(&self.real(p))
    }
    fn symlink(&self, t: &Path, p: &Path) -> Result<(), Failure> {
        self.1.symlink(t, &self.real(p))
    }
    fn copy_file(&self, a: &Path, b: &Path, progress: &mut dyn FnMut(u64)) -> Result<(), Failure> {
        self.1.copy_file(&self.real(a), &self.real(b), progress)
    }
    fn finish(&self, p: &Path, mode: u32, mtime: i64) -> Result<(), Failure> {
        self.1.finish(&self.real(p), mode, mtime)
    }
    fn give(&self, _: &Path) -> Result<(), Failure> {
        Ok(())
    }
}

/// A window whose tailnet has `dash` sharing `fotos`, with a file and a folder.
fn tailnet(name: &str, items: &[&str]) -> (W, PathBuf) {
    let mut w = window(name, 2, items);
    let net = w.dir.parent().unwrap().join("red");
    std::fs::create_dir_all(net.join("dash/fotos/viaje")).unwrap();
    std::fs::write(net.join("dash/fotos/gato.txt"), "miau").unwrap();
    w.app_mut().ui_drive.fake = Some(Arc::new(Folder(net.clone(), Local::default())));
    w.app_mut().ui_drive.rights = Rights { share: true, access: true };
    w.h.step();
    w.settle();
    (w, net)
}

fn go(w: &mut W, place: &str) {
    let ctx = w.h.ctx.clone();
    w.app_mut().go(&ctx, place.into());
    w.settle();
}

fn names(w: &W) -> Vec<String> {
    w.app().shown.iter().map(|e| e.display_name().to_string()).collect()
}

fn act(w: &mut W, act: super::super::Act) {
    w.app_mut().acts.push(act);
    w.h.step();
    w.settle();
}

#[test]
fn tdv_02_03_from_the_sidebar_to_a_file() {
    let (mut w, _) = tailnet("taildrive-ver", &["a.txt"]);
    w.button("Taildrive");
    w.settle();
    assert_eq!(w.app().path, Path::new("taildrive:///"));
    assert_eq!(names(&w), ["dash"]);
    go(&mut w, "taildrive:///dash/fotos");
    assert_eq!(names(&w), ["viaje", "gato.txt"]);
    let crumbs: Vec<_> = w.app().crumbs().into_iter().map(|c| (c.label, c.path)).collect();
    assert_eq!(crumbs[0], ("Taildrive".to_string(), PathBuf::from("taildrive:///")));
    assert_eq!(crumbs[2], ("fotos".to_string(), PathBuf::from("taildrive:///dash/fotos")));
    // Up as far as the list of devices, and no further.
    let ctx = w.h.ctx.clone();
    for _ in 0..4 {
        w.app_mut().go_up(&ctx);
        w.settle();
    }
    assert_eq!(w.app().path, Path::new("taildrive:///"));
    // A file opens as a copy, read only.
    go(&mut w, "taildrive:///dash/fotos");
    w.app_mut().selection.only(Path::new("taildrive:///dash/fotos/gato.txt"));
    act(&mut w, super::super::Act::OpenSelected);
    w.until("the copy", |a| !a.opened.is_empty());
    let copy = w.app().opened.last().cloned().expect("opened");
    assert_eq!(std::fs::read_to_string(&copy).unwrap(), "miau");
    assert!(std::fs::metadata(&copy).unwrap().permissions().readonly());
}

#[test]
fn tdv_02_without_the_right_there_is_no_row() {
    let (mut w, _) = tailnet("taildrive-sin", &["a/"]);
    w.app_mut().ui_drive.rights = Rights::default();
    w.h.step();
    w.settle();
    assert!(w.h.query_by_label("Taildrive").is_none());
    w.h.get_by_label("a").click_secondary();
    w.h.step();
    w.h.step();
    assert!(w.h.query_by_label("Compartir con Taildrive…").is_none());
    // Typed all the same, with nobody there: told, with a way to try again.
    egui::Popup::close_all(&w.h.ctx);
    w.app_mut().ui_drive.fake = None;
    go(&mut w, "taildrive:///dash");
    assert_eq!(w.app().error.as_deref(), Some(core::SILENT));
}

#[test]
fn tdv_04_05_06_copied_both_ways_and_devices_stay() {
    let (mut w, net) = tailnet("taildrive-copiar", &["b.txt"]);
    let here = w.dir.clone();
    act(&mut w, super::super::Act::SelectAll);
    act(&mut w, super::super::Act::Copy);
    // Nothing is left beside the devices or the shares.
    for place in ["taildrive:///", "taildrive:///dash"] {
        go(&mut w, place);
        for a in [super::super::Act::Paste, super::super::Act::NewFolder] {
            w.app_mut().note = None;
            act(&mut w, a);
            assert_eq!(w.app().note.as_deref(), Some(core::FIXED));
        }
        act(&mut w, super::super::Act::SelectAll);
        for a in [super::super::Act::Cut, super::super::Act::Rename, super::super::Act::DeleteForGood] {
            w.app_mut().note = None;
            act(&mut w, a);
            assert_eq!(w.app().note.as_deref(), Some(core::FIXED));
            assert!(w.app().confirm_delete.is_none());
        }
    }
    go(&mut w, "taildrive:///dash/fotos");
    act(&mut w, super::super::Act::Paste);
    w.until("taildrive", |a| a.jobs.is_empty() && a.shown.len() == 3);
    assert_eq!(std::fs::read_to_string(net.join("dash/fotos/b.txt")).unwrap(), "hola");
    // And back, a whole folder.
    w.app_mut().selection.only(Path::new("taildrive:///dash/fotos/gato.txt"));
    act(&mut w, super::super::Act::Copy);
    go(&mut w, &here.to_string_lossy());
    act(&mut w, super::super::Act::Paste);
    w.until("taildrive", |a| a.jobs.is_empty() && a.shown.len() == 2);
    assert_eq!(std::fs::read_to_string(here.join("gato.txt")).unwrap(), "miau");
    // Never straight into root's folders.
    let request = Request {
        kind: Kind::Copy,
        sources: vec!["taildrive:///dash/fotos/gato.txt".into()],
        dest: "admin:///etc".into(),
        lang: w.app().lang,
        exact: Vec::new(),
    };
    let ctx = w.h.ctx.clone();
    w.app_mut().start_job(&ctx, request, Purpose::Admin);
    assert!(w.app().jobs.is_empty() && w.app().ui_admin.fake.is_none());
}

#[test]
fn tdv_10_12_13_shared_and_no_longer() {
    let (mut w, _) = tailnet("taildrive-compartir", &["Año 1/", "b/"]);
    let folder = w.dir.join("Año 1");
    w.h.get_by_label("Año 1").click_secondary();
    w.h.step();
    w.h.step();
    w.h.get_by_label("Compartir con Taildrive…").click_accesskit();
    w.h.step();
    w.settle();
    assert_eq!(w.app().ui_drive.window.as_ref().unwrap().name, "ano 1");
    // A name Tailscale does not take shares nothing.
    w.app_mut().ui_drive.window.as_mut().unwrap().name = "Año".into();
    w.h.step();
    w.key(Modifiers::NONE, Key::Enter);
    w.settle();
    assert!(w.app().ui_drive.doing.is_none() && w.app().ui_drive.shares.is_empty());
    w.app_mut().ui_drive.window.as_mut().unwrap().name = "ano".into();
    w.h.step();
    w.button("Compartir");
    w.until("taildrive", |a| a.ui_drive.window.is_none());
    let shared = Shared {
        name: "ano".into(),
        path: folder.clone(),
    };
    assert_eq!(w.app().ui_drive.shares, [shared]);
    // The same name for another would take it from the first.
    act(&mut w, super::super::Act::UiDrive(Act::Open(folder.with_file_name("b"))));
    w.app_mut().ui_drive.window.as_mut().unwrap().name = "ano".into();
    w.h.step();
    w.key(Modifiers::NONE, Key::Enter);
    w.settle();
    assert_eq!(w.app().ui_drive.shares.len(), 1);
    w.key(Modifiers::NONE, Key::Escape);
    w.settle();
    // Intro does not stop it; its button does.
    act(&mut w, super::super::Act::UiDrive(Act::Open(folder)));
    w.key(Modifiers::NONE, Key::Enter);
    w.settle();
    assert_eq!(w.app().ui_drive.shares.len(), 1);
    w.button("Dejar de compartir con Taildrive");
    w.until("taildrive", |a| a.ui_drive.shares.is_empty());
}

#[test]
fn tdv_11_not_the_whole_home() {
    let (mut w, _) = tailnet("taildrive-casa", &["sub/"]);
    let dir = w.dir.clone();
    w.app_mut().home = Some(dir.clone());
    #[cfg(unix)]
    std::os::unix::fs::symlink(&dir, dir.join("sub/enlace")).unwrap();
    #[cfg(unix)]
    let tried = dir.join("sub/enlace");
    #[cfg(not(unix))]
    let tried = dir.clone();
    act(&mut w, super::super::Act::UiDrive(Act::Open(tried)));
    assert!(w.app().ui_drive.window.as_ref().unwrap().no.is_some());
    w.key(Modifiers::NONE, Key::Enter);
    w.settle();
    assert!(w.app().ui_drive.doing.is_none() && w.app().ui_drive.shares.is_empty());
}

/// MNU-90: in a low window every row of the menu can be reached.
#[test]
fn mnu_90_a_menu_longer_than_the_window_scrolls() {
    let (mut w, _) = tailnet("menu-bajo", &["a/"]);
    w.h.set_size(vec2(900.0, 400.0));
    w.h.step();
    w.settle();
    w.h.get_by_label("a").click_secondary();
    w.h.step();
    w.h.step();
    let last = "Compartir con Taildrive…";
    assert!(w.h.get_by_label(last).rect().bottom() > 400.0);
    w.h.event(egui::Event::PointerMoved(w.h.get_by_label("Copiar").rect().center()));
    w.h.event(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        source: egui::MouseWheelSource::Unknown,
        delta: vec2(0.0, -3000.0),
        phase: egui::TouchPhase::Move,
        modifiers: Modifiers::NONE,
    });
    for _ in 0..30 {
        w.h.step();
    }
    let row = w.h.get_by_label(last).rect();
    assert!(row.top() > 0.0 && row.bottom() < 400.0, "{row:?}");
    // And a real click there does it.
    let at = row.center();
    w.h.event(egui::Event::PointerMoved(at));
    for pressed in [true, false] {
        w.h.event(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
        w.h.step();
    }
    w.settle();
    assert!(w.app().ui_drive.window.is_some());
}
