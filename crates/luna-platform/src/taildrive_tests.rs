//! Taildrive against a small server of these tests, on a folder of theirs;
//! and, when `LANA_TAILDRIVE_TEST` says where one is, against Tailscale's
//! own (see `tdv_with_tailscales_own_server`). Never this computer's.

use super::*;
use luna_core::i18n::Lang;
use luna_core::jobs::{Answer as Said, Choice, Kind, Request};
use std::net::{TcpListener, TcpStream};
use std::sync::Mutex;

/// What the server does wrong.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Fault {
    None,
    /// The disk is full: everything is read, then refused.
    Full,
    /// Says it has it and kept half.
    Half,
    /// Half of what it announced comes down.
    HalfDown,
    /// Read only.
    ReadOnly,
}

struct Server {
    root: PathBuf,
    address: String,
    fault: Arc<Mutex<Fault>>,
}

fn answer(to: &mut TcpStream, status: u16, length: usize, body: &[u8]) {
    let _ = write!(to, "HTTP/1.1 {status} x\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n");
    let _ = to.write_all(body);
}

fn local(root: &Path, address: &str) -> PathBuf {
    let path = address.split_once("://").map_or(address, |(_, r)| &r[r.find('/').unwrap_or(r.len())..]);
    let text = String::from_utf8(crate::http::decode(path).unwrap()).unwrap();
    root.join(text.trim_matches('/'))
}

fn serve(mut to: TcpStream, root: &Path, fault: Fault) {
    let mut head = Vec::new();
    let mut byte = [0];
    while !head.ends_with(b"\r\n\r\n") {
        if to.read(&mut byte).unwrap_or(0) == 0 {
            return;
        }
        head.push(byte[0]);
    }
    let head = String::from_utf8(head).unwrap();
    let mut words = head.split_whitespace();
    let (method, asked) = (words.next().unwrap(), words.next().unwrap());
    let header = |name: &str| {
        let mut lines = head.lines().filter_map(|l| l.split_once(": "));
        lines.find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.to_string())
    };
    let path = local(root, asked);
    let length: u64 = header("content-length").map_or(0, |l| l.parse().unwrap());
    let mut body = Vec::new();
    let _ = (&mut to).take(length).read_to_end(&mut body);
    if body.len() as u64 != length {
        return;
    }
    if fault == Fault::ReadOnly && !["PROPFIND", "GET", "HEAD"].contains(&method) {
        return answer(&mut to, 403, 0, b"");
    }
    match method {
        "PROPFIND" => {
            let Ok(meta) = std::fs::metadata(&path) else {
                return answer(&mut to, 404, 0, b"");
            };
            let mut xml = String::from("<?xml version=\"1.0\"?><D:multistatus xmlns:D=\"DAV:\">");
            let mut one = |href: &str, meta: &std::fs::Metadata| {
                let kind = if meta.is_dir() { "<D:collection/>" } else { "" };
                let size = meta.len();
                xml += &format!("<D:response><D:href>{href}</D:href><D:propstat><D:prop><D:resourcetype>{kind}</D:resourcetype><D:getcontentlength>{size}</D:getcontentlength><D:getlastmodified>Wed, 01 Jan 2025 00:00:00 GMT</D:getlastmodified></D:prop></D:propstat></D:response>");
            };
            one(asked, &meta);
            if meta.is_dir() && header("depth").as_deref() == Some("1") {
                for e in std::fs::read_dir(&path).unwrap().flatten() {
                    let name = core::encode(e.file_name().to_str().unwrap());
                    one(&format!("{}/{name}", asked.trim_end_matches('/')), &e.metadata().unwrap());
                }
            }
            xml += "</D:multistatus>";
            answer(&mut to, 207, xml.len(), xml.as_bytes());
        }
        "GET" | "HEAD" => match std::fs::read(&path) {
            Ok(all) if method == "HEAD" => answer(&mut to, 200, all.len(), b""),
            Ok(all) if fault == Fault::HalfDown => answer(&mut to, 200, all.len(), &all[..all.len() / 2]),
            Ok(all) => answer(&mut to, 200, all.len(), &all),
            Err(_) => answer(&mut to, 404, 0, b""),
        },
        "PUT" => match fault {
            Fault::Full => {
                std::fs::write(&path, &body[..body.len() / 3]).unwrap();
                answer(&mut to, 507, 0, b"");
            }
            Fault::Half => {
                std::fs::write(&path, &body[..body.len() / 2]).unwrap();
                answer(&mut to, 201, 0, b"");
            }
            _ => {
                let status = if std::fs::write(&path, &body).is_ok() { 201 } else { 409 };
                answer(&mut to, status, 0, b"");
            }
        },
        "MOVE" => {
            let dest = local(root, &header("destination").unwrap());
            assert_eq!(header("overwrite").as_deref(), Some("F"));
            let status = if dest.exists() {
                412
            } else if std::fs::rename(&path, &dest).is_ok() {
                201
            } else {
                404
            };
            answer(&mut to, status, 0, b"");
        }
        "MKCOL" => {
            let status = if std::fs::create_dir(&path).is_ok() { 201 } else { 405 };
            answer(&mut to, status, 0, b"");
        }
        "DELETE" => {
            let gone = if path.is_dir() {
                std::fs::remove_dir_all(&path)
            } else {
                std::fs::remove_file(&path)
            };
            answer(&mut to, if gone.is_ok() { 204 } else { 404 }, 0, b"");
        }
        _ => answer(&mut to, 501, 0, b""),
    }
}

/// A tailnet `net` with the device `dash` sharing `fotos` and `b c`, and a
/// folder `aqui` of this computer beside it.
fn server(name: &str) -> (Server, PathBuf) {
    let dir = std::env::temp_dir().join(format!("lana-taildrive-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let root = dir.join("red");
    for d in ["red/net/dash/fotos/sub", "red/net/dash/b c", "aqui"] {
        std::fs::create_dir_all(dir.join(d)).unwrap();
    }
    std::fs::write(root.join("net/dash/fotos/ñandú & #1%20.txt"), "hola").unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let fault = Arc::new(Mutex::new(Fault::None));
    let (its, folder) = (fault.clone(), root.clone());
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let fault = *its.lock().unwrap();
            let folder = folder.clone();
            std::thread::spawn(move || serve(stream, &folder, fault));
        }
    });
    (Server { root, address, fault }, dir.join("aqui"))
}

fn at(path: &str) -> PathBuf {
    PathBuf::from(format!("taildrive:///{path}"))
}

fn listed(drive: &Drive, path: &str) -> Vec<String> {
    let mut names: Vec<_> = drive.list(&at(path)).unwrap().iter().map(|i| i.name.to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

fn job(drive: &Drive, kind: Kind, sources: &[PathBuf], dest: &Path) -> luna_core::jobs::Outcome {
    let request = Request {
        kind,
        sources: sources.to_vec(),
        dest: dest.to_path_buf(),
        lang: Lang::Es,
        exact: Vec::new(),
    };
    let keep = Said {
        choice: Choice::KeepBoth,
        for_all: false,
    };
    adm::run(&request, &Control::default(), drive, &Local::default(), &mut |_| keep)
}

fn inside(dir: &Path) -> Vec<String> {
    let mut names: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn tdv_03_looking() {
    let (s, _) = server("mirar");
    let drive = Drive::at(&s.address, None);
    assert_eq!(listed(&drive, ""), ["dash"]);
    assert_eq!(listed(&drive, "dash"), ["b c", "fotos"]);
    assert_eq!(listed(&drive, "dash/fotos"), ["sub", "ñandú & #1%20.txt"]);
    let item = drive.stat(&at("dash/fotos/ñandú & #1%20.txt")).unwrap().unwrap();
    assert_eq!((item.kind, item.size, item.mtime), (Type::File, 4, 1_735_689_600));
    assert_eq!(drive.stat(&at("dash/fotos/no")).unwrap(), None);
    assert_eq!(drive.list(&at("dash/no")).unwrap_err().text, core::GONE);
    // Nobody there.
    let nobody = Drive::at("http://127.0.0.1:9", None);
    assert_eq!(nobody.list(&at("")).unwrap_err().text, core::SILENT);
}

#[test]
fn tdv_04_devices_and_shares_stay() {
    let (s, _) = server("fijos");
    let drive = Drive::at(&s.address, None);
    for path in ["", "dash", "dash/fotos"] {
        assert_eq!(drive.remove(&at(path)).unwrap_err().text, core::FIXED);
        assert_eq!(drive.rename(&at(path), &at("dash/fotos/x")).unwrap_err().text, core::FIXED);
    }
    for path in ["x", "dash/x"] {
        assert_eq!(drive.make_dir(&at(path)).unwrap_err().text, core::FIXED);
        assert_eq!(drive.make_file(&at(path)).unwrap_err().text, core::FIXED);
    }
    assert_eq!(listed(&drive, "dash/fotos"), ["sub", "ñandú & #1%20.txt"]);
}

#[test]
fn tdv_05_06_there_and_back() {
    let (s, here) = server("ida");
    let drive = Drive::at(&s.address, None);
    let big: Vec<u8> = (0..3_000_000u32).map(|i| (i * 7 % 251) as u8).collect();
    std::fs::create_dir_all(here.join("viaje/días")).unwrap();
    std::fs::write(here.join("viaje/días/a#b%.bin"), &big).unwrap();
    std::fs::write(here.join("viaje/vacío"), "").unwrap();
    let out = job(&drive, Kind::Copy, &[here.join("viaje")], &at("dash/fotos"));
    assert_eq!(out.errors, [""; 0]);
    let there = s.root.join("net/dash/fotos/viaje");
    assert_eq!(std::fs::read(there.join("días/a#b%.bin")).unwrap(), big);
    assert_eq!(inside(&there), ["días", "vacío"], "nothing half done is left");
    // Back, beside the one that was there; with the date it had.
    let out = job(&drive, Kind::Copy, &[at("dash/fotos/viaje/días/a#b%.bin")], &here);
    assert_eq!(out.errors, [""; 0]);
    assert_eq!(std::fs::read(here.join("a#b%.bin")).unwrap(), big);
    let when = std::fs::metadata(here.join("a#b%.bin")).unwrap().modified().unwrap();
    assert_eq!(when, std::time::UNIX_EPOCH + Duration::from_secs(1_735_689_600));
    // A second one keeps both.
    job(&drive, Kind::Copy, &[at("dash/fotos/viaje/días/a#b%.bin")], &here);
    assert_eq!(inside(&here).len(), 3);
    // From one share to another it is copied, then taken away.
    let out = job(&drive, Kind::Move, &[at("dash/fotos/viaje")], &at("dash/b c"));
    assert_eq!(out.errors, [""; 0]);
    assert!(!there.exists());
    assert_eq!(std::fs::read(s.root.join("net/dash/b c/viaje/días/a#b%.bin")).unwrap(), big);
    // Within one, it only changes its name; never over another.
    drive.rename(&at("dash/b c/viaje"), &at("dash/b c/otro")).unwrap();
    drive.make_dir(&at("dash/b c/viaje")).unwrap();
    assert_eq!(drive.rename(&at("dash/b c/otro"), &at("dash/b c/viaje")).unwrap_err().why, Why::Exists);
    assert_eq!(drive.make_dir(&at("dash/b c/viaje")).unwrap_err().why, Why::Exists);
    drive.make_file(&at("dash/b c/nuevo")).unwrap();
    assert_eq!(drive.make_file(&at("dash/b c/nuevo")).unwrap_err().why, Why::Exists);
    assert_eq!(job(&drive, Kind::Delete, &[at("dash/b c/otro")], Path::new("")).errors, [""; 0]);
    assert_eq!(inside(&s.root.join("net/dash/b c")), ["nuevo", "viaje"]);
}

/// What gvfs gets wrong: a move whose copy fails keeps the only one there is.
#[test]
fn tdv_05_06_nothing_is_lost() {
    let (s, here) = server("perder");
    let drive = Drive::at(&s.address, None);
    std::fs::write(here.join("mío"), vec![7u8; 500_000]).unwrap();
    let share = s.root.join("net/dash/fotos");
    let before = inside(&share);
    for (fault, why) in [(Fault::Full, core::FULL), (Fault::Half, core::CUT_SHORT), (Fault::ReadOnly, core::REFUSED)] {
        *s.fault.lock().unwrap() = fault;
        let out = job(&drive, Kind::Move, &[here.join("mío")], &at("dash/fotos"));
        assert_eq!(out.errors, [format!("«mío»: {why}")], "{fault:?}");
        assert_eq!(std::fs::read(here.join("mío")).unwrap(), vec![7u8; 500_000]);
        assert_eq!(inside(&share), before, "{fault:?}");
    }
    std::fs::write(share.join("suyo"), vec![9u8; 500_000]).unwrap();
    *s.fault.lock().unwrap() = Fault::HalfDown;
    let out = job(&drive, Kind::Move, &[at("dash/fotos/suyo")], &here);
    assert_eq!(out.errors, [format!("«suyo»: {}", core::CUT_SHORT)]);
    assert_eq!(std::fs::read(share.join("suyo")).unwrap().len(), 500_000);
    assert_eq!(inside(&here), ["mío"]);
}

#[test]
fn tdv_07_cancelled_in_the_middle() {
    let (s, here) = server("cancelar");
    let control = Arc::new(Control::default());
    let drive = Drive::at(&s.address, Some(control.clone()));
    std::fs::write(here.join("a"), vec![1u8; 4_000_000]).unwrap();
    let mut gone = 0;
    let f = drive
        .copy_file(&here.join("a"), &at("dash/fotos/a"), &mut |n| {
            gone += n;
            control.cancel();
        })
        .unwrap_err();
    assert_eq!(f.why, Why::Cancelled);
    assert!(gone < 4_000_000);
    assert!(!s.root.join("net/dash/fotos/a").exists());
}

#[cfg(unix)]
#[test]
fn tdv_05_links_and_pipes_do_not_go() {
    let (s, here) = server("enlaces");
    let drive = Drive::at(&s.address, None);
    std::fs::create_dir(here.join("d")).unwrap();
    std::os::unix::fs::symlink("/etc", here.join("d/enlace")).unwrap();
    std::fs::write(here.join("d/a"), "a").unwrap();
    let out = job(&drive, Kind::Move, &[here.join("d")], &at("dash/fotos"));
    assert_eq!(out.errors, [format!("«enlace»: {}", core::NO_LINKS)]);
    assert_eq!(inside(&here.join("d")), ["enlace"], "it is still here");
    assert_eq!(inside(&s.root.join("net/dash/fotos/d")), ["a"]);
}

/// Against Tailscale's own server, started by hand from its tests with a
/// device `uno` that shares `rw` and `rw2`, and `ro` to be read only; each
/// empty but `ro/leer.txt`, that says «leer». `LANA_TAILDRIVE_TEST` is its address.
#[test]
#[ignore = "needs Tailscale's server, started by hand"]
fn tdv_with_tailscales_own_server() {
    let Ok(address) = std::env::var("LANA_TAILDRIVE_TEST") else {
        panic!("LANA_TAILDRIVE_TEST")
    };
    let (_, here) = server("tailscale");
    let drive = Drive::at(&address, None);
    assert_eq!(listed(&drive, ""), ["uno"]);
    assert_eq!(listed(&drive, "uno"), ["ro", "rw", "rw2"]);
    let big: Vec<u8> = (0..30_000_000u32).map(|i| (i * 7 % 251) as u8).collect();
    let name = "ñandú & #1%20 ;?+.bin";
    std::fs::create_dir(here.join("d")).unwrap();
    std::fs::write(here.join("d").join(name), &big).unwrap();
    let out = job(&drive, Kind::Copy, &[here.join("d")], &at("uno/rw"));
    assert_eq!(out.errors, [""; 0]);
    assert_eq!(listed(&drive, "uno/rw/d"), [name]);
    let item = drive.stat(&at("uno/rw/d").join(name)).unwrap().unwrap();
    assert_eq!(item.size, 30_000_000);
    assert!(item.mtime > 1_700_000_000);
    let out = job(&drive, Kind::Copy, &[at("uno/rw/d").join(name)], &here);
    assert_eq!(out.errors, [""; 0]);
    assert_eq!(std::fs::read(here.join(name)).unwrap(), big);
    // The listing is right at once after each change.
    drive.rename(&at("uno/rw/d").join(name), &at("uno/rw/d/ü 2.bin")).unwrap();
    assert_eq!(listed(&drive, "uno/rw/d"), ["ü 2.bin"]);
    drive.make_file(&at("uno/rw/vacío")).unwrap();
    assert_eq!(drive.make_file(&at("uno/rw/vacío")).unwrap_err().text, core::TAKEN);
    assert_eq!(drive.make_dir(&at("uno/rw/d")).unwrap_err().text, core::TAKEN);
    let out = job(&drive, Kind::Move, &[at("uno/rw/d")], &at("uno/rw2"));
    assert_eq!(out.errors, [""; 0]);
    assert_eq!(
        (listed(&drive, "uno/rw"), listed(&drive, "uno/rw2/d")),
        (vec!["vacío".into()], vec!["ü 2.bin".to_string()])
    );
    // Read only: told so, and nothing is lost.
    let out = job(&drive, Kind::Move, &[here.join("d")], &at("uno/ro"));
    assert_eq!(out.errors, [format!("«d»: {}", core::REFUSED)]);
    assert!(here.join("d").join(name).exists());
    assert_eq!(drive.remove(&at("uno/ro/leer.txt")).unwrap_err().text, core::REFUSED);
    let out = job(&drive, Kind::Copy, &[at("uno/ro/leer.txt")], &here);
    assert_eq!(out.errors, [""; 0]);
    assert_eq!(std::fs::read_to_string(here.join("leer.txt")).unwrap(), "leer");
    let out = job(&drive, Kind::Delete, &[at("uno/rw/vacío"), at("uno/rw2/d")], Path::new(""));
    assert_eq!(out.errors, [""; 0]);
    assert_eq!((listed(&drive, "uno/rw").len(), listed(&drive, "uno/rw2").len()), (0, 0));
    assert_eq!(drive.list(&at("uno/no")).unwrap_err().text, core::GONE);
    assert_eq!(drive.list(&at("nadie/x")).unwrap_err().text, core::GONE);
}
