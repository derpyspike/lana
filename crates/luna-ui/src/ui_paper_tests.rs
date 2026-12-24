//! Window tests of `ui_paper.rs`, with a stand-in server on this computer.

use super::super::window_tests::{window, Window};
use super::*;
use egui::Modifiers;
use egui_kittest::kittest::Queryable as _;
use std::io::{BufRead, BufReader, Read, Write};

const NONE: Modifiers = Modifiers::NONE;
const DOCS: &str = r#"{"count":2,"results":[
 {"id":1,"title":"Luz / enero","created":"2026-01-05","modified":"a","document_type":3,"original_file_name":"x.pdf","mime_type":"application/pdf"},
 {"id":2,"title":"Agua","created":"2026-02-05","modified":"b","document_type":null,"original_file_name":"y.pdf","mime_type":"application/pdf"}]}"#;

/// Answers as Paperless does, and tells each request: its line and body.
fn stand_in() -> (String, Receiver<(String, String)>) {
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", server.local_addr().unwrap());
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        for mut stream in server.incoming().flatten() {
            let tx = tx.clone();
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                loop {
                    let (mut first, mut length, mut token) = (String::new(), 0, false);
                    loop {
                        let mut line = String::new();
                        if reader.read_line(&mut line).unwrap_or(0) == 0 {
                            return;
                        }
                        let line = line.trim();
                        if line.is_empty() {
                            break;
                        }
                        let low = line.to_lowercase();
                        if let Some(n) = low.strip_prefix("content-length: ") {
                            length = n.parse().unwrap();
                        }
                        token |= line.ends_with("Token bueno");
                        if first.is_empty() {
                            first = line.to_string();
                        }
                    }
                    let mut body = vec![0; length];
                    reader.read_exact(&mut body).unwrap();
                    let _ = tx.send((first.clone(), String::from_utf8_lossy(&body).into_owned()));
                    let has = |s: &str| first.contains(s);
                    let (code, answer) = if !token {
                        ("401 Unauthorized", "{}")
                    } else if has("/download/") {
                        ("200 OK", "%PDF-1.4 prueba")
                    } else if has("post_document") {
                        ("200 OK", "\"tarea-1\"")
                    } else if has("/api/tasks/") {
                        ("200 OK", r#"[{"status":"SUCCESS"}]"#)
                    } else if has("/api/documents/?") {
                        ("200 OK", DOCS)
                    } else if has("/api/tags/") {
                        ("200 OK", r#"{"count":1,"results":[{"id":7,"name":"Facturas","document_count":2}]}"#)
                    } else if has("/api/document_types/") {
                        ("200 OK", r#"{"count":1,"results":[{"id":3,"name":"Factura","document_count":1}]}"#)
                    } else {
                        ("404 Not Found", "{}")
                    };
                    let _ = write!(stream, "HTTP/1.1 {code}\r\nContent-Length: {}\r\n\r\n{answer}", answer.len());
                }
            });
        }
    });
    (address, rx)
}

fn connected(test: &str) -> (Window, Receiver<(String, String)>) {
    let mut w = window(test, 2, &["uno.pdf", "dest/"]);
    let (address, asked) = stand_in();
    let cache = w.dir.parent().unwrap().join("cache");
    let app = w.app_mut();
    app.ui_paper.cache = Some(cache.clone());
    app.settings.set(ADDRESS, &address);
    *app.ui_paper.client.lock().unwrap() = Some(Arc::new(Client::new(&address, "bueno", cache)));
    (w, asked)
}

fn go(w: &mut Window, to: Place) {
    let ctx = w.h.ctx.clone();
    w.app_mut().go(&ctx, PathBuf::from(to.uri()));
    w.until("the place", |app| !app.loading);
}

fn act(w: &mut Window, act: super::super::Act) {
    w.app_mut().acts.push(act);
    w.h.step();
}

#[test]
fn plx_03_05_06_browse_and_copy_out() {
    use super::super::Act as A;
    let (mut w, _asked) = connected("paper-ver");
    go(&mut w, Place::Root);
    assert!(w.app().error.is_none(), "{:?}", w.app().error);
    assert_eq!(w.app().shown.len(), 5);
    // In by its folders, and up the same way.
    let e = w.app().shown.iter().find(|e| e.display_name() == "Etiquetas").unwrap().clone();
    act(&mut w, A::Open(e));
    w.until("the tags", |app| !app.loading && app.shown.len() == 1);
    assert_eq!((w.shown().as_str(), w.app().shown[0].items), ("Facturas", Some(2)));
    let e = w.app().shown[0].clone();
    act(&mut w, A::Open(e));
    w.until("the documents", |app| !app.loading && app.shown.len() == 2);
    assert_eq!(w.app().place_name(&w.app().path.clone()), "Facturas");
    let bill = w.app().shown.iter().find(|e| e.display_name() == "Luz - enero.pdf").unwrap().clone();
    assert_eq!(w.app().ui_paper_type(&bill).as_deref(), Some("Factura"));
    assert!(!bill.path.exists());
    // PLX-06: Ctrl+C waits for the document; what is copied is a file like any.
    w.app_mut().selection.only(&bill.path);
    act(&mut w, A::Cut);
    w.until("on the clipboard", |app| app.clip.is_some());
    assert!(bill.path.is_file() && !w.app().clip.as_ref().unwrap().cut);
    let ctx = w.h.ctx.clone();
    let dest = w.dir.join("dest");
    w.app_mut().dropped(&ctx, vec![bill.path.clone()], dest.clone(), Modifiers::SHIFT);
    // The job begins some frames later: before it there is none either.
    let copy = dest.join("Luz - enero.pdf");
    w.until("the copy", |_| copy.is_file());
    w.until_jobs_end();
    assert_eq!(std::fs::read_to_string(&copy).unwrap(), "%PDF-1.4 prueba");
    assert!(!std::fs::metadata(&copy).unwrap().permissions().readonly());
    assert!(bill.path.is_file() && std::fs::metadata(&bill.path).unwrap().permissions().readonly());
    // PLX-09: nothing is deleted nor renamed.
    for no in [A::TrashSelected, A::DeleteForGood, A::Rename, A::NewFolder] {
        w.app_mut().note = None;
        act(&mut w, no);
        assert!(w.app().note.is_some() && w.app().renaming.is_none() && w.app().confirm_delete.is_none());
    }
    // Nor moved, by «Mover a ▸» or any other way.
    let transfer = super::super::ui_open::Act::Transfer {
        copy: false,
        dest: w.dir.clone(),
        sources: vec![bill.path.clone()],
    };
    act(&mut w, A::UiOpen(transfer));
    w.until_jobs_end();
    assert!(bill.path.is_file());
    w.app_mut().go_up(&ctx);
    assert_eq!(w.app().path, PathBuf::from("paperless:///tags"));
}

#[test]
fn plx_07_sending_asks_first() {
    let (mut w, asked) = connected("paper-subir");
    go(&mut w, Place::Of(By::Tag, 7));
    let (file, ctx) = (w.dir.join("uno.pdf"), w.h.ctx.clone());
    let here = w.app().path.clone();
    w.app_mut().dropped(&ctx, vec![file.clone()], here.clone(), NONE);
    w.h.step();
    w.h.step();
    w.h.get_by_label("Cancelar").click();
    w.h.step();
    w.h.step();
    assert!(!asked.try_iter().any(|a| a.0.starts_with("POST")));
    w.app_mut().dropped(&ctx, vec![file.clone()], here, NONE);
    w.h.step();
    w.h.step();
    w.h.get_by_label("Subir a Paperless").click();
    w.until("sent", |app| app.note.as_deref() == Some("1 archivo está en Paperless."));
    let sent = asked.try_iter().find(|a| a.0.starts_with("POST")).unwrap().1;
    assert!(
        sent.contains("name=\"tags\"\r\n\r\n7\r\n") && sent.contains("filename=\"uno.pdf\"") && sent.contains("hola"),
        "{sent}"
    );
    assert!(file.exists());
}

#[test]
fn plx_01_the_dialog() {
    let mut w = window("paper-dialogo", 2, &["a.txt"]);
    w.app_mut().ui_paper.cache = Some(w.dir.parent().unwrap().join("cache"));
    let (address, _asked) = stand_in();
    go(&mut w, Place::Root);
    w.h.step();
    assert!(w.app().ui_paper.dialog.is_some());
    for (token, good) in [("malo", false), ("bueno", true)] {
        let d = w.app_mut().ui_paper.dialog.as_mut().unwrap();
        (d.address, d.token) = (address.clone(), token.to_string());
        w.h.step();
        w.h.step();
        w.h.get_by_label("Conectar").click();
        if good {
            w.until("connected", |app| app.ui_paper.dialog.is_none() && !app.loading);
        } else {
            w.until("refused", |app| app.ui_paper.dialog.as_ref().is_some_and(|d| d.error.is_some()));
            let d = w.app().ui_paper.dialog.as_ref().unwrap();
            assert_eq!(d.error.as_deref(), Some("Paperless no acepta ese token"));
            assert!(d.token.is_empty() && w.app().ui_paper_address().is_none());
        }
    }
    assert_eq!(w.app().shown.len(), 5);
    // The address is kept in the settings; the token never.
    let on_file = std::fs::read_to_string(w.dir.parent().unwrap().join("luna.conf")).unwrap();
    assert!(on_file.contains(&address) && !on_file.contains("bueno"));
}
