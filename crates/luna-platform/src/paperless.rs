//! Talks to a Paperless-ngx server (PLX). Every call waits: from a thread.
//!
//! The token goes only to the address it was given for: redirections are
//! not followed, and no message has it. Certificates are checked against
//! the system's own list, always.

use luna_core::paperless::{self as core, Doc, Kind, Named, Place};
use serde_json::Value;
use std::fs::File;
use std::io::{Read, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

/// What a document brought here is kept for, unless it is used again.
const KEEP: Duration = Duration::from_secs(7 * 24 * 60 * 60);
const PAGE: u64 = 250;
/// PLX-03: no more than these are listed in one place.
pub const MOST: usize = 5000;

/// Reads a page of a list: its items, and how many there are in all.
type Reader<T> = fn(&Value) -> Option<(Vec<T>, u64)>;

pub struct Client {
    agent: ureq::Agent,
    pub address: String,
    token: String,
    cache: PathBuf,
}

/// Why something was not done: a text to translate, and what the system said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trouble(pub &'static str, pub String);

impl Trouble {
    fn here(e: std::io::Error) -> Trouble {
        Trouble("No se pudo guardar el documento", e.to_string())
    }
}

impl From<ureq::Error> for Trouble {
    fn from(e: ureq::Error) -> Trouble {
        match e {
            ureq::Error::StatusCode(401) => Trouble("Paperless no acepta ese token", String::new()),
            ureq::Error::StatusCode(403) => Trouble("Ese usuario de Paperless no tiene permiso", String::new()),
            ureq::Error::StatusCode(404) => Trouble("Ya no está en Paperless", String::new()),
            e => Trouble("No se pudo hablar con Paperless", e.to_string()),
        }
    }
}

const NOT_PAPERLESS: Trouble = Trouble("En esa dirección no contesta un Paperless-ngx", String::new());

/// Where the documents brought here are: a folder only its owner may enter.
pub fn cache_root() -> Option<PathBuf> {
    Some(dirs::cache_dir()?.join("lana").join("paperless"))
}

impl Client {
    pub fn new(address: &str, token: &str, cache: PathBuf) -> Client {
        let tls = ureq::tls::TlsConfig::builder()
            .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
            .root_certs(ureq::tls::RootCerts::PlatformVerifier)
            .build();
        let agent = ureq::Agent::config_builder()
            .tls_config(tls)
            .max_redirects(0)
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_recv_response(Some(Duration::from_secs(60)))
            .build();
        Client {
            agent: agent.into(),
            address: address.to_string(),
            token: token.trim().to_string(),
            cache,
        }
    }

    fn get(&self, path: &str, query: &[(&str, String)]) -> Result<ureq::http::Response<ureq::Body>, Trouble> {
        let mut request = self
            .agent
            .get(format!("{}/api/{path}", self.address))
            .header("Authorization", format!("Token {}", self.token))
            .header("Accept", "application/json; version=9");
        for (k, v) in query {
            request = request.query(k, v);
        }
        Ok(request.call()?)
    }

    fn json(&self, path: &str, query: &[(&str, String)]) -> Result<Value, Trouble> {
        let mut answer = self.get(path, query)?;
        let text = answer.body_mut().with_config().limit(64 << 20).read_to_string()?;
        serde_json::from_str(&text).map_err(|_| NOT_PAPERLESS)
    }

    /// Every page of a list, up to [`MOST`]. The «next» the server gives is
    /// not used: it is an address, and the token goes to no other.
    fn all<T>(&self, path: &str, query: &[(&str, String)], read: Reader<T>) -> Result<Vec<T>, Trouble> {
        let mut all = Vec::new();
        for page in 1.. {
            let mut query = query.to_vec();
            query.extend([("page", page.to_string()), ("page_size", PAGE.to_string())]);
            let (some, count) = read(&self.json(path, &query)?).ok_or(NOT_PAPERLESS)?;
            let empty = some.is_empty();
            all.extend(some);
            if empty || page * PAGE >= count || all.len() >= MOST {
                break;
            }
        }
        Ok(all)
    }

    /// PLX-01: does it answer, and to this token?
    pub fn check(&self) -> Result<(), Trouble> {
        core::named(&self.json("tags/", &[("page_size", "1".to_string())])?)
            .map(|_| ())
            .ok_or(NOT_PAPERLESS)
    }

    pub fn named(&self, kind: Kind) -> Result<Vec<Named>, Trouble> {
        self.all(&format!("{}/", kind.slug()), &[], core::named)
    }

    pub fn docs(&self, place: &Place) -> Result<Vec<Doc>, Trouble> {
        let Some(mut query) = place.query() else { return Ok(Vec::new()) };
        let fields = "id,title,created,modified,mime_type,original_file_name,archived_file_name,document_type";
        query.push(("fields", fields.to_string()));
        if !matches!(place, Place::Search(_)) {
            query.push(("ordering", "-created".to_string()));
        }
        self.all("documents/", &query, core::docs)
    }

    /// PLX-05: where a document is once brought here: a folder for each
    /// version of each, so that one that changes is brought again.
    pub fn place_of(&self, doc: &Doc) -> PathBuf {
        use sha2::Digest as _;
        let mut hash = sha2::Sha256::new();
        for part in [&self.address, &doc.modified] {
            hash.update(part.as_bytes());
            hash.update([0]);
        }
        let hash: String = hash.finalize().iter().take(6).map(|b| format!("{b:02x}")).collect();
        self.cache.join(format!("{}-{hash}", doc.id)).join(&doc.file_name)
    }

    /// PLX-05: brings the document, if it is not here. It can only be read:
    /// what is written in it would never reach the server.
    pub fn fetch(&self, doc: &Doc) -> Result<PathBuf, Trouble> {
        let to = self.place_of(doc);
        let folder = to.parent().unwrap_or(&self.cache).to_owned();
        if to.is_file() {
            let _ = File::open(&folder).and_then(|f| f.set_modified(SystemTime::now())); // in use
            return Ok(to);
        }
        for dir in [&self.cache, &folder] {
            crate::private::make_private(dir).map_err(Trouble::here)?;
        }
        let mut answer = self.get(&format!("documents/{}/download/", doc.id), &[])?;
        // Under another name until it is whole.
        let half = folder.join(format!(".{}", crate::private::random_name()));
        let mut write = || -> std::io::Result<()> {
            let mut file = File::create_new(&half)?;
            std::io::copy(&mut answer.body_mut().with_config().limit(u64::MAX).reader(), &mut file)?;
            file.flush()?;
            let mut mode = file.metadata()?.permissions();
            mode.set_readonly(true);
            file.set_permissions(mode)?;
            std::fs::rename(&half, &to)
        };
        write().map_err(|e| {
            let _ = std::fs::remove_file(&half);
            Trouble::here(e)
        })?;
        Ok(to)
    }

    /// PLX-04: the picture the server has of its first page (WebP).
    pub fn thumb(&self, id: u64) -> Result<Vec<u8>, Trouble> {
        let mut answer = self.get(&format!("documents/{id}/thumb/"), &[])?;
        Ok(answer.body_mut().with_config().limit(8 << 20).read_to_vec()?)
    }

    /// PLX-07: sends a file, with a tag if it was let go on one; the number
    /// of the task that reads it.
    pub fn upload(&self, file: &Path, tag: Option<u64>) -> Result<String, Trouble> {
        let trouble = |e: std::io::Error| Trouble("No se pudo leer el archivo", e.to_string());
        let body = File::open(file).map_err(trouble)?;
        let size = body.metadata().map_err(trouble)?.len();
        let mark = format!("lana-{}-{}", crate::private::random_name(), crate::private::random_name());
        // A quote or a line break would end the name early.
        let name: String = file
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .chars()
            .map(|c| if c == '"' || c.is_control() { '-' } else { c })
            .collect();
        let mut head = String::new();
        if let Some(tag) = tag {
            head += &format!("--{mark}\r\nContent-Disposition: form-data; name=\"tags\"\r\n\r\n{tag}\r\n");
        }
        head +=
            &format!("--{mark}\r\nContent-Disposition: form-data; name=\"document\"; filename=\"{name}\"\r\nContent-Type: application/octet-stream\r\n\r\n");
        let tail = format!("\r\n--{mark}--\r\n");
        let length = head.len() as u64 + size + tail.len() as u64;
        // `take`: one that grows meanwhile does not break the length told.
        let mut whole = head.as_bytes().chain(body.take(size)).chain(tail.as_bytes());
        let mut answer = self
            .agent
            .post(format!("{}/api/documents/post_document/", self.address))
            .header("Authorization", format!("Token {}", self.token))
            .header("Accept", "application/json; version=9")
            .header("Content-Type", format!("multipart/form-data; boundary={mark}"))
            .header("Content-Length", length.to_string())
            .send(ureq::SendBody::from_reader(&mut whole))?;
        let said: Value = serde_json::from_str(&answer.body_mut().read_to_string()?).map_err(|_| NOT_PAPERLESS)?;
        said.as_str().map(str::to_string).ok_or(NOT_PAPERLESS)
    }

    /// PLX-07: waits until the server has read what was sent.
    pub fn wait(&self, task: &str, stop: &dyn Fn() -> bool) -> Result<(), Trouble> {
        let end = SystemTime::now() + Duration::from_secs(10 * 60);
        while !stop() && SystemTime::now() < end {
            if let Some(done) = core::task(&self.json("tasks/", &[("task_id", task.to_string())])?) {
                return done.map_err(|why| Trouble("Paperless no lo aceptó", why));
            }
            std::thread::sleep(Duration::from_secs(1));
        }
        Err(Trouble("Paperless todavía lo está leyendo", String::new()))
    }
}

/// Takes away what was brought more than a week ago and not used since.
pub fn tidy(cache: &Path) {
    for folder in std::fs::read_dir(cache).into_iter().flatten().flatten() {
        let old = folder
            .metadata()
            .is_ok_and(|m| m.is_dir() && m.modified().is_ok_and(|t| SystemTime::now().duration_since(t).is_ok_and(|age| age > KEEP)));
        if old {
            let _ = std::fs::remove_dir_all(folder.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};

    /// The token does not follow a redirection, wherever it leads.
    #[test]
    fn plx_08_a_redirection_is_not_followed() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", server.local_addr().unwrap());
        let elsewhere = address.clone();
        let asked = std::thread::spawn(move || {
            let (mut stream, _) = server.accept().unwrap();
            let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
            let first = lines.next().unwrap().unwrap();
            while lines.next().is_some_and(|l| !l.unwrap().is_empty()) {}
            write!(
                stream,
                "HTTP/1.1 302 Found\r\nLocation: {elsewhere}/robado\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            )
            .unwrap();
            server.set_nonblocking(true).unwrap();
            std::thread::sleep(Duration::from_millis(300));
            (first, server.accept().is_ok())
        });
        let c = Client::new(&address, "clave-secreta", std::env::temp_dir());
        let e = c.check().unwrap_err();
        assert!(!format!("{e:?}").contains("clave-secreta"));
        let (first, again) = asked.join().unwrap();
        assert!(first.starts_with("GET /api/tags/") && !again, "{first}");
    }

    /// Against a real one: LANA_PAPERLESS its address, LANA_PAPERLESS_TOKEN
    /// the file with a token. It uploads a document.
    #[test]
    #[ignore = "needs a Paperless-ngx of its own"]
    fn plx_a_real_one() {
        let (Ok(address), Ok(file)) = (std::env::var("LANA_PAPERLESS"), std::env::var("LANA_PAPERLESS_TOKEN")) else {
            return;
        };
        let token = std::fs::read_to_string(file).unwrap();
        let cache = std::env::temp_dir().join(format!("lana-paperless-{}", std::process::id()));
        let bad = Client::new(&address, "malo", cache.clone());
        assert_eq!(bad.check().unwrap_err().0, "Paperless no acepta ese token");
        let c = Client::new(&address, &token, cache.clone());
        c.check().unwrap();
        let tags = c.named(Kind::Tag).unwrap();
        let bills = tags.iter().find(|t| t.name == "Facturas").unwrap();
        let docs = c.docs(&Place::Of(Kind::Tag, bills.id)).unwrap();
        assert_eq!(docs.len() as u64, bills.count);
        let here = c.fetch(&docs[0]).unwrap();
        assert!(std::fs::read(&here).unwrap().starts_with(b"%PDF"));
        assert!(std::fs::metadata(&here).unwrap().permissions().readonly());
        assert_eq!(c.fetch(&docs[0]).unwrap(), here);
        assert!(c.thumb(docs[0].id).unwrap().starts_with(b"RIFF"));
        assert!(!c.docs(&Place::Search("alquiler".into())).unwrap().is_empty());
        assert!(!c.docs(&Place::Inbox).unwrap().is_empty());
        let mine = cache.join("subida \"ñ\".pdf");
        let mut pdf = std::fs::read(&here).unwrap();
        pdf.extend(format!("\n%{:?}\n", SystemTime::now()).bytes());
        std::fs::write(&mine, pdf).unwrap();
        let task = c.upload(&mine, Some(bills.id)).unwrap();
        c.wait(&task, &|| false).unwrap();
        assert_eq!(c.docs(&Place::Of(Kind::Tag, bills.id)).unwrap().len(), docs.len() + 1);
        std::fs::remove_dir_all(&cache).unwrap();
    }
}
