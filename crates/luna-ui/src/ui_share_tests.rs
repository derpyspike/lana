//! SHR: the window, with a real server on this computer's own address.

use super::super::window_tests::window;
use super::*;
use egui::Modifiers;
use std::io::{Read as _, Write as _};
use std::net::Ipv4Addr;

fn net(kind: NetKind) -> Net {
    Net {
        address: Ipv4Addr::LOCALHOST,
        interface: "prueba0".into(),
        kind,
    }
}

fn get(link: &str) -> String {
    let rest = link.strip_prefix("http://").unwrap();
    let (host, path) = rest.split_once('/').unwrap();
    let mut s = std::net::TcpStream::connect(host).unwrap();
    s.write_all(format!("GET /{path} HTTP/1.1\r\nHost: {host}\r\n\r\n").as_bytes()).unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    out
}

#[test]
fn shr_01_08_a_folder_is_shared_and_stops() {
    let mut w = window("compartir", 2, &["hola.txt", "sub/"]);
    let dir = w.dir.clone();
    w.app_mut().ui_share.nets = Some(vec![net(NetKind::Local)]);
    w.app_mut().acts.push(super::super::Act::UiShare(Act::Open(dir.clone())));
    w.h.step();
    w.settle();
    // SHR-02: a network that is not Tailscale's has to be chosen; Intro
    // alone shares nothing.
    w.key(Modifiers::NONE, Key::Enter);
    w.settle();
    assert!(w.app().ui_share.share.is_none());
    w.button("Red local (prueba0)  ·  127.0.0.1");
    w.settle();
    w.button("Compartir");
    w.settle();
    let link = w.app().ui_share.share.as_ref().expect("shared").link();
    let page = get(&link);
    assert!(
        page.starts_with("HTTP/1.1 200") && page.contains("hola.txt") && page.contains("lang=\"es\""),
        "{page}"
    );
    // SHR-08: with the window closed it goes on, and is told of.
    w.button("Cerrar");
    w.settle();
    assert!(w.app().ui_share.window.is_none() && w.app().ui_share.share.is_some());
    get(&format!("{link}hola.txt"));
    assert_eq!(w.app().ui_share.share.as_ref().unwrap().taken().files, 1);
    let name = ui_share_name(&dir);
    w.button(&format!("Compartiendo «{name}»"));
    w.settle();
    w.button("Dejar de compartir");
    w.settle();
    assert!(w.app().ui_share.share.is_none() && w.app().note.is_some());
    let host = link.trim_start_matches("http://").split('/').next().unwrap().to_string();
    assert!(std::net::TcpStream::connect(host).is_err());
}

#[test]
fn shr_02_tailscale_is_chosen_beforehand() {
    let mut w = window("compartir-red", 2, &["sub/"]);
    let folder = w.dir.join("sub");
    w.app_mut().ui_share.nets = Some(vec![net(NetKind::Tailscale), net(NetKind::Local)]);
    w.app_mut().acts.push(super::super::Act::UiShare(Act::Open(folder)));
    w.h.step();
    w.settle();
    assert_eq!(w.app().ui_share.window.as_ref().unwrap().chosen, Some(0));
    w.key(Modifiers::NONE, Key::Escape);
    w.settle();
    assert!(w.app().ui_share.window.is_none() && w.app().ui_share.share.is_none());
}
