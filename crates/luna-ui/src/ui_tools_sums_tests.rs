//! Window tests of the checksums (SUM). gpg is never run here: what it
//! would say is given by hand.

use super::super::super::window_tests::{window, Window};
use super::*;
use egui::accesskit::Role;
use egui::Modifiers;
use egui_kittest::kittest::Queryable as _;

/// SHA-256 and MD5 of «abc».
const SHA: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
const MD5: &str = "900150983cd24fb0d6963f7d28e17f72";

fn ready(w: &mut Window) {
    w.until("the checksums", |a| {
        a.ui_tools.busy.is_empty() && a.ui_tools.sums.as_ref().is_some_and(|s| s.job.is_none())
    });
    w.h.step();
    w.h.step();
}

fn type_in(w: &mut Window, text: &str) {
    w.h.event(egui::Event::Text(text.into()));
    w.h.step();
    w.h.step();
}

fn press(w: &mut Window, role: Role, label: &str) {
    w.h.get_by_role_and_label(role, label).click();
    w.h.step();
    w.h.step();
}

#[test]
fn sum_01_02_03_07_the_window_of_a_file() {
    let mut w = window("sumas", 2, &["a.txt", "b.txt"]);
    std::fs::write(w.dir.join("a.txt"), "abc").unwrap();
    w.h.get_by_label("a.txt").click_secondary();
    w.h.step();
    w.h.step();
    press(&mut w, Role::MenuItem, "Calcular SHA-256…");
    ready(&mut w);
    assert!(w.h.query_by_label(SHA).is_some());
    // The field has the keyboard. An MD5 pasted there chooses MD5.
    type_in(&mut w, MD5);
    ready(&mut w);
    assert!(w.h.query_by_label(MD5).is_some() && w.h.query_by_label(SHA).is_none());
    assert!(w.h.query_by_label("Coincide: es la de «a.txt».").is_some());
    // One more letter: no longer a whole one.
    type_in(&mut w, "a");
    assert!(w.h.query_by_label("Eso no es una suma entera.").is_some());
    if let Some(SumWin {
        about: About::Values { expected, .. },
        ..
    }) = &mut w.app_mut().ui_tools.sums
    {
        *expected = MD5.replace('9', "8");
    }
    w.h.step();
    w.h.step();
    assert!(w.h.query_by_label("NO coincide.").is_some());
    // Saved beside it, and the window says where.
    press(&mut w, Role::Button, "Guardar en un archivo");
    assert_eq!(std::fs::read_to_string(w.dir.join("a.txt.md5")).unwrap(), format!("{MD5}  a.txt\n"));
    assert!(w.h.query_by_label("Guardado en «a.txt.md5»").is_some());
    w.key(Modifiers::NONE, Key::Escape);
    assert!(w.app().ui_tools.sums.is_none());
}

#[test]
fn sum_05_a_list_from_the_menu() {
    let mut w = window("sumas-lista", 3, &["a.txt", "b.txt", "SHA256SUMS"]);
    std::fs::write(w.dir.join("a.txt"), "abc").unwrap();
    std::fs::write(w.dir.join("b.txt"), "otra").unwrap();
    std::fs::write(w.dir.join("SHA256SUMS"), format!("{SHA}  a.txt\n{SHA}  b.txt\n")).unwrap();
    w.h.get_by_label("SHA256SUMS").click_secondary();
    w.h.step();
    w.h.step();
    press(&mut w, Role::MenuItem, "Comprobar las sumas");
    ready(&mut w);
    assert!(w.h.query_by_label("Coinciden: 1 de 2  ·  NO coinciden: 1").is_some());
}

#[test]
fn sum_09_a_list_let_go_on_a_file_checks_it_and_moves_nothing() {
    let mut w = window("sumas-soltar", 4, &["a.txt", "a.txt.sha256", "b.txt", "sub/"]);
    std::fs::write(w.dir.join("a.txt"), "abc").unwrap();
    std::fs::write(w.dir.join("a.txt.sha256"), format!("{SHA}  a.txt\n")).unwrap();
    let before = w.on_disk();
    // Any other file let go on a file does nothing, as always.
    w.drag("b.txt", "a.txt", Modifiers::NONE);
    assert!(w.app().ui_tools.sums.is_none());
    w.drag("a.txt.sha256", "a.txt", Modifiers::NONE);
    ready(&mut w);
    assert!(w.h.query_by_label("Coinciden: 1 de 1").is_some());
    assert_eq!(w.on_disk(), before);
    press(&mut w, Role::Button, "Cerrar");
    // By the system's drag: when it lands, `dragging` is already empty.
    let at = w.h.get_by_label("a.txt").rect().center();
    w.h.hover_at(at);
    w.h.step();
    let list = w.dir.join("a.txt.sha256");
    w.app_mut().landed = Some((vec![list.clone()], false, true));
    w.h.step();
    ready(&mut w);
    assert!(w.h.query_by_label("Coinciden: 1 de 1").is_some());
    press(&mut w, Role::Button, "Cerrar");
    // From another window or program it is not a check.
    w.h.hover_at(at);
    w.h.step();
    w.app_mut().landed = Some((vec![list], false, false));
    w.h.step();
    w.h.step();
    assert!(w.app().ui_tools.sums.is_none());
    assert_eq!(w.on_disk(), before);
    // On a folder it is moved, as any other file.
    w.drag("a.txt.sha256", "sub", Modifiers::NONE);
    w.until_jobs_end();
    assert!(w.app().ui_tools.sums.is_none());
    assert!(w.dir.join("sub/a.txt.sha256").is_file());
}

#[test]
fn sum_08_a_signature_asks_gpg_and_says_who() {
    let mut w = window("sumas-firma", 2, &["a.txt", "a.txt.sig"]);
    w.h.get_by_label("a.txt.sig").click_secondary();
    w.h.step();
    w.h.step();
    press(&mut w, Role::MenuItem, "Comprobar la firma");
    ready(&mut w);
    let log = w.app().ui_tools.log.lock().unwrap().clone();
    assert!(log.iter().any(|l| l.contains("--no-auto-key-retrieve") && l.contains("--verify")), "{log:?}");
    for (said, text) in [
        (
            Signed::Good {
                who: "Ana".into(),
                fingerprint: "62ED".into(),
                known: true,
            },
            "Firma válida de Ana",
        ),
        (Signed::Not, "No es una firma de GPG de este archivo."),
    ] {
        if let Some(win) = &mut w.app_mut().ui_tools.sums {
            win.job = Some(7000);
        }
        w.app_mut().sums_done(6999, SumDone::Signature(Ok(Signed::Bad { who: "tarde".into() })));
        w.app_mut().sums_done(7000, SumDone::Signature(Ok(said)));
        w.h.step();
        w.h.step();
        assert!(w.h.query_by_label(text).is_some(), "{text}");
    }
}
