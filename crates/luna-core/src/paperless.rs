//! Paperless-ngx as a place (PLX): its addresses, and what its REST API
//! says, read. Nothing here talks to it: see `luna_platform::paperless`.

use crate::i18n::{tr, Lang};
use crate::remote::{decode, encode};
use serde_json::Value;

/// What documents are filed by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Tag,
    Correspondent,
    Type,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::Tag, Kind::Correspondent, Kind::Type];

    /// The end of its address, and of its list in the API.
    pub fn slug(self) -> &'static str {
        match self {
            Kind::Tag => "tags",
            Kind::Correspondent => "correspondents",
            Kind::Type => "document_types",
        }
    }

    fn filter(self) -> &'static str {
        match self {
            Kind::Tag => "tags__id__all",
            Kind::Correspondent => "correspondent__id",
            Kind::Type => "document_type__id",
        }
    }

    pub fn name(self, lang: Lang) -> &'static str {
        if (self, lang) == (Kind::Tag, Lang::En) {
            return "Tags"; // as Paperless says; «Labels» are Lana's own
        }
        tr(
            lang,
            match self {
                Kind::Tag => "Etiquetas",
                Kind::Correspondent => "Corresponsales",
                Kind::Type => "Tipos de documento",
            },
        )
    }
}

/// PLX-02: `paperless:///…`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Place {
    Root,
    Inbox,
    All,
    List(Kind),
    Of(Kind, u64),
    Search(String),
}

const START: &str = "paperless:///";

impl Place {
    pub fn parse(uri: &str) -> Option<Place> {
        let rest = uri.strip_prefix(START)?.trim_end_matches('/');
        if let Some(text) = rest.strip_prefix("search/") {
            return Some(Place::Search(decode(text)));
        }
        match rest {
            "" => return Some(Place::Root),
            "inbox" => return Some(Place::Inbox),
            "all" => return Some(Place::All),
            _ => {}
        }
        let (slug, id) = rest.split_once('/').map_or((rest, None), |(s, id)| (s, Some(id)));
        let kind = Kind::ALL.into_iter().find(|k| k.slug() == slug)?;
        match id {
            None => Some(Place::List(kind)),
            Some(id) if id.bytes().all(|b| b.is_ascii_digit()) => Some(Place::Of(kind, id.parse().ok()?)),
            Some(_) => None,
        }
    }

    pub fn uri(&self) -> String {
        match self {
            Place::Root => START.to_string(),
            Place::Inbox => format!("{START}inbox"),
            Place::All => format!("{START}all"),
            Place::List(k) => format!("{START}{}", k.slug()),
            Place::Of(k, id) => format!("{START}{}/{id}", k.slug()),
            Place::Search(text) => format!("{START}search/{}", encode(text, "")),
        }
    }

    /// «Up»; `None` at the top.
    pub fn parent(&self) -> Option<Place> {
        match self {
            Place::Root => None,
            Place::Of(k, _) => Some(Place::List(*k)),
            _ => Some(Place::Root),
        }
    }

    /// What asks for its documents; `None` for a place of folders.
    pub fn query(&self) -> Option<Vec<(&'static str, String)>> {
        let filter = match self {
            Place::Root | Place::List(_) => return None,
            Place::All => None,
            Place::Inbox => Some(("is_in_inbox", "true".to_string())),
            Place::Of(k, id) => Some((k.filter(), id.to_string())),
            Place::Search(text) => Some(("query", text.clone())),
        };
        Some(filter.into_iter().collect())
    }
}

/// A tag, a correspondent or a type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Named {
    pub id: u64,
    pub name: String,
    pub count: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Doc {
    pub id: u64,
    /// With its extension, safe as the name of a file.
    pub file_name: String,
    /// As the server writes it: it changes with the document.
    pub modified: String,
    /// The document's own date, `2026-12-23`.
    pub created: String,
    pub kind: Option<u64>,
}

/// The results of one page of a list, and how many there are in all.
fn page(json: &Value) -> Option<(&[Value], u64)> {
    Some((json["results"].as_array()?, json["count"].as_u64()?))
}

pub fn named(json: &Value) -> Option<(Vec<Named>, u64)> {
    let (list, count) = page(json)?;
    let read = |v: &Value| {
        Some(Named {
            id: v["id"].as_u64()?,
            name: v["name"].as_str()?.to_string(),
            count: v["document_count"].as_u64().unwrap_or(0),
        })
    };
    Some((list.iter().filter_map(read).collect(), count))
}

pub fn docs(json: &Value) -> Option<(Vec<Doc>, u64)> {
    let (list, count) = page(json)?;
    let read = |v: &Value| {
        let id = v["id"].as_u64()?;
        // What is downloaded is the archived PDF where there is one.
        let extension = match v["archived_file_name"].as_str() {
            Some(_) => "pdf".to_string(),
            None => extension(v["original_file_name"].as_str().unwrap_or(""), v["mime_type"].as_str().unwrap_or("")),
        };
        Some(Doc {
            id,
            file_name: file_name(v["title"].as_str().unwrap_or(""), id, &extension),
            modified: v["modified"].as_str().unwrap_or("").to_string(),
            created: v["created"].as_str().unwrap_or("").chars().take(10).collect(),
            kind: v["document_type"].as_u64(),
        })
    };
    Some((list.iter().filter_map(read).collect(), count))
}

fn extension(original: &str, mime: &str) -> String {
    match original.rsplit_once('.') {
        Some((_, e)) if (1..=8).contains(&e.len()) && e.bytes().all(|b| b.is_ascii_alphanumeric()) => e.to_lowercase(),
        _ if mime == "application/pdf" => "pdf".to_string(),
        _ => String::new(),
    }
}

/// PLX-05: a title is anything at all; a file name is not.
fn file_name(title: &str, id: u64, extension: &str) -> String {
    let bad = |c: char| c.is_control() || r#"/\:*?"<>|"#.contains(c);
    let clean: String = title.chars().map(|c| if bad(c) { '-' } else { c }).collect();
    let mut clean = clean.trim_matches([' ', '.']).to_string();
    while clean.len() > 200 {
        clean.pop();
    }
    if clean.is_empty() {
        clean = id.to_string();
    }
    let ending = format!(".{extension}");
    if extension.is_empty() || clean.to_lowercase().ends_with(&ending) {
        clean
    } else {
        clean + &ending
    }
}

/// Midnight of a document's day, here; 0 when it has none.
pub fn day(created: &str) -> i64 {
    let date = chrono::NaiveDate::parse_from_str(created, "%Y-%m-%d").ok();
    let time = date
        .and_then(|d| d.and_hms_opt(0, 0, 0))
        .and_then(|t| t.and_local_timezone(chrono::Local).earliest());
    time.map_or(0, |t| t.timestamp())
}

/// PLX-07: how the reading of an uploaded file goes; `None`, still at it.
pub fn task(json: &Value) -> Option<Result<(), String>> {
    // A list in version 9 of the API, a page of one in 10.
    let list = json.as_array().or_else(|| json["results"].as_array())?;
    let task = list.first()?;
    match task["status"].as_str()?.to_ascii_uppercase().as_str() {
        "SUCCESS" => Some(Ok(())),
        "FAILURE" | "REVOKED" => Some(Err(task["result"].as_str().unwrap_or("").to_string())),
        _ => None,
    }
}

/// PLX-01: the address typed, made whole: `https://` when it says none.
/// Nothing but where the server is: no user, no question.
pub fn address(typed: &str) -> Option<String> {
    let typed = typed.trim();
    let (scheme, rest) = match typed.split_once("://") {
        Some((s, rest)) => (s.to_ascii_lowercase(), rest),
        None => ("https".to_string(), typed),
    };
    let rest = rest.trim_end_matches('/');
    let host = rest.split('/').next().unwrap_or("");
    let bad = |c: char| c.is_whitespace() || c.is_control() || "@?#\\%".contains(c);
    if !matches!(scheme.as_str(), "http" | "https") || host.is_empty() || host.starts_with(':') || rest.contains(bad) {
        return None;
    }
    Some(format!("{scheme}://{rest}"))
}

/// PLX-01: the token would go in the clear over a network.
pub fn in_the_clear(address: &str) -> bool {
    let Some(rest) = address.strip_prefix("http://") else { return false };
    let host = rest.split('/').next().unwrap_or("");
    let host = match host.strip_prefix('[') {
        Some(six) => six.split(']').next().unwrap_or(""),
        None => host.split(':').next().unwrap_or(""),
    };
    let loopback = host.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback());
    !(loopback || host == "localhost")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn plx_02_places() {
        for p in [
            Place::Root,
            Place::Inbox,
            Place::All,
            Place::List(Kind::Type),
            Place::Of(Kind::Tag, 5),
            Place::Search("luz / 2026 ñ?".into()),
        ] {
            assert_eq!(Place::parse(&p.uri()), Some(p));
        }
        for no in ["paperless://x/", "paperless:///nada", "paperless:///tags/x", "paperless:///tags/1/2", "/tags"] {
            assert_eq!(Place::parse(no), None, "{no}");
        }
        assert_eq!(Place::Of(Kind::Tag, 5).parent(), Some(Place::List(Kind::Tag)));
        assert_eq!(Place::Of(Kind::Tag, 5).query().unwrap(), [("tags__id__all", "5".to_string())]);
        assert_eq!((Place::Root.query(), Place::All.query()), (None, Some(vec![])));
    }

    #[test]
    fn plx_01_addresses() {
        assert_eq!(address(" papel.ejemplo.org/ ").as_deref(), Some("https://papel.ejemplo.org"));
        assert_eq!(address("HTTP://nas:8000/papel/").as_deref(), Some("http://nas:8000/papel"));
        for no in [
            "",
            "https://",
            "ftp://x",
            "https://ana:clave@x",
            "x y",
            "https://x/?a=1",
            "https://:80",
            "file:///x",
        ] {
            assert_eq!(address(no), None, "{no}");
        }
        assert!(in_the_clear("http://nas:8000") && in_the_clear("http://127.0.0.1.ejemplo.org"));
        assert!(!in_the_clear("https://nas") && !in_the_clear("http://127.0.0.1:8000") && !in_the_clear("http://[::1]:80"));
    }

    #[test]
    fn plx_05_a_title_is_not_a_file_name() {
        assert_eq!(file_name("Revision / ITV: 2026", 3, "pdf"), "Revision - ITV- 2026.pdf");
        assert_eq!(file_name("../../.bashrc", 3, "pdf"), "-..-.bashrc.pdf");
        assert_eq!(file_name(" .. ", 3, "pdf"), "3.pdf");
        assert_eq!(file_name("ya.PDF", 3, "pdf"), "ya.PDF");
        assert!(file_name(&"ñ".repeat(500), 3, "pdf").len() <= 204);
        assert_eq!(extension("a.b/../x", "application/pdf"), "pdf");
    }

    #[test]
    fn plx_03_what_the_server_says() {
        let list = json!({"count": 9, "results": [
            {"id": 1, "title": "Luz", "created": "2026-01-02T00:00:00+01:00", "modified": "m", "document_type": 4,
             "original_file_name": "scan.PNG", "archived_file_name": null, "mime_type": "image/png"},
            {"id": 2, "title": "Agua", "original_file_name": "agua.docx", "archived_file_name": "agua.pdf"},
            {"title": "sin número"}]});
        let (docs, count) = docs(&list).unwrap();
        let names: Vec<_> = docs.iter().map(|d| d.file_name.as_str()).collect();
        assert_eq!((names, count), (vec!["Luz.png", "Agua.pdf"], 9));
        assert_eq!((docs[0].created.as_str(), docs[0].kind), ("2026-01-02", Some(4)));
        assert!(named(&json!({"detail": "no"})).is_none());
        assert_eq!(task(&json!([{"status": "SUCCESS"}])), Some(Ok(())));
        assert_eq!(
            task(&json!({"results": [{"status": "failure", "result": "repetido"}]})),
            Some(Err("repetido".into()))
        );
        assert_eq!((task(&json!([{"status": "STARTED"}])), task(&json!([]))), (None, None));
    }
}
