//! SHR: a real server on this computer's own address, and what a stranger
//! could ask it for.

use super::*;

struct Case {
    dir: PathBuf,
    share: Option<Share>,
}

impl Case {
    fn new(name: &str) -> Case {
        let dir = std::env::temp_dir().join(format!("lana-share-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let shared = dir.join("shared");
        std::fs::create_dir_all(shared.join("sub <b>")).unwrap();
        std::fs::write(dir.join("outside.txt"), "outside").unwrap();
        std::fs::write(shared.join("ñ & 100%.txt"), "0123456789").unwrap();
        std::fs::write(shared.join("page.html"), "<script>1</script>").unwrap();
        std::fs::write(shared.join("sub <b>/in.png"), "png").unwrap();
        std::fs::write(shared.join(".secret"), "secret").unwrap();
        std::fs::create_dir(shared.join(".ssh")).unwrap();
        std::fs::write(shared.join(".ssh/key"), "secret").unwrap();
        std::os::unix::fs::symlink(dir.join("outside.txt"), shared.join("link.txt")).unwrap();
        std::os::unix::fs::symlink(&dir, shared.join("up")).unwrap();
        std::os::unix::fs::symlink("page.html", shared.join("inner")).unwrap();
        let share = Share::start_at(&shared, Ipv4Addr::LOCALHOST, &[0], false, Texts::default(), || ()).unwrap();
        Case { dir, share: Some(share) }
    }

    fn raw(&self, text: &str) -> String {
        let mut s = TcpStream::connect(self.share.as_ref().unwrap().address).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        s.write_all(text.as_bytes()).unwrap();
        let mut out = Vec::new();
        let _ = s.read_to_end(&mut out);
        String::from_utf8_lossy(&out).into_owned()
    }

    /// Below the secret of the link, as it is written.
    fn get(&self, path: &str) -> String {
        let token = &self.share.as_ref().unwrap().inner.token;
        self.raw(&format!("GET /{token}/{path} HTTP/1.1\r\nHost: x\r\n\r\n"))
    }
}

impl Drop for Case {
    fn drop(&mut self) {
        self.share = None;
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn shr_a_folder_is_seen_and_its_files_taken() {
    let c = Case::new("seen");
    let page = c.get("");
    assert!(page.starts_with("HTTP/1.1 200"), "{page}");
    assert!(page.contains("ñ &amp; 100%.txt") && page.contains("sub &lt;b&gt;"), "{page}");
    assert!(page.contains("%C3%B1%20%26%20100%25.txt"), "{page}");
    assert!(page.contains("Content-Security-Policy: default-src 'none'"));
    let file = c.get("%C3%B1%20%26%20100%25.txt");
    assert!(file.starts_with("HTTP/1.1 200") && file.ends_with("\r\n\r\n0123456789"), "{file}");
    assert!(file.contains("nosniff") && file.contains("no-store"));
    // A page or program that is in the folder is saved, never run.
    let html = c.get("page.html");
    assert!(html.contains("attachment;") && html.contains("application/octet-stream"), "{html}");
    let sub = c.get("sub%20%3Cb%3E/");
    assert!(sub.contains("in.png"), "{sub}");
    assert!(c.get("sub%20%3Cb%3E/in.png").contains("image/png"));
    let taken = c.share.as_ref().unwrap().taken();
    assert_eq!(taken.files, 3);
    assert_eq!(taken.last.unwrap().0, "in.png");
}

#[test]
fn shr_nothing_outside_the_folder_nor_hidden_is_reached() {
    let c = Case::new("out");
    let page = c.get("");
    for name in ["secret", ".ssh", "link.txt", "inner", "\"up", "/up"] {
        assert!(!page.contains(name), "{name}: {page}");
    }
    for path in [
        "../outside.txt",
        "%2e%2e/outside.txt",
        "..%2foutside.txt",
        "%2E%2E%2Foutside.txt",
        "sub%20%3Cb%3E/../../outside.txt",
        "/etc/passwd",
        "%2fetc%2fpasswd",
        "link.txt",
        "inner",
        "up/outside.txt",
        "up/",
        ".secret",
        "%2esecret",
        ".ssh/key",
        ".",
        "page.html%00.png",
        "page.html/x",
        "%zz",
        "not-there",
    ] {
        let got = c.get(path);
        assert!(got.starts_with("HTTP/1.1 404"), "{path}: {got}");
        assert!(!got.contains("outside") && !got.contains("root:"), "{path}: {got}");
    }
}

#[test]
fn shr_without_the_link_there_is_nothing() {
    let c = Case::new("link");
    let token = c.share.as_ref().unwrap().inner.token.clone();
    assert_eq!(token.len(), 32);
    for path in [
        "/".to_string(),
        "/page.html".into(),
        format!("/{}/", &token[1..]),
        format!("/{}/", token.to_uppercase() + "x"),
    ] {
        let got = c.raw(&format!("GET {path} HTTP/1.1\r\nHost: x\r\n\r\n"));
        assert!(got.starts_with("HTTP/1.1 404") && got.ends_with("\r\n\r\n"), "{path}: {got}");
    }
    // Only to read.
    for method in ["POST", "PUT", "DELETE"] {
        let got = c.raw(&format!("{method} /{token}/page.html HTTP/1.1\r\nHost: x\r\n\r\n"));
        assert!(got.starts_with("HTTP/1.1 405"), "{method}: {got}");
    }
    assert_eq!(c.raw("garbage\r\n\r\n"), "");
}

#[test]
fn shr_parts_of_a_file() {
    assert_eq!(range(None, 10), Ok(None));
    assert_eq!(range(Some("bytes=2-4"), 10), Ok(Some((2, 4))));
    assert_eq!(range(Some("bytes=2-"), 10), Ok(Some((2, 9))));
    assert_eq!(range(Some("bytes=-3"), 10), Ok(Some((7, 9))));
    assert_eq!(range(Some("bytes=-30"), 10), Ok(Some((0, 9))));
    assert_eq!(range(Some("bytes=2-99"), 10), Ok(Some((2, 9))));
    assert_eq!(range(Some("bytes=10-"), 10), Err(()));
    assert_eq!(range(Some("bytes=-0"), 10), Err(()));
    assert_eq!(range(Some("bytes=0-"), 0), Err(()));
    assert_eq!(range(Some("bytes=5-2"), 10), Ok(None));
    assert_eq!(range(Some("bytes=0-1,4-5"), 10), Ok(None));
    let c = Case::new("range");
    let token = c.share.as_ref().unwrap().inner.token.clone();
    let got = c.raw(&format!("GET /{token}/%C3%B1%20%26%20100%25.txt HTTP/1.1\r\nRange: bytes=3-5\r\n\r\n"));
    assert!(
        got.starts_with("HTTP/1.1 206") && got.contains("bytes 3-5/10") && got.ends_with("\r\n\r\n345"),
        "{got}"
    );
}

#[test]
fn shr_it_ends_when_told_to() {
    let mut c = Case::new("end");
    // Enough for the client not to have it all yet.
    let big = File::create(c.dir.join("shared/big")).unwrap();
    big.set_len(200_000_000).unwrap();
    let share = c.share.take().unwrap();
    let address = share.address;
    let mut s = TcpStream::connect(address).unwrap();
    s.write_all(format!("GET /{}/big HTTP/1.1\r\n\r\n", share.inner.token).as_bytes()).unwrap();
    let mut some = [0u8; 1000];
    s.read_exact(&mut some).unwrap();
    drop(share);
    assert!(TcpStream::connect(address).is_err());
    let mut rest = Vec::new();
    let _ = s.read_to_end(&mut rest);
    assert!(rest.len() < 200_000_000, "{}", rest.len());
}

#[test]
fn shr_the_networks_there_are() {
    let ip = |s: &str| s.parse::<Ipv4Addr>().unwrap();
    assert_eq!(net_kind("tailscale0", ip("100.104.1.2")), Some(NetKind::Tailscale));
    assert_eq!(net_kind("enp7s0f1", ip("192.168.1.68")), Some(NetKind::Local));
    // An address like Tailscale's on another network is not Tailscale.
    assert_eq!(net_kind("wlp8s0", ip("100.104.1.2")), Some(NetKind::Local));
    assert_eq!(net_kind("mainwg", ip("10.253.253.24")), Some(NetKind::Other));
    for (name, address) in [
        ("lo", "127.0.0.1"),
        ("podman0", "10.88.0.1"),
        ("docker0", "172.17.0.1"),
        ("eth0", "169.254.3.4"),
    ] {
        assert_eq!(net_kind(name, ip(address)), None, "{name}");
    }
}

#[test]
fn shr_stopping_cuts_who_was_already_in() {
    let mut c = Case::new("cut");
    let share = c.share.take().unwrap();
    let mut s = TcpStream::connect(share.address).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let ask = format!("GET /{}/ HTTP/1.1\r\n\r\n", share.inner.token);
    s.write_all(&ask.as_bytes()[..10]).unwrap();
    let start = std::time::Instant::now();
    while share.inner.clients.lock().unwrap().is_empty() {
        assert!(start.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(10));
    }
    drop(share);
    let _ = s.write_all(&ask.as_bytes()[10..]);
    let mut out = Vec::new();
    let _ = s.read_to_end(&mut out);
    assert_eq!(String::from_utf8_lossy(&out), "");
}

#[test]
fn shr_who_has_no_link_cannot_fill_the_places() {
    let c = Case::new("full");
    let address = c.share.as_ref().unwrap().address;
    let silent: Vec<TcpStream> = (0..60).map(|_| TcpStream::connect(address).unwrap()).collect();
    assert!(c.get("").starts_with("HTTP/1.1 200"));
    assert!(c.share.as_ref().unwrap().inner.clients.lock().unwrap().len() <= MAX_OF_ADDRESS);
    drop(silent);
    // Those who showed it keep their place.
    let from = |n: u8| IpAddr::V4(Ipv4Addr::new(10, 0, 0, n));
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let stream = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let client = |number: u64, from, known| Client {
        number,
        from,
        known,
        stream: stream.try_clone().unwrap(),
    };
    let mut clients: Vec<Client> = (0..MAX_CLIENTS as u8).map(|n| client(n.into(), from(n), n != 5)).collect();
    assert!(make_room(&mut clients, from(200)));
    assert!(clients.len() == MAX_CLIENTS - 1 && clients.iter().all(|c| c.known));
    clients.push(client(99, from(200), true));
    assert!(!make_room(&mut clients, from(201)) && clients.len() == MAX_CLIENTS);
}

#[test]
fn shr_odd_dates_and_large_folders_are_listed() {
    let c = Case::new("odd");
    let sub = c.dir.join("shared/sub <b>");
    let file = File::create(sub.join("far")).unwrap();
    // Not every disk keeps such a date; the text is tried by itself too.
    let far = SystemTime::UNIX_EPOCH + Duration::from_secs(10_000_000_000_000);
    let _ = file.set_modified(far);
    assert_eq!(date_text(far), "");
    assert!(date_text(SystemTime::now()).starts_with("20"));
    assert!(c.get("sub%20%3Cb%3E/").contains(">far<"));
    for i in 0..MAX_ROWS + 5 {
        File::create(sub.join(format!("f{i}"))).unwrap();
    }
    let root = Root::open(&sub).unwrap();
    let Ok(Found::Folder(items, more)) = root.find(&[]) else { panic!() };
    assert_eq!((items.len(), more), (MAX_ROWS, 7));
}

#[test]
fn shr_a_download_goes_on_only_with_the_same_file() {
    let c = Case::new("tag");
    let token = c.share.as_ref().unwrap().inner.token.clone();
    let ask = |tag: &str, range: &str| {
        c.raw(&format!(
            "GET /{token}/%C3%B1%20%26%20100%25.txt HTTP/1.1\r\nRange: {range}\r\nIf-Range: {tag}\r\n\r\n"
        ))
    };
    let first = c.get("%C3%B1%20%26%20100%25.txt");
    let tag = first.lines().find_map(|l| l.strip_prefix("ETag: ")).unwrap().to_string();
    assert!(ask(&tag, "bytes=3-5").ends_with("\r\n\r\n345"));
    assert!(ask("\"other\"", "bytes=3-5").ends_with("\r\n\r\n0123456789"));
    let beyond = ask(&tag, "bytes=50-");
    assert!(beyond.starts_with("HTTP/1.1 416") && beyond.contains("bytes */10"), "{beyond}");
    // The whole file twice; the parts that only try are not counted.
    assert!(ask(&tag, "bytes=0-1").starts_with("HTTP/1.1 206"));
    assert_eq!(c.share.as_ref().unwrap().taken().files, 2);
}

/// As when a program is being started while the sharing ends.
#[cfg(target_os = "linux")]
#[test]
fn shr_the_port_ends_for_its_copies_too() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let address = listener.local_addr().unwrap();
    let copy = listener.try_clone().unwrap();
    drop(listener);
    assert!(TcpStream::connect(address).is_ok());
    deafen(&copy);
    assert!(TcpStream::connect(address).is_err());
}
