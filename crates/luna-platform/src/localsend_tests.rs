//! LSD: Lana against Lana, on this computer's own address only: nothing of
//! this goes out to a network.

use super::receive::{self as r, Config, Event, Receiver};
use super::search::{look_up, NotFound, Search};
use super::send::{End, Progress, Sending, Stage};
use super::*;
use luna_core::i18n::Lang;
use std::sync::mpsc::{channel, Receiver as Rx};
use std::sync::OnceLock;

/// What a device that is this computer says it is.
const HERE: &str = if cfg!(target_os = "macos") {
    "macOS"
} else if cfg!(windows) {
    "Windows"
} else {
    "Linux"
};

/// RSA keys take a moment to be made: two for all the tests.
fn identity(which: usize) -> Arc<Identity> {
    static MADE: [OnceLock<Arc<Identity>>; 2] = [OnceLock::new(), OnceLock::new()];
    MADE[which].get_or_init(|| Arc::new(Identity::create().unwrap())).clone()
}

struct Case {
    dir: PathBuf,
    folder: PathBuf,
    receiver: Option<Receiver>,
    events: Rx<Event>,
}

impl Case {
    fn new(name: &str) -> Case {
        let dir = std::env::temp_dir().join(format!("lana-localsend-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("from")).unwrap();
        let folder = dir.join("Downloads/LocalSend");
        let (tx, events) = channel();
        let config = Config {
            identity: identity(0),
            name: "Receiver".into(),
            folder: folder.clone(),
            lang: Lang::En,
            interfaces: Vec::new(),
        };
        let receiver = Receiver::start_at(config, (Ipv4Addr::LOCALHOST, 0).into(), None, move |e| {
            let _ = tx.send(e);
        })
        .unwrap();
        Case {
            dir,
            folder,
            receiver: Some(receiver),
            events,
        }
    }

    fn there(&self) -> &Receiver {
        self.receiver.as_ref().unwrap()
    }

    fn peer(&self) -> Peer {
        Peer {
            name: "Receiver".into(),
            model: String::new(),
            address: (Ipv4Addr::LOCALHOST, self.there().port()).into(),
            fingerprint: identity(0).fingerprint.clone(),
        }
    }

    fn file(&self, name: &str, text: &[u8]) -> PathBuf {
        let path = self.dir.join("from").join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        path
    }

    fn send(&self, paths: &[PathBuf]) -> Sending {
        Sending::start(&identity(1), "Sender", &self.peer(), paths.to_vec(), None, || ())
    }

    /// The next event that is not only something to draw.
    fn event(&self) -> Event {
        loop {
            match self.events.recv_timeout(Duration::from_secs(20)).expect("an event") {
                Event::Moved => {}
                e => return e,
            }
        }
    }

    fn asked(&self) -> receive::Offer {
        match self.event() {
            Event::Asks(offer) => offer,
            e => panic!("{e:?}"),
        }
    }

    /// What is asked, by hand.
    fn call(&self, method: &str, path: &str, body: Option<&Value>) -> (u16, Value) {
        call(self.peer().address, method, path, body)
    }

    fn question(&self, files: Value) -> Value {
        json!({ "info": about(&identity(1), "Sender", PORT), "files": files })
    }

    /// All that is in the folder, with its text.
    fn came(&self) -> Vec<(String, String)> {
        fn walk(base: &Path, at: &Path, out: &mut Vec<(String, String)>) {
            for e in std::fs::read_dir(at).into_iter().flatten().flatten() {
                let path = e.path();
                let name = path.strip_prefix(base).unwrap().to_string_lossy().into_owned();
                if path.is_dir() {
                    out.push((format!("{name}/"), String::new()));
                    walk(base, &path, out);
                } else {
                    out.push((name, String::from_utf8_lossy(&std::fs::read(&path).unwrap()).into_owned()));
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.folder, &self.folder, &mut out);
        out.sort();
        out
    }
}

impl Drop for Case {
    fn drop(&mut self) {
        self.receiver = None;
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn call(address: SocketAddr, method: &str, path: &str, body: Option<&Value>) -> (u16, Value) {
    let config = identity(1).client().unwrap();
    let mut call = connect(&config, address, None, Duration::from_secs(5), &[]).unwrap();
    let (status, body) = call.ask(method, path, body).unwrap();
    (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
}

fn ended(sending: &Sending) -> End {
    let since = Instant::now();
    loop {
        if let Progress { stage: Stage::Ended(end), .. } = sending.progress() {
            return end;
        }
        assert!(since.elapsed() < Duration::from_secs(20), "{:?}", sending.progress());
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn sent() -> End {
    End::Sent {
        failed: Vec::new(),
        unwanted: 0,
    }
}

#[test]
fn lsd_files_and_folders_go_and_come() {
    let c = Case::new("whole");
    let big: Vec<u8> = (0..3_000_000u32).map(|i| b'a' + (i % 23) as u8).collect();
    let one = c.file("ñ & 100%.txt", b"hello");
    std::fs::File::options()
        .write(true)
        .open(&one)
        .unwrap()
        .set_modified(std::time::UNIX_EPOCH + Duration::from_secs(1_000_000_000))
        .unwrap();
    c.file("photos/a.jpg", &big);
    c.file("photos/deep/empty", b"");
    std::os::unix::fs::symlink("/etc/passwd", c.dir.join("from/photos/link")).unwrap();
    let paths = [one, c.dir.join("from/photos")];
    let sending = c.send(&paths);
    let offer = c.asked();
    assert_eq!((offer.name.as_str(), offer.count, offer.total), ("Sender", 3, 3_000_005));
    assert_eq!(
        offer.files.iter().map(|f| f.0.as_str()).collect::<Vec<_>>(),
        ["photos/a.jpg", "photos/deep/empty", "ñ & 100%.txt"]
    );
    // Nothing is written until somebody says yes.
    assert!(!c.folder.exists());
    assert_eq!(sending.progress().stage, Stage::Waiting);
    c.there().answer(&offer.id, true);
    assert_eq!(ended(&sending), sent());
    let p = sending.progress();
    assert_eq!((p.done, p.files, p.bytes, p.total), (3, 3, 3_000_005, 3_000_005));
    let Event::Received {
        files, failed: 0, cut: false, ..
    } = c.event()
    else {
        panic!()
    };
    assert_eq!(files.len(), 3);
    assert_eq!(std::fs::read(c.folder.join("photos/a.jpg")).unwrap(), big);
    let meta = std::fs::metadata(c.folder.join("ñ & 100%.txt")).unwrap();
    assert_eq!(meta.modified().unwrap(), std::time::UNIX_EPOCH + Duration::from_secs(1_000_000_000));
    // Again: beside what was there, never over it nor mixed with it.
    let sending = c.send(&paths);
    c.there().answer(&c.asked().id, true);
    assert_eq!(ended(&sending), sent());
    let names: Vec<String> = c.came().into_iter().map(|f| f.0).filter(|n| !n.contains("deep")).collect();
    assert_eq!(
        names,
        [
            "photos (copy)/",
            "photos (copy)/a.jpg",
            "photos/",
            "photos/a.jpg",
            "ñ & 100% (copy).txt",
            "ñ & 100%.txt"
        ]
    );
}

#[test]
fn lsd_no_means_no_and_not_again_at_once() {
    let c = Case::new("no");
    let file = c.file("a.txt", b"hello");
    let sending = c.send(std::slice::from_ref(&file));
    let offer = c.asked();
    // An answer to another question is no answer to this one.
    c.there().answer("other", true);
    c.there().answer(&offer.id, false);
    assert_eq!(ended(&sending), End::Rejected);
    assert_eq!(ended(&c.send(&[file])), End::TooMany);
    assert!(c.there().offer().is_none() && !c.folder.exists());
    let secs: Vec<u64> = [1, 2, 3, 9, 4_000_000].map(|n| r::quiet(n).as_secs()).to_vec();
    assert_eq!(secs, [10, 30, 90, 3600, 3600]);
}

#[test]
fn lsd_either_side_can_stop() {
    let c = Case::new("stop");
    c.file("dir/sub/big", &vec![b'x'; 200_000_000]);
    let big = c.dir.join("from/dir");
    // While it is being asked, from there.
    let sending = c.send(std::slice::from_ref(&big));
    c.asked();
    sending.cancel();
    assert!(matches!(c.event(), Event::Gone(_)));
    assert_eq!(ended(&sending), End::Cancelled);
    assert!(c.there().offer().is_none());
    // While it comes, from there and from here.
    for here in [false, true] {
        let sending = c.send(std::slice::from_ref(&big));
        c.there().answer(&c.asked().id, true);
        let since = Instant::now();
        while c.there().coming().is_none_or(|p| p.bytes == 0) {
            assert!(since.elapsed() < Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(1));
        }
        if here {
            c.there().cancel();
        } else {
            sending.cancel();
        }
        let end = ended(&sending);
        assert!(
            if here {
                matches!(end, End::Stopped | End::Failed(_))
            } else {
                end == End::Cancelled
            },
            "{here} {end:?}"
        );
        let Event::Received { files, failed: 1, .. } = c.event() else { panic!() };
        assert!(files.is_empty());
        // Not even the half that had come.
        let since = Instant::now();
        while !c.came().is_empty() {
            assert!(
                since.elapsed() < Duration::from_secs(10),
                "{:?}",
                c.came().iter().map(|f| &f.0).collect::<Vec<_>>()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

#[test]
fn lsd_only_what_was_accepted_and_from_who_asked() {
    let c = Case::new("strict");
    let accept = |files: Value| {
        let (address, question) = (c.peer().address, c.question(files));
        let asking = std::thread::spawn(move || call(address, "POST", "/prepare-upload", Some(&question)));
        c.there().answer(&c.asked().id, true);
        asking.join().unwrap()
    };
    let put = |path: &str, text: &str| {
        let config = identity(1).client().unwrap();
        let mut call = connect(&config, c.peer().address, None, Duration::from_secs(5), &[]).unwrap();
        // As the official app: in pieces, with no length before.
        let head = format!("POST {API}{path} HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\n\r\n");
        call.tls.write_all(head.as_bytes()).unwrap();
        for piece in text.as_bytes().chunks(3) {
            call.tls.write_all(format!("{:x}\r\n", piece.len()).as_bytes()).unwrap();
            call.tls.write_all(piece).unwrap();
            call.tls.write_all(b"\r\n").unwrap();
        }
        call.tls.write_all(b"0\r\n\r\n").unwrap();
        call.answer().unwrap().0
    };
    assert_eq!(put("/upload?sessionId=x&fileId=a&token=x", "hello"), 403);
    let sum = hex(&Sha256::digest(b"hello")).to_lowercase();
    let (status, said) = accept(json!({
        "a": { "id": "a", "fileName": "a.txt", "size": 5, "fileType": "text/plain", "sha256": sum },
        "b": { "id": "b", "fileName": "b.txt", "size": 5, "fileType": "text/plain" },
    }));
    assert_eq!(status, 200);
    // One at a time.
    assert_eq!(
        c.call("POST", "/prepare-upload", Some(&c.question(json!({ "a": { "fileName": "c", "size": 1 } }))))
            .0,
        409
    );
    let session = said["sessionId"].as_str().unwrap();
    let (a, b) = (said["files"]["a"].as_str().unwrap(), said["files"]["b"].as_str().unwrap());
    let path = |id: &str, token: &str| format!("/upload?sessionId={session}&fileId={id}&token={token}");
    assert_eq!(put("/upload?fileId=a", "hello"), 400);
    assert_eq!(put(&path("a", b), "hello"), 403);
    assert_eq!(put(&path("c", a), "hello"), 403);
    assert_eq!(put(&format!("/upload?sessionId=x&fileId=a&token={a}"), "hello"), 403);
    // Damaged on its way: it may come again.
    assert_eq!(put(&path("a", a), "jello"), 422);
    assert_eq!(put(&path("a", a), "hello"), 200);
    assert_eq!(put(&path("a", a), "hello"), 403);
    // More than was said, and it is not taken.
    assert_eq!(put(&path("b", b), "hello and more"), 500);
    let Event::Received {
        files, failed: 1, cut: false, ..
    } = c.event()
    else {
        panic!()
    };
    assert_eq!(files, [c.folder.join("a.txt")]);
    assert_eq!(c.came(), [("a.txt".to_string(), "hello".to_string())]);
    // Over: nothing more comes in.
    assert_eq!(put(&path("b", b), "hello"), 403);
}

#[test]
fn lsd_no_name_leaves_the_folder() {
    let parts = |n: &str| r::safe_parts(n).map(|p| p.join("|"));
    for bad in [
        "../x",
        "a/../../x",
        "/etc/passwd",
        "..",
        ".",
        "",
        "a\\..\\..\\x",
        "\\x",
        "a\0/\u{202e}..",
        ".\u{200e}./x",
        "..\n/x",
        "//x",
    ] {
        assert_eq!(parts(bad), None, "{bad:?}");
    }
    assert_eq!(parts("a/b.txt").unwrap(), "a|b.txt");
    assert_eq!(parts("a\\b.txt").unwrap(), "a|b.txt");
    assert_eq!(parts("photo\u{202e}gpj.sh").unwrap(), "photogpj.sh");
    assert_eq!(parts("a\nb").unwrap(), "ab");
    let long = parts(&format!("{}.jpeg", "ñ".repeat(300))).unwrap();
    assert!(long.len() <= 200 && long.ends_with("ñ.jpeg"));
    assert_eq!(parts(&vec!["a"; 40].join("/")), None);
    let q = r::queries("a=1&b=%2F+x&c&d=%zz");
    assert_eq!((q.len(), q["a"].as_str(), q["b"].as_str()), (2, "1", "/ x"));

    let c = Case::new("names");
    for (what, status) in [
        (json!({ "a": { "fileName": "../../x", "size": 1 } }), 400),
        (json!({ "a": { "fileName": "x", "size": -1 } }), 400),
        (json!({ "a": { "fileName": "x", "size": u64::MAX }, "b": { "fileName": "y", "size": 1 } }), 400),
        (json!({ "a": { "size": 1 } }), 400),
        (json!({}), 400),
        (json!([]), 400),
    ] {
        assert_eq!(c.call("POST", "/prepare-upload", Some(&c.question(what.clone()))).0, status, "{what}");
    }
    // Saying to be another than the certificate shown.
    let mut ask = c.question(json!({ "a": { "fileName": "x", "size": 1 } }));
    ask["info"]["fingerprint"] = json!(identity(0).fingerprint);
    assert_eq!(c.call("POST", "/prepare-upload", Some(&ask)).0, 403);
    assert_eq!(c.call("GET", "/nothing", None).0, 404);
    assert_eq!(c.call("GET", "/upload", None).0, 405);
    assert!(c.there().offer().is_none() && !c.folder.exists());
}

#[test]
fn lsd_devices_are_found_and_known_by_their_certificate() {
    let c = Case::new("who");
    let address = c.peer().address;
    // Among the silent ones, and once however many times it is asked.
    let silent: SocketAddr = (Ipv4Addr::LOCALHOST, 1).into();
    let search = Search::over(&identity(1), vec![silent, address, silent, address], None, || ()).unwrap();
    let since = Instant::now();
    while search.busy() {
        assert!(since.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(10));
    }
    let peers = search.peers();
    assert_eq!((peers.len(), peers[0].name.as_str(), peers[0].model.as_str()), (1, "Receiver", HERE));
    assert_eq!((peers[0].address, &peers[0].fingerprint), (address, &identity(0).fingerprint));
    // Not itself.
    let search = Search::over(&identity(0), vec![address], None, || ()).unwrap();
    while search.busy() {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(search.peers().is_empty());
    // By an address that was typed.
    assert_eq!(look_up(&identity(1), &format!(" localhost:{} ", address.port())).unwrap(), peers[0]);
    assert_eq!(look_up(&identity(1), "127.0.0.1:1"), Err(NotFound::Silent));
    let plain = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = plain.local_addr().unwrap().port();
    let other = std::thread::spawn(move || {
        let (mut s, _) = plain.accept().unwrap();
        let _ = s.write_all(b"HTTP/1.1 400 Bad Request\r\n\r\n");
        let _ = s.read(&mut [0u8; 9000]);
    });
    assert_eq!(look_up(&identity(1), &format!("127.0.0.1:{port}")), Err(NotFound::Other));
    other.join().unwrap();
    // Somebody else at the address of the one chosen: told nothing.
    let mut wrong = c.peer();
    wrong.fingerprint = "0".repeat(64);
    let file = c.file("a", b"secret");
    let sending = Sending::start(&identity(1), "Sender", &wrong, vec![file], None, || ());
    assert_eq!(ended(&sending), End::Stranger);
    assert!(c.there().offer().is_none());
    // Searched for by its words, in any order.
    let mut two = peers.clone();
    two.push(Peer {
        name: "Espeon".into(),
        model: "iPhone".into(),
        address: ([192, 168, 1, 7], PORT).into(),
        fingerprint: String::new(),
    });
    assert_eq!(matching(&two, "iph esp"), [1]);
    assert_eq!(matching(&two, "168.1.7"), [1]);
    assert_eq!(matching(&two, ""), [0, 1]);
    assert!(matching(&two, "umbreon").is_empty());
}

#[test]
fn lsd_who_registers_is_listed_only_with_its_own_certificate() {
    let c = Case::new("register");
    let mine = about(&identity(1), "Sender\u{202e}\n", PORT);
    let mut other = mine.clone();
    other["fingerprint"] = json!("0".repeat(64));
    for lie in [other, json!("x"), json!({})] {
        let (status, said) = c.call("POST", "/register", Some(&lie));
        assert_eq!((status, said["alias"].as_str()), (200, Some("Receiver")));
    }
    assert!(c.there().peers().is_empty());
    c.call("POST", "/register", Some(&mine));
    let peers = c.there().peers();
    assert_eq!((peers.len(), peers[0].name.as_str(), peers[0].address.port()), (1, "Sender", PORT));
}

/// By datagrams to this computer alone: what is heard is answered with
/// `register`, after seeing that it is who it says.
#[test]
fn lsd_who_announces_itself_is_answered() {
    let there = Case::new("announced");
    let dir = std::env::temp_dir();
    let udp = std::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let free = udp.local_addr().unwrap().port();
    drop(udp);
    let config = Config {
        identity: identity(1),
        name: "Listener".into(),
        folder: dir.join("lana-localsend-never"),
        lang: Lang::En,
        interfaces: Vec::new(),
    };
    let listening = Receiver::start_at(config, (Ipv4Addr::LOCALHOST, 0).into(), Some((Vec::new(), free)), |_| ()).unwrap();
    let mut said = about(&identity(0), "Receiver", there.there().port());
    said["announce"] = json!(true);
    let udp = std::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let since = Instant::now();
    while listening.peers().is_empty() {
        assert!(since.elapsed() < Duration::from_secs(20));
        udp.send_to(said.to_string().as_bytes(), (Ipv4Addr::LOCALHOST, free)).unwrap();
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(listening.peers()[0].name, "Receiver");
    // The other one knows this one now too: it showed its certificate.
    let since = Instant::now();
    while there.there().peers().is_empty() {
        assert!(since.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(there.there().peers()[0].fingerprint, identity(1).fingerprint);
    // What is not worth a call.
    let from: SocketAddr = ([192, 168, 1, 9], 1234).into();
    let read = |v: &Value, from| search::read_heard(v.to_string().as_bytes(), from, &identity(1).fingerprint);
    assert!(read(&said, from).is_some_and(|h| h.asks));
    assert!(read(&said, ([8, 8, 8, 8], 1).into()).is_none(), "of the internet");
    assert!(read(&about(&identity(1), "me", PORT), from).is_none(), "itself");
    for (key, value) in [
        ("port", json!(22)),
        ("port", json!(99999)),
        ("protocol", json!("http")),
        ("fingerprint", json!("x")),
    ] {
        let mut bad = said.clone();
        bad[key] = value;
        assert!(read(&bad, from).is_none(), "{key}");
    }
}

#[test]
fn lsd_strangers_do_not_fill_it_nor_keep_it_open() {
    let c = Case::new("strangers");
    let address = c.peer().address;
    // Silent, and speaking no encryption.
    let idle: Vec<TcpStream> = (0..40).map(|_| TcpStream::connect(address).unwrap()).collect();
    let mut plain = TcpStream::connect(address).unwrap();
    plain.write_all(b"GET /api/localsend/v2/info HTTP/1.1\r\n\r\n").unwrap();
    assert_eq!(c.call("GET", "/info", None).0, 200);
    drop(idle);
    // Ends at once, with a question open, and the port with it.
    let mut c = c;
    let sending = c.send(&[c.file("a", b"x")]);
    c.asked();
    let since = Instant::now();
    c.receiver = None;
    assert!(since.elapsed() < Duration::from_secs(3), "{:?}", since.elapsed());
    assert!(TcpStream::connect(address).is_err());
    assert!(matches!(ended(&sending), End::Failed(_) | End::Rejected));
}

#[test]
fn lsd_the_identity_is_kept_and_only_for_its_owner() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = std::env::temp_dir().join(format!("lana-identity-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let file = dir.join("lana/localsend.identity");
    let first = Identity::load_or_create(&file).unwrap();
    assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
    assert_eq!(Identity::load_or_create(&file).unwrap().fingerprint, first.fingerprint);
    assert_eq!(first.fingerprint.len(), 64);
    std::fs::write(&file, "damaged").unwrap();
    assert_ne!(Identity::load_or_create(&file).unwrap().fingerprint, first.fingerprint);
    assert_eq!(std::fs::read_dir(file.parent().unwrap()).unwrap().count(), 1);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(own_name("  My\u{202e} laptop\n"), "My laptop");
}

#[test]
fn lsd_what_cannot_be_sent() {
    let c = Case::new("nothing");
    let none = c.dir.join("from");
    let names = |paths: &[PathBuf]| {
        let items = send::collect(paths, &AtomicBool::new(false))?;
        Ok::<_, End>(items.into_iter().map(|i| (i.name, i.size)).collect::<Vec<_>>())
    };
    assert_eq!(names(std::slice::from_ref(&none)), Err(End::NoFiles));
    assert!(matches!(names(&[none.join("not-there")]), Err(End::Failed(_))));
    let a = c.file("x/b/c", b"1");
    let b = c.file("x/a", b"12");
    assert_eq!(
        names(&[none.join("x"), a, b]).unwrap(),
        [("x/a".to_string(), 2), ("x/b/c".to_string(), 1), ("c".to_string(), 1), ("a".to_string(), 2),]
    );
}

/// A device of the test's that always gives the same answer.
fn device_that_says(status: u16) -> Peer {
    let tcp = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let address = tcp.local_addr().unwrap();
    std::thread::spawn(move || {
        let (stream, _) = tcp.accept().unwrap();
        let conn = rustls::ServerConnection::new(identity(0).server().unwrap()).unwrap();
        let mut tls = StreamOwned::new(conn, Wire::new(stream, Vec::new()).unwrap());
        let mut request = http::read_request(&mut tls).unwrap();
        let _ = http::Body::of(&mut tls, &mut request).whole(1 << 20);
        let with_pin = request.query == "pin=12%203";
        let status = if status == 200 && with_pin { 204 } else { status };
        let _ = http::write_head(&mut tls, status, &[("Content-Length", "0")]);
        tls.conn.send_close_notify();
        let _ = tls.flush();
    });
    Peer {
        name: "Test".into(),
        model: String::new(),
        address,
        fingerprint: identity(0).fingerprint.clone(),
    }
}

#[test]
fn lsd_what_the_other_side_answers() {
    let c = Case::new("answers");
    let file = c.file("a", b"x");
    let say = |status, pin: Option<&str>| {
        let peer = device_that_says(status);
        ended(&Sending::start(
            &identity(1),
            "Sender",
            &peer,
            vec![file.clone()],
            pin.map(str::to_string),
            || (),
        ))
    };
    assert_eq!(say(401, None), End::Pin(false));
    assert_eq!(say(401, Some("1")), End::Pin(true));
    assert_eq!(say(200, Some("12 3")), sent());
    assert_eq!(say(204, None), sent());
    assert_eq!(say(403, None), End::Rejected);
    assert_eq!(say(409, None), End::Busy);
    assert_eq!(say(429, None), End::TooMany);
    assert!(matches!(say(500, None), End::Failed(_)));
    assert!(matches!(say(200, None), End::Failed(_)));
}

/// What a stranger can do without any answer: ask and leave.
#[test]
fn lsd_asking_only_to_leave_costs_more_each_time() {
    let c = Case::new("leaves");
    let file = c.file("a", b"x");
    for _ in 0..2 {
        let sending = c.send(std::slice::from_ref(&file));
        let id = c.asked().id;
        drop(sending);
        assert_eq!(c.event(), Event::Gone(id));
    }
    assert_eq!(ended(&c.send(&[file])), End::TooMany);
}

#[test]
fn lsd_a_yes_with_nowhere_to_put_it_is_told() {
    let c = Case::new("nowhere");
    std::fs::create_dir_all(c.folder.parent().unwrap()).unwrap();
    std::fs::write(&c.folder, "a file in its place").unwrap();
    let sending = c.send(&[c.file("a", b"x")]);
    c.there().answer(&c.asked().id, true);
    assert!(matches!(c.event(), Event::Failed { .. }));
    assert!(matches!(ended(&sending), End::Failed(_)));
    assert_eq!(std::fs::read_to_string(&c.folder).unwrap(), "a file in its place");
}

#[test]
fn lsd_only_part_of_it_or_too_many_folders() {
    // Nothing public is looked at, whatever its card is called.
    let net = |address| crate::share::Net {
        address,
        interface: "eth0".into(),
        kind: crate::share::NetKind::Local,
    };
    let search = Search::start(&identity(1), &[net(Ipv4Addr::new(8, 8, 8, 8))], || ()).unwrap();
    assert!(!search.busy());
    let c = Case::new("folders");
    let many: serde_json::Map<String, Value> = (0..1001)
        .map(|i| (i.to_string(), json!({ "fileName": format!("d{i}/a"), "size": 0 })))
        .collect();
    assert_eq!(c.call("POST", "/prepare-upload", Some(&c.question(Value::Object(many)))).0, 413);
    // How a name ends is not hidden.
    assert_eq!(to_show("photo.jpg \u{3164}  \u{200b}  .exe"), "photo.jpg .exe");
    // One address cannot fill the list, and the oldest gives way.
    let peers = search::Peers::default();
    let peer = |i: usize, ip: [u8; 4]| Peer {
        name: "x".into(),
        model: String::new(),
        address: (ip, PORT).into(),
        fingerprint: i.to_string(),
    };
    for i in 0..600 {
        peers.add(peer(i, [10, 0, 0, 1]));
    }
    assert_eq!(peers.list().len(), 8);
    for i in 1000..1600 {
        peers.add(peer(i, [10, 1, (i / 250) as u8, (i % 250) as u8]));
    }
    assert!(peers.list().len() == 500 && peers.list().last().unwrap().fingerprint == "1599");
}
