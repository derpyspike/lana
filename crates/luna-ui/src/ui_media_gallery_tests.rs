//! Tests that drive the gallery (GAL) in a window. The photos are PNG
//! files with the date a camera would write.

use super::tests::{png, window, Window};
use super::*;
use egui_kittest::kittest::Queryable as _;

/// A PNG that says when it was taken (its `eXIf` chunk, by hand).
fn photo(w: u32, h: u32, taken: &str) -> Vec<u8> {
    let mut exif = b"II*\0\x08\0\0\0\x01\0".to_vec();
    exif.extend([0x32, 0x01, 2, 0, 20, 0, 0, 0, 26, 0, 0, 0, 0, 0, 0, 0]); // DateTime, 20 letters at 26
    exif.extend(taken.as_bytes());
    exif.push(0);
    let mut chunk = b"eXIf".to_vec();
    chunk.extend(&exif);
    let mut crc = u32::MAX;
    for b in &chunk {
        crc ^= u32::from(*b);
        for _ in 0..8 {
            crc = if crc & 1 == 1 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
        }
    }
    let mut out = png(w, h);
    let mut whole = (exif.len() as u32).to_be_bytes().to_vec();
    whole.extend(chunk);
    whole.extend((!crc).to_be_bytes());
    out.splice(33..33, whole); // after the header
    out
}

fn gallery(test: &str, settings: &str, files: &[(&str, Vec<u8>)]) -> Window {
    let mut w = window(test, 6, settings, files);
    w.until("the photos", App::gallery_read);
    w
}

fn names(w: &Window) -> String {
    w.app().shown.iter().map(Entry::display_name).collect::<Vec<_>>().join(" ")
}

fn three() -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("vieja.png", photo(60, 40, "2023:12:24 20:00:00")),
        ("nueva.png", photo(40, 60, "2024:03:09 10:00:00")),
        ("media.png", photo(60, 40, "2024:03:01 10:00:00")),
        ("nota.txt", b"hola".to_vec()),
    ]
}

/// GAL-02, GAL-04, GAL-05: only photos, by month, the newest first; what
/// is left out is told, and a date that is only the file's is marked.
#[test]
fn gal_02_04_photos_by_month() {
    let mut files = three();
    files.push(("sin-fecha.png", png(50, 50)));
    let w = gallery("gal-meses", "[gallery]\nrowHeight=0\n", &files);
    assert_eq!(names(&w), "sin-fecha.png nueva.png media.png vieja.png");
    let months = w.app().gallery_months();
    assert_eq!(&months[1..], ["Marzo de 2024", "Diciembre de 2023"]);
    assert_eq!(w.app().gallery_guessed(), [true, false, false, false]);
    assert_eq!(w.app().gallery_line(), "4 fotos y vídeos  ·  1 archivo de otro tipo no se muestra");
    let at = |name: &str| w.h.get_by_label(name).rect();
    let (tall, wide) = (at("nueva.png"), at("media.png"));
    assert!((tall.width() / tall.height() - 40.0 / 60.0).abs() < 0.02, "{tall:?}");
    assert!((wide.width() / wide.height() - 1.5).abs() < 0.02, "{wide:?}");
    assert!((tall.top() - wide.top()).abs() < 0.5, "one row for one month");
    assert!(at("vieja.png").top() > at("Diciembre de 2023").top() && at("Diciembre de 2023").top() > wide.bottom());
}

/// GAL-03: the subfolders, their switch, and a photo that comes into one.
#[test]
fn gal_03_subfolders() {
    let mut w = window("gal-sub", 0, "", &three());
    std::fs::create_dir_all(w.dir.join("viaje/dia")).unwrap();
    std::fs::write(w.dir.join("viaje/dia/mar.png"), photo(60, 40, "2025:07:01 10:00:00")).unwrap();
    w.until("the folder", |a| a.shown.iter().any(|e| e.is_dir));
    w.select(&["media.png"]);
    w.app_mut().set_view(View::Gallery);
    w.until("the photos", App::gallery_read);
    let kept = |a: &App| a.selection.paths().any(|p| p.ends_with("media.png"));
    assert!(kept(w.app()), "the selection goes from view to view");
    w.until("mar", |a| a.shown.len() == 4);
    assert_eq!(names(&w), "mar.png nueva.png media.png vieja.png");
    // Another program leaves one two folders down.
    std::fs::write(w.dir.join("viaje/dia/sol.png"), photo(60, 40, "2025:07:02 10:00:00")).unwrap();
    w.until("sol", |a| a.shown.len() == 5 && a.gallery_read());
    assert!(names(&w).starts_with("sol.png mar.png"));
    w.h.get_by_label("Incluir subcarpetas").click();
    w.h.step();
    w.until("only here", |a| a.gallery_read() && a.shown.len() == 3);
    assert_eq!(names(&w), "nueva.png media.png vieja.png");
}

/// GAL-07: the arrows; the filter of the panel works here too.
#[test]
fn gal_07_keys_and_filter() {
    let mut w = gallery("gal-teclas", "", &three());
    w.key(Key::Home);
    let current = |w: &Window| {
        w.app()
            .selection
            .current()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
    };
    assert_eq!(current(&w).as_deref(), Some("nueva.png"));
    w.key(Key::ArrowRight);
    assert_eq!(current(&w).as_deref(), Some("media.png"));
    w.key(Key::ArrowDown);
    assert_eq!(current(&w).as_deref(), Some("vieja.png"));
    w.key(Key::ArrowUp);
    assert!(current(&w).is_some_and(|n| n != "vieja.png"));
    w.app_mut().filter.set_text("vieja");
    w.app_mut().arrange();
    assert_eq!(names(&w), "vieja.png");
}

/// GAL-10, GAL-11, GAL-13, GAL-14: Intro opens the whole screen; ← → walk,
/// the slideshow goes on and round, the details come, Esc goes back.
#[test]
fn gal_10_the_whole_screen() {
    let mut w = gallery("gal-entera", "[gallery]\nslideSeconds=1\n", &three());
    w.key(Key::Home);
    w.key(Key::Enter);
    w.until("the photo", |a| a.ui_media.preview.as_ref().is_some_and(|p| p.picture.is_some()));
    assert!(w.app().opened.is_empty(), "no other program");
    let shown = |w: &Window| w.preview().map(|p| p.entry.display_name()).unwrap_or_default();
    assert_eq!((shown(&w).as_str(), w.app().full()), ("nueva.png", Some((false, false))));
    w.key(Key::ArrowRight);
    assert_eq!(shown(&w), "media.png");
    // As a keyboard sends it, with its letter: it is not for the filter.
    w.h.event(egui::Event::Text("i".into()));
    w.key(Key::I);
    w.until("the details", |a| a.full().is_some_and(|f| f.1));
    let end = Instant::now() + Duration::from_secs(10);
    while w.h.query_by_label("60 × 40 píxeles").is_none() {
        assert!(Instant::now() < end, "the size in the details");
        w.h.step();
        std::thread::sleep(Duration::from_millis(5));
    }
    w.key(Key::Space);
    assert_eq!(w.app().full(), Some((true, true)));
    w.until("the last", |a| {
        a.ui_media.preview.as_ref().is_some_and(|p| p.entry.display_name() == "vieja.png")
    });
    w.until("the first again", |a| {
        a.ui_media.preview.as_ref().is_some_and(|p| p.entry.display_name() == "nueva.png")
    });
    w.key(Key::Space);
    assert_eq!(w.app().full(), Some((false, true)), "Space stops it");
    w.key(Key::Delete);
    assert!(w.dir.join("nueva.png").exists() && !w.app().filter_open, "nothing reaches the folder");
    w.key(Key::Escape);
    assert!(w.preview().is_none() && w.app().full().is_none());
    // The Space window is still the usual one.
    w.key(Key::Space);
    assert!(w.preview().is_some() && w.app().full().is_none());
}

/// GAL-10: a video opens with its player, and other views as always.
#[test]
fn gal_10_a_video_is_for_its_player() {
    let mut w = gallery("gal-video", "", &[("clip.mp4", b"x".to_vec()), ("a.png", png(9, 9))]);
    w.select(&["clip.mp4"]);
    w.key(Key::Enter);
    assert!(w.preview().is_none());
    assert_eq!(w.app().opened, [w.dir.join("clip.mp4")]);
    w.app_mut().set_view(View::Icons);
    w.select(&["a.png"]);
    w.key(Key::Enter);
    assert!(w.preview().is_none());
    assert_eq!(w.app().opened.len(), 2);
}

/// GAL-02: nothing to show is said.
#[test]
fn gal_02_an_empty_gallery() {
    let w = gallery("gal-vacia", "", &[("nota.txt", b"hola".to_vec())]);
    assert_eq!(
        w.app().central_message().as_deref(),
        Some("No hay fotos ni vídeos en esta carpeta ni en sus subcarpetas.")
    );
}
