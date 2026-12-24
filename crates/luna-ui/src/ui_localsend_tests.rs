//! LSD: the windows, with real devices that are all this computer.

use super::super::window_tests::{window, Window as TestWindow};
use super::*;
use egui::Modifiers;
use egui_kittest::kittest::Queryable as _;
use std::sync::OnceLock;

const NONE: Modifiers = Modifiers::NONE;

/// What a device that is this computer says it is.
const HERE: &str = if cfg!(target_os = "macos") {
    "macOS"
} else if cfg!(windows) {
    "Windows"
} else {
    "Linux"
};

fn identity(which: usize) -> Arc<Identity> {
    static MADE: [OnceLock<Arc<Identity>>; 2] = [OnceLock::new(), OnceLock::new()];
    MADE[which].get_or_init(|| Arc::new(Identity::create().unwrap())).clone()
}

/// The other device.
fn other(folder: &Path) -> (Receiving, Receiver<Event>) {
    let (tx, rx) = channel();
    let config = Config {
        identity: identity(1),
        name: "Espeon".into(),
        folder: folder.to_path_buf(),
        lang: luna_core::i18n::Lang::Es,
        interfaces: Vec::new(),
    };
    let there = Receiving::start_here(config, move |e| {
        let _ = tx.send(e);
    })
    .unwrap();
    (there, rx)
}

fn rig(w: &mut TestWindow, addresses: Vec<std::net::SocketAddr>) -> PathBuf {
    let folder = w.dir.join("Descargas/LocalSend");
    w.app_mut().ui_localsend.rig = Some(Rig {
        identity: identity(0),
        addresses,
        folder: folder.clone(),
    });
    folder
}

fn local(there: &Receiving) -> std::net::SocketAddr {
    (std::net::Ipv4Addr::LOCALHOST, there.port()).into()
}

fn asked(rx: &Receiver<Event>) -> Offer {
    loop {
        if let Event::Asks(offer) = rx.recv_timeout(Duration::from_secs(20)).expect("asked") {
            return offer;
        }
    }
}

fn open(w: &mut TestWindow, name: &str) {
    let path = w.dir.join(name);
    w.app_mut()
        .acts
        .push(super::super::Act::UiOpen(super::super::ui_open::Act::LocalsendOpen(vec![path])));
    w.h.step();
}

#[test]
fn lsd_01_08_a_file_is_sent_from_the_window() {
    let mut w = window("localsend-enviar", 2, &["hola.txt"]);
    let there = w.dir.join("alli");
    let (device, events) = other(&there);
    rig(&mut w, vec![local(&device)]);
    // LSD-01: by its menu.
    w.h.get_by_label("hola.txt").click_secondary();
    w.h.step();
    w.h.step();
    w.button("Enviar con LocalSend…");
    w.h.step();
    w.h.step();
    w.until("step 1", |a: &App| a.ui_localsend.window.as_ref().is_some_and(|w| !w.peers(None).is_empty()));
    w.h.get_by_label(&format!("Espeon  —  {HERE}  ·  127.0.0.1"));
    // OPS-53: Ctrl+C in the box of a dialog, as the toolkit gives it here.
    w.type_text("Lana");
    w.key(Modifiers::COMMAND, Key::A);
    w.key(Modifiers::COMMAND, Key::C);
    assert_eq!(w.app().copied.as_deref(), Some("Lana"));
    w.key(Modifiers::COMMAND, Key::X);
    // Another name: no such device, and Intro does not send to one unseen.
    w.type_text("umbreon");
    w.settle();
    assert!(w.h.query_by_label_contains("Espeon").is_none());
    for _ in 0..7 {
        w.key(NONE, Key::Backspace);
    }
    w.type_text("esp");
    w.settle();
    w.key(NONE, Key::Enter);
    let offer = asked(&events);
    assert_eq!((offer.count, offer.files[0].0.as_str()), (1, "hola.txt"));
    // It goes on with the window closed; the button brings it back.
    w.until("step 2", |a: &App| {
        a.ui_localsend.sending.as_ref().is_some_and(|o| o.sending.progress().stage == Stage::Waiting)
    });
    w.settle();
    w.button("Seguir en segundo plano");
    w.settle();
    assert!(w.app().ui_localsend.window.is_none());
    w.button("Enviando a Espeon…");
    w.settle();
    assert!(w.app().ui_localsend.window.is_some());
    device.answer(&offer.id, true);
    w.until("step 3", |a: &App| {
        a.ui_localsend
            .sending
            .as_ref()
            .is_some_and(|o| matches!(o.sending.progress().stage, Stage::Ended(End::Sent { .. })))
    });
    w.settle();
    w.h.get_by_label("Enviado a Espeon.");
    w.button("Cerrar");
    w.settle();
    assert!(w.app().ui_localsend.sending.is_none() && w.app().ui_localsend.window.is_none());
    assert!(there.join("hola.txt").is_file());
}

/// Intro sends to the device that was chosen, whoever comes to the list
/// before it meanwhile; and to nobody if it goes.
#[test]
fn lsd_03_the_device_chosen_stays_chosen() {
    let mut w = window("localsend-elegido", 2, &["hola.txt"]);
    rig(&mut w, Vec::new());
    open(&mut w, "hola.txt");
    let peer = |name: &str| Peer {
        name: name.into(),
        model: "iPhone".into(),
        address: ([127, 0, 0, 1], 1).into(),
        fingerprint: name.into(),
    };
    w.app_mut().ui_localsend.window.as_mut().unwrap().typed = vec![peer("Espeon")];
    w.h.step();
    w.settle();
    w.app_mut().ui_localsend.window.as_mut().unwrap().typed.insert(0, peer("Another"));
    w.h.step();
    w.settle();
    let chosen = |w: &TestWindow| w.app().ui_localsend.window.as_ref().unwrap().chosen.clone();
    assert_eq!(chosen(&w).as_deref(), Some("Espeon"));
    w.app_mut().ui_localsend.window.as_mut().unwrap().typed.pop();
    w.h.step();
    w.settle();
    w.key(NONE, Key::Enter);
    w.settle();
    assert!(w.app().ui_localsend.sending.is_none());
    w.key(NONE, Key::ArrowDown);
    w.settle();
    assert_eq!(chosen(&w).as_deref(), Some("Another"));
    // The end of a long name is seen.
    let ctx = w.h.ctx.clone();
    let mut fit = String::new();
    egui::Area::new(egui::Id::unique("prueba")).show(&ctx, |ui| {
        fit = w.app().ui_localsend_fit(ui, &format!("photo{}.exe", "a".repeat(300)), 200.0);
    });
    assert!(fit.starts_with("photo") && fit.ends_with(".exe") && fit.contains('…'), "{fit}");
}

#[test]
fn lsd_04_a_typed_address_is_called() {
    let mut w = window("localsend-direccion", 2, &["hola.txt"]);
    let (device, events) = other(&w.dir.join("alli"));
    rig(&mut w, Vec::new());
    open(&mut w, "hola.txt");
    w.until("step 4", |a: &App| a.ui_localsend.window.as_ref().is_some_and(|w| w.found.is_some()));
    w.settle();
    w.type_text("127.0.0.1:1");
    w.settle();
    w.key(NONE, Key::Enter);
    w.until("step 5", |a: &App| a.ui_localsend.window.as_ref().is_some_and(|w| w.trouble.is_some()));
    for _ in 0..11 {
        w.key(NONE, Key::Backspace);
    }
    w.type_text(&local(&device).to_string());
    w.settle();
    w.key(NONE, Key::Enter);
    w.until("step 6", |a: &App| a.ui_localsend.window.as_ref().is_some_and(|w| !w.typed.is_empty()));
    w.settle();
    // Found is not sent: that takes another Intro.
    assert!(w.app().ui_localsend.sending.is_none());
    w.key(NONE, Key::Enter);
    let offer = asked(&events);
    device.answer(&offer.id, false);
    w.until("step 7", |a: &App| {
        a.ui_localsend
            .sending
            .as_ref()
            .is_some_and(|o| matches!(o.sending.progress().stage, Stage::Ended(_)))
    });
    w.settle();
    w.h.get_by_label("Espeon no lo ha aceptado.");
    w.key(NONE, Key::Escape);
    w.settle();
    assert!(w.app().ui_localsend.window.is_none());
}

#[test]
fn lsd_10_11_nothing_comes_without_a_yes() {
    let mut w = window("localsend-recibir", 2, &["hola.txt"]);
    let folder = rig(&mut w, Vec::new());
    w.settle();
    // Off until it is turned on.
    assert!(w.app().ui_localsend.receiving.is_none() && w.app().ui_localsend.starting.is_none());
    w.app_mut().settings.set("localsend/receive", true);
    w.h.step();
    w.until("step 8", |a: &App| a.ui_localsend.receiving.is_some());
    let peer = Peer {
        name: "Lana".into(),
        model: String::new(),
        address: local(w.app().ui_localsend.receiving.as_ref().unwrap()),
        fingerprint: identity(0).fingerprint.clone(),
    };
    let file = w.dir.join("hola.txt");
    std::fs::write(&file, "hola").unwrap();
    let send = || Sending::start(&identity(1), "Espeon", &peer, vec![file.clone()], None, || ());
    let sending = send();
    w.until("step 9", |a: &App| a.ui_localsend.asked.is_some());
    w.settle();
    // No key says yes.
    w.key(NONE, Key::Enter);
    w.settle();
    assert!(w.app().ui_localsend.asked.is_some() && !folder.exists());
    std::thread::sleep(SETTLE);
    w.settle();
    w.button("Recibir");
    w.until("step 10", |a: &App| a.note.as_deref().is_some_and(|n| n.contains("hola.txt")));
    assert_eq!(std::fs::read_to_string(folder.join("hola.txt")).unwrap(), "hola");
    drop(sending);
    // And no is no.
    let sending = send();
    w.until("step 11", |a: &App| a.ui_localsend.asked.is_some());
    w.settle();
    std::thread::sleep(SETTLE);
    w.settle();
    w.button("Rechazar");
    let since = Instant::now();
    while sending.progress().stage != Stage::Ended(End::Rejected) {
        assert!(since.elapsed() < Duration::from_secs(20), "{:?}", sending.progress());
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
    // Turned off: the port is closed.
    w.app_mut().settings.set("localsend/receive", false);
    w.h.step();
    assert!(w.app().ui_localsend.receiving.is_none());
    let since = Instant::now();
    while std::net::TcpStream::connect(peer.address).is_ok() {
        assert!(since.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(20));
    }
}
