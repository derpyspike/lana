//! Taildrive (TDV): the folders the devices of a tailnet share with each
//! other. Here is what its server's answers and the `tailscale` command's
//! mean, and what may be shared; nothing is asked of anybody. The asking is
//! `luna_platform::taildrive`; the paths `taildrive:///device/share/…` are
//! in [`crate::admin`], next to root's.

use crate::admin::{Item, Type};
use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

pub const SILENT: &str = "Tailscale no contesta en este equipo.";
pub const AWAY: &str = "Ese dispositivo no contesta.";
pub const REFUSED: &str = "Taildrive no da permiso para eso: puede que solo se pueda leer.";
pub const GONE: &str = "Ya no está ahí, o ese dispositivo ha dejado de compartirlo.";
pub const TAKEN: &str = "Ya hay algo con ese nombre.";
pub const FULL: &str = "No queda sitio en ese dispositivo.";
pub const LOCKED: &str = "Otro programa lo tiene bloqueado.";
pub const FIXED: &str = "Los dispositivos y las carpetas que comparten no se cambian desde aquí.";
pub const NO_LINKS: &str = "Taildrive no guarda enlaces simbólicos.";
pub const NOT_FILE: &str = "No es un archivo normal.";
pub const CUT_SHORT: &str = "No llegó entero; no se ha dejado a medias.";
pub const ODD: &str = "Tailscale contestó algo que no se entiende.";
pub const APART: &str = "Está en otra carpeta compartida.";

/// What a failure says, for the window to translate.
pub const TEXTS: [&str; 13] = [
    SILENT, AWAY, REFUSED, GONE, TAKEN, FULL, LOCKED, FIXED, NO_LINKS, NOT_FILE, CUT_SHORT, ODD, APART,
];

// ---- what its server answers ----

/// `%C3%B1` → `ñ`; `None` for what is not text.
fn decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = text.get(i + 1..i + 3).filter(|h| h.bytes().all(|b| b.is_ascii_hexdigit()))?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// One name of a path, for an address.
pub fn encode(name: &str) -> String {
    let mut out = String::new();
    for b in name.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// The names of the path of an `href`, with or without its server; `None`
/// for one badly written.
fn names(href: &str) -> Vec<Option<String>> {
    let path = match href.split_once("://") {
        Some((_, rest)) => rest.split_once('/').map_or("", |(_, path)| path),
        None => href,
    };
    path.split('/').filter(|n| !n.is_empty()).map(decode).collect()
}

/// «Thu, 24 Dec 2026 11:08:02 GMT» in seconds since 1970; 0 for anything else.
fn when(text: &str) -> i64 {
    chrono::NaiveDateTime::parse_from_str(text.trim(), "%a, %d %b %Y %H:%M:%S GMT").map_or(0, |t| t.and_utc().timestamp())
}

/// TDV-03: what a `PROPFIND` of the folder `asked` (its names) says: the
/// folder or file itself, and what it has inside. A name that is not one
/// name (`..`, one with a `/`) is left out: a listing never points
/// elsewhere. `None` when it is not such an answer.
pub fn read_listing(xml: &str, asked: &[String]) -> Option<(Option<Item>, Vec<Item>)> {
    let doc = roxmltree::Document::parse(xml).ok()?;
    let root = doc.root_element();
    if root.tag_name().name() != "multistatus" {
        return None;
    }
    let (mut own, mut inside) = (None, Vec::new());
    for r in root.children().filter(|n| n.tag_name().name() == "response") {
        let href = r.children().find(|n| n.tag_name().name() == "href").and_then(|n| n.text());
        let path = href.map(names).unwrap_or_default();
        // Tailscale's server writes a `%` of the tailnet's name as it is:
        // what cannot be read there is not compared.
        let same = |path: &[Option<String>]| path.len() == asked.len() && path.iter().zip(asked).all(|(p, a)| p.as_ref().is_none_or(|p| p == a));
        let find = |name: &str| r.descendants().find(|n| n.tag_name().name() == name);
        let is_dir = find("collection").is_some();
        let item = |name: &str| Item {
            name: OsString::from(name),
            kind: if is_dir { Type::Dir } else { Type::File },
            is_dir,
            broken: false,
            size: find("getcontentlength")
                .filter(|_| !is_dir)
                .and_then(|n| n.text()?.trim().parse().ok())
                .unwrap_or(0),
            mode: if is_dir { 0o755 } else { 0o644 },
            uid: 0,
            mtime: find("getlastmodified").and_then(|n| n.text()).map_or(0, when),
            link_target: None,
        };
        if href.is_some() && same(&path) {
            own = Some(item(asked.last().map_or("", String::as_str)));
        } else if let Some((Some(name), folder)) = path.split_last() {
            let one = name != "." && name != ".." && !name.contains(['/', '\\', '\0']);
            if same(folder) && one {
                inside.push(item(name));
            }
        }
    }
    Some((own, inside))
}

// ---- what `tailscale` answers ----

/// What this device may do, by the tailnet's rules.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rights {
    pub share: bool,
    pub access: bool,
}

/// TDV-01: from `tailscale status --json --peers=false`.
pub fn read_rights(json: &str) -> Rights {
    let status: serde_json::Value = serde_json::from_str(json).unwrap_or_default();
    let running = status["BackendState"] == "Running";
    let has = |name: &str| running && status["Self"]["CapMap"].as_object().is_some_and(|m| m.contains_key(name));
    Rights {
        share: has("drive:share"),
        access: has("drive:access"),
    }
}

/// A folder this device shares.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shared {
    pub name: String,
    pub path: PathBuf,
}

/// TDV-12: from `tailscale drive list`: three columns as wide as the dashes
/// under their names, counted in characters.
pub fn read_shares(text: &str) -> Vec<Shared> {
    let mut lines = text.lines().skip_while(|l| !l.starts_with("--"));
    let Some(dashes) = lines.next() else { return Vec::new() };
    let mut starts = Vec::new();
    let mut before = ' ';
    for (i, ch) in dashes.chars().enumerate() {
        if ch == '-' && before != '-' {
            starts.push(i);
        }
        before = ch;
    }
    let [_, path, user] = starts[..] else { return Vec::new() };
    lines
        .filter_map(|line| {
            let part = |from: usize, to: usize| line.chars().skip(from).take(to - from).collect::<String>().trim_end().to_string();
            let (name, path) = (part(0, path), part(path, user));
            (!name.is_empty() && !path.is_empty()).then(|| Shared { name, path: path.into() })
        })
        .collect()
}

// ---- sharing ----

/// TDV-10: the names Tailscale takes: lower-case letters without accents,
/// digits, `_`, spaces and parentheses (its help forgets the digits).
pub fn valid_name(name: &str) -> bool {
    !name.is_empty() && name == name.trim() && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "_ ()".contains(c))
}

/// TDV-10: a name for `folder` that Tailscale takes and none of `taken` has.
pub fn suggest(folder: &Path, taken: &[Shared]) -> String {
    use unicode_normalization::UnicodeNormalization as _;
    let own = folder.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    let mut name = String::new();
    for ch in own.nfd().filter(|c| !unicode_normalization::char::is_combining_mark(*c)) {
        let ch = if ch.is_ascii_lowercase() || ch.is_ascii_digit() || " ()".contains(ch) {
            ch
        } else {
            '_'
        };
        if !(ch == '_' && name.ends_with('_')) {
            name.push(ch);
        }
    }
    let name = name.trim_matches([' ', '_']);
    let name = if name.is_empty() { "carpeta" } else { name };
    let free = |n: &str| !taken.iter().any(|s| s.name == n);
    if free(name) {
        return name.to_string();
    }
    (2..).map(|i| format!("{name} {i}")).find(|n| free(n)).unwrap_or_default()
}

/// Folders of the home with keys and passwords, never shared nor what has
/// them inside.
const SECRET: [&str; 6] = [".ssh", ".gnupg", ".password-store", ".local/share/keyrings", ".config", ".mozilla"];

/// TDV-11: why `folder` cannot be shared, or `None` when it can: not the
/// whole home, nor what holds it, nor where keys and passwords are. Both
/// are real paths, with no link left in them.
pub fn too_much(folder: &Path, home: &Path) -> Option<&'static str> {
    if !folder.components().any(|c| matches!(c, Component::Normal(_))) || home.starts_with(folder) {
        return Some("Ahí está toda tu carpeta personal, con tus claves. Elige una carpeta de dentro.");
    }
    let secret = SECRET.iter().map(|s| home.join(s)).any(|s| folder.starts_with(&s) || s.starts_with(folder));
    secret.then_some("Ahí hay claves o contraseñas tuyas: Lana no la comparte.")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(names: &[&str]) -> Vec<String> {
        names.iter().map(|n| n.to_string()).collect()
    }

    #[test]
    fn tdv_03_a_listing() {
        let one = |href: &str, inner: &str| {
            format!("<D:response><D:href>{href}</D:href><D:propstat><D:prop>{inner}</D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>")
        };
        let dir = "<D:resourcetype><D:collection xmlns:D=\"DAV:\"/></D:resourcetype>";
        let file =
            "<D:resourcetype></D:resourcetype><D:getcontentlength>5</D:getcontentlength><D:getlastmodified>Thu, 24 Dec 2026 11:08:02 GMT</D:getlastmodified>";
        let xml = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?><D:multistatus xmlns:D=\"DAV:\">{}{}{}{}{}{}{}</D:multistatus>",
            one("/net/dash/fotos/", dir),
            one("/net/dash/fotos/%C3%B1and%C3%BA%20&amp;%20co.txt", file),
            one("http://100.100.100.100:8080/net/dash/fotos/sub/", dir),
            one("/net/dash/fotos/a%23b%2520.txt", file),
            // None of these is a name inside the folder asked for.
            one("/net/dash/fotos/..%2F..%2Fetc", file),
            one("/net/dash/otra/x.txt", file),
            one("/net/dash/fotos/%2E%2E", dir),
        );
        let odd = read_listing(
            &one("/a$%b.com/dash/", dir)
                .replace("<D:response>", "<D:multistatus xmlns:D=\"DAV:\"><D:response>")
                .replace("</D:response>", "</D:response></D:multistatus>"),
            &asked(&["a$%b.com"]),
        );
        assert_eq!(odd.unwrap().1.len(), 1);
        let (own, inside) = read_listing(&xml, &asked(&["net", "dash", "fotos"])).unwrap();
        assert!(own.unwrap().is_dir);
        let names: Vec<_> = inside.iter().map(|i| i.name.to_string_lossy().into_owned()).collect();
        assert_eq!(names, ["ñandú & co.txt", "sub", "a#b%20.txt"]);
        assert_eq!((inside[0].size, inside[0].mtime, inside[0].is_dir), (5, 1_798_110_482, false));
        assert!(inside[1].is_dir);
        assert!(read_listing("<html></html>", &[]).is_none());
        assert!(read_listing("not xml", &[]).is_none());
        assert_eq!(encode("a#b%20 ñ.txt"), "a%23b%2520%20%C3%B1.txt");
    }

    #[test]
    fn tdv_01_what_this_device_may_do() {
        let json = r#"{"BackendState":"Running","Self":{"CapMap":{"drive:access":null,"x":null}}}"#;
        assert_eq!(read_rights(json), Rights { share: false, access: true });
        assert_eq!(read_rights(&json.replace("Running", "Stopped")), Rights::default());
        assert_eq!(read_rights(""), Rights::default());
    }

    #[test]
    fn tdv_12_the_list_of_shares() {
        let text = "name            path                 as\n------------    -----------------    --\nlana_scratch    /tmp/dos  huecos/ñ    j\nb               /home/j/b            j\n";
        let shares = read_shares(text);
        assert_eq!(shares.len(), 2);
        assert_eq!(
            (shares[0].name.as_str(), shares[0].path.as_path()),
            ("lana_scratch", Path::new("/tmp/dos  huecos/ñ"))
        );
        assert_eq!(shares[1].path, Path::new("/home/j/b"));
        assert!(read_shares("name    path    as\n----    ----    --\n").is_empty());
        assert!(read_shares("").is_empty());
    }

    #[test]
    fn tdv_10_names_tailscale_takes() {
        assert!(valid_name("fotos 2026 (a_b)"));
        for bad in ["", " a", "Fotos", "ñ", "a-b", "a/b", "a.b"] {
            assert!(!valid_name(bad), "{bad:?}");
        }
        let taken = [Shared {
            name: "fotos".into(),
            path: "/x".into(),
        }];
        assert_eq!(suggest(Path::new("/home/j/Fotos"), &taken), "fotos 2");
        assert_eq!(suggest(Path::new("/home/j/Año -- Größe.d"), &[]), "ano _ gro_e_d");
        assert_eq!(suggest(Path::new("/home/j/日本"), &[]), "carpeta");
        for odd in ["Año -- Größe.d", "...", "A(1)", "__x__"] {
            assert!(valid_name(&suggest(Path::new(odd), &taken)), "{odd}");
        }
    }

    #[test]
    fn tdv_11_what_is_too_much() {
        let home = Path::new("/home/j");
        for no in [
            "/",
            "/home",
            "/home/j",
            "/home/j/.ssh",
            "/home/j/.ssh/x",
            "/home/j/.local",
            "/home/j/.config/lana",
        ] {
            assert!(too_much(Path::new(no), home).is_some(), "{no}");
        }
        for yes in ["/home/j/Fotos", "/srv/x", "/home/jenny", "/home/j/.local/share/juegos"] {
            assert!(too_much(Path::new(yes), home).is_none(), "{yes}");
        }
    }
}
