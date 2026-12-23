//! What Syncthing's settings and its REST API say, read (SYN-01 to 05).
//! Nothing here talks to it: see `luna_platform::syncthing`.

use crate::i18n::{tr, Lang};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// How a folder is, from what Syncthing says of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Syncthing does not answer (or it is not known yet): no mark.
    Unknown,
    InSync,
    Syncing,
    /// Something is missing here and nothing is bringing it: the device
    /// that has it is not connected.
    Waiting,
    Paused,
    Error,
}

impl State {
    pub fn text(self, lang: Lang) -> Option<&'static str> {
        Some(tr(
            lang,
            match self {
                State::Unknown => return None,
                State::InSync => "al día",
                State::Syncing => "sincronizando",
                State::Waiting => "faltan archivos por llegar",
                State::Paused => "en pausa",
                State::Error => "con errores",
            },
        ))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folder {
    pub id: String,
    pub path: PathBuf,
    pub state: State,
    /// The conflict copies inside, wherever they are.
    pub conflicts: Vec<PathBuf>,
}

/// What is needed from `config.xml`. The key is a secret: it has no
/// `Debug`, and goes nowhere but to the address beside it.
pub struct Config {
    /// `127.0.0.1:8384`.
    pub address: String,
    pub tls: bool,
    pub key: String,
    pub folders: Vec<Folder>,
}

/// SYN-01: `config.xml`. `home` stands for a `~` in a folder's path.
pub fn config(xml: &str, home: &Path) -> Option<Config> {
    let doc = roxmltree::Document::parse(xml).ok()?;
    let root = doc.root_element();
    let gui = root.children().find(|n| n.has_tag_name("gui"))?;
    let text = |name| gui.children().find(|n| n.has_tag_name(name)).and_then(|n| n.text()).unwrap_or("").trim();
    let folders = root
        .children()
        .filter(|n| n.has_tag_name("folder"))
        .filter_map(|n| {
            let path = n.attribute("path").filter(|p| !p.is_empty())?;
            Some(Folder {
                id: n.attribute("id")?.to_string(),
                path: folder_path(path, home),
                state: State::Unknown,
                conflicts: Vec::new(),
            })
        })
        .collect();
    Some(Config {
        address: local(text("address"))?,
        tls: gui.attribute("tls") == Some("true"),
        key: text("apikey").to_string(),
        folders,
    })
}

fn folder_path(path: &str, home: &Path) -> PathBuf {
    let path = match path.strip_prefix('~') {
        Some("") => home.to_owned(),
        Some(rest) if rest.starts_with(['/', '\\']) => home.join(&rest[1..]),
        _ => PathBuf::from(path),
    };
    path.components().collect() // without a «/» at the end
}

/// SYN-02: where to talk to it: always this computer. One that listens
/// on every address is spoken to on the loopback one; one that listens
/// somewhere else, or on a socket, is not spoken to.
fn local(address: &str) -> Option<String> {
    let (host, port) = address.rsplit_once(':')?;
    port.parse::<u16>().ok()?;
    let host = match host {
        "" | "0.0.0.0" | "127.0.0.1" | "localhost" => "127.0.0.1",
        "[::]" | "[::1]" => "[::1]",
        _ => return None,
    };
    Some(format!("{host}:{port}"))
}

/// SYN-03: `/rest/config/folders`: each folder's id, path, and if paused.
pub fn folders(json: &Value, home: &Path) -> Vec<Folder> {
    let list = json.as_array().map(Vec::as_slice).unwrap_or_default();
    list.iter()
        .filter_map(|f| {
            let path = f["path"].as_str().filter(|p| !p.is_empty())?;
            Some(Folder {
                id: f["id"].as_str()?.to_string(),
                path: folder_path(path, home),
                state: if f["paused"] == true { State::Paused } else { State::Unknown },
                conflicts: Vec::new(),
            })
        })
        .collect()
}

/// SYN-03: `/rest/db/status` of a folder that is not paused.
pub fn state(json: &Value) -> State {
    let n = |key: &str| json[key].as_u64().unwrap_or(0);
    let says = |key: &str| json[key].as_str().is_some_and(|s| !s.is_empty());
    match json["state"].as_str() {
        None => State::Unknown,
        Some("error") => State::Error,
        Some(s) if s.starts_with("sync") && s != "sync-waiting" => State::Syncing,
        _ if says("error") || says("invalid") || n("errors") > 0 || n("pullErrors") > 0 => State::Error,
        _ if n("needTotalItems") > 0 => State::Waiting,
        // Idle, or looking at the disk with nothing missing.
        Some(_) => State::InSync,
    }
}

/// SYN-04: `uno.sync-conflict-20261223-151908-7ZWMZY3.txt` is a copy of
/// `uno.txt`; `None` for any other name. (Old versions leave out the device.)
pub fn original(copy: &Path) -> Option<PathBuf> {
    let name = copy.file_name()?.to_str()?;
    let (base, rest) = name.rsplit_once(".sync-conflict-")?;
    let digits = |s: Option<&str>| s.is_some_and(|s| s.bytes().all(|b| b.is_ascii_digit()));
    if !(digits(rest.get(..8)) && rest.get(8..9) == Some("-") && digits(rest.get(9..15))) {
        return None;
    }
    let rest = &rest[15..];
    let device = |s: &str| s.bytes().all(|b| b.is_ascii_uppercase() || (b'2'..=b'7').contains(&b));
    let ext = match rest.strip_prefix('-') {
        Some(more) if more.get(..7).is_some_and(device) => &more[7..],
        Some(_) => return None,
        None => rest,
    };
    if !(ext.is_empty() || ext.starts_with('.')) || (base.is_empty() && ext.is_empty()) {
        return None;
    }
    Some(copy.with_file_name(format!("{base}{ext}")))
}

/// SYN-04: the conflict copies under a folder, in order. Links are not
/// followed, and Syncthing's own folders are left out.
pub fn conflicts(folder: &Path, stop: &dyn Fn() -> bool) -> Vec<PathBuf> {
    let (mut found, mut todo) = (Vec::new(), vec![folder.to_owned()]);
    while let Some(dir) = todo.pop() {
        if stop() {
            break;
        }
        for item in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = item.path();
            if item.file_type().is_ok_and(|t| t.is_dir()) {
                let name = item.file_name();
                if name != ".stversions" && name != ".stfolder" {
                    todo.push(path);
                }
            } else if original(&path).is_some() {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const XML: &str = r#"<configuration version="52">
        <folder id="notas" label="Notas" path="/datos/a &amp; b/" type="sendreceive"><device id="X"/></folder>
        <folder id="casa" path="~/Sync"/>
        <folder id="nada" path=""/>
        <gui enabled="true" tls="false"><address>0.0.0.0:8384</address><apikey>clave-de-prueba</apikey></gui>
        <defaults><folder id="" path="~"/></defaults>
    </configuration>"#;

    #[test]
    fn syn_01_02_the_settings() {
        let c = config(XML, Path::new("/home/yo")).unwrap();
        assert_eq!((c.address.as_str(), c.tls, c.key.as_str()), ("127.0.0.1:8384", false, "clave-de-prueba"));
        let paths: Vec<_> = c.folders.iter().map(|f| f.path.to_str().unwrap()).collect();
        assert_eq!(paths, ["/datos/a & b", "/home/yo/Sync"]);
        assert!(config("<a", Path::new("/")).is_none());
        // Never to another computer, nor to a name.
        assert_eq!(local("[::]:1").as_deref(), Some("[::1]:1"));
        for no in [
            "192.168.1.5:8384",
            "ejemplo.org:80",
            "127.0.0.1",
            "/run/sync.sock",
            "127.0.0.1:x",
            "127.0.0.1:80@x:1",
        ] {
            assert_eq!(local(no), None, "{no}");
        }
    }

    #[test]
    fn syn_03_states() {
        let of = |v: Value| state(&v);
        assert_eq!(of(json!({"state": "idle", "needTotalItems": 0, "error": ""})), State::InSync);
        assert_eq!(of(json!({"state": "scanning"})), State::InSync);
        assert_eq!(of(json!({"state": "syncing", "needTotalItems": 3})), State::Syncing);
        assert_eq!(of(json!({"state": "sync-preparing"})), State::Syncing);
        assert_eq!(of(json!({"state": "idle", "needTotalItems": 3})), State::Waiting);
        assert_eq!(of(json!({"state": "idle", "needTotalItems": 3, "pullErrors": 1})), State::Error);
        assert_eq!(of(json!({"state": "error"})), State::Error);
        assert_eq!(of(json!("nada")), State::Unknown);
        let f = folders(&json!([{"id": "a", "path": "~/x", "paused": true}, {"id": "b"}]), Path::new("/h"));
        assert_eq!((f.len(), f[0].path.to_str(), f[0].state), (1, Some("/h/x"), State::Paused));
    }

    #[test]
    fn syn_04_conflict_names() {
        let of = |n: &str| original(&Path::new("/d").join(n)).map(|p| p.file_name().unwrap().to_str().unwrap().to_owned());
        assert_eq!(of("uno.sync-conflict-20261223-151908-7ZWMZY3.txt").as_deref(), Some("uno.txt"));
        assert_eq!(of("a.tar.sync-conflict-20261223-151908-7ZWMZY3.gz").as_deref(), Some("a.tar.gz"));
        assert_eq!(of("LEEME.sync-conflict-20261223-151908-7ZWMZY3").as_deref(), Some("LEEME"));
        assert_eq!(of("viejo.sync-conflict-20150101-120000.txt").as_deref(), Some("viejo.txt"));
        for no in [
            "uno.txt",
            "sobre.sync-conflict-hoy.txt",
            "x.sync-conflict-20261223-151908-corto.txt",
            "x.sync-conflict-20261223-151908ñ.txt",
            "x.sync-conflict-2026122ñ-151908",
            ".sync-conflict-20261223-151908-7ZWMZY3",
        ] {
            assert_eq!(of(no), None, "{no}");
        }
    }

    #[test]
    fn syn_04_conflicts_are_found_deep() {
        let d = std::env::temp_dir().join(format!("luna-rs-syncthing-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let copy = "b.sync-conflict-20261223-151908-7ZWMZY3.txt";
        for dir in ["x/y", ".stversions"] {
            std::fs::create_dir_all(d.join(dir)).unwrap();
            std::fs::write(d.join(dir).join(copy), b"").unwrap();
        }
        std::fs::write(d.join("x/b.txt"), b"").unwrap();
        assert_eq!(conflicts(&d, &|| false), [d.join("x/y").join(copy)]);
        assert!(conflicts(&d, &|| true).is_empty());
        std::fs::remove_dir_all(&d).unwrap();
    }
}
