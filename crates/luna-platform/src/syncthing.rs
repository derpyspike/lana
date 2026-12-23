//! Talks to the Syncthing of this computer (SYN-01 to 06): only reads.
//!
//! Its key is taken from its own settings file, goes only to a loopback
//! address, never through a proxy nor after a redirection, and is in no
//! message.

use luna_core::syncthing::{self as core, Config, Folder, State};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// With no Syncthing answering, it is looked for again this often.
const AGAIN: Duration = Duration::from_secs(15);
/// How long Syncthing holds a request for news before saying «none».
const HOLD: u64 = 30;
/// A folder is not walked for conflicts more often than this, nor for
/// more than a twentieth of the time.
const WALK: Duration = Duration::from_secs(10);
const EVENTS: &str = "StateChanged,FolderSummary,FolderErrors,FolderPaused,FolderResumed,LocalIndexUpdated,ConfigSaved";

/// SYN-01: where its settings may be, as Syncthing itself looks for them.
pub fn config_file() -> Option<PathBuf> {
    let told = ["STHOMEDIR", "STCONFDIR"].into_iter().filter_map(std::env::var_os).map(PathBuf::from);
    let usual = if cfg!(windows) || cfg!(target_os = "macos") {
        vec![dirs::data_local_dir().map(|d| d.join("Syncthing"))]
    } else {
        vec![dirs::state_dir().map(|d| d.join("syncthing")), dirs::config_dir().map(|d| d.join("syncthing"))]
    };
    told.chain(usual.into_iter().flatten()).map(|d| d.join("config.xml")).find(|f| f.is_file())
}

fn read(file: &Path) -> Option<Config> {
    core::config(&std::fs::read_to_string(file).ok()?, &dirs::home_dir().unwrap_or_default())
}

struct Client {
    agent: ureq::Agent,
    base: String,
    key: String,
}

impl Client {
    fn new(config: &Config) -> Option<Client> {
        if config.tls || config.key.is_empty() {
            return None; // its own certificate: not spoken to yet
        }
        let agent = ureq::Agent::config_builder()
            .proxy(None)
            .max_redirects(0)
            .timeout_connect(Some(Duration::from_secs(3)))
            .timeout_global(Some(Duration::from_secs(HOLD + 15)))
            .build();
        Some(Client {
            agent: agent.into(),
            base: format!("http://{}", config.address),
            key: config.key.clone(),
        })
    }

    fn get(&self, path: &str, query: &[(&str, &str)]) -> Option<Value> {
        let mut request = self.agent.get(format!("{}{path}", self.base)).header("X-API-Key", &self.key);
        for (k, v) in query {
            request = request.query(k, v);
        }
        let mut answer = request.call().ok()?;
        serde_json::from_str(&answer.body_mut().read_to_string().ok()?).ok()
    }

    fn folders(&self) -> Option<Vec<Folder>> {
        let json = self.get("/rest/config/folders", &[])?;
        Some(core::folders(&json, &dirs::home_dir().unwrap_or_default()))
    }

    fn state(&self, folder: &mut Folder) {
        if folder.state != State::Paused {
            folder.state = match self.get("/rest/db/status", &[("folder", &folder.id)]) {
                Some(json) => core::state(&json),
                None => State::Unknown,
            };
        }
    }
}

/// The conflicts of each folder, walked again when due.
#[derive(Default)]
struct Walks(std::collections::HashMap<PathBuf, (Vec<PathBuf>, Instant, bool)>);

impl Walks {
    /// Something changed in it.
    fn changed(&mut self, folder: &Path) {
        if let Some(w) = self.0.get_mut(folder) {
            w.2 = true;
        }
    }

    fn fill(&mut self, folders: &mut [Folder], stop: &dyn Fn() -> bool) {
        for f in folders {
            let due = self.0.get(&f.path).is_none_or(|(_, next, changed)| *changed && Instant::now() >= *next);
            if due {
                let started = Instant::now();
                let found = core::conflicts(&f.path, stop);
                let next = Instant::now() + WALK.max(started.elapsed() * 20);
                self.0.insert(f.path.clone(), (found, next, false));
            }
            f.conflicts = self.0[&f.path].0.clone();
        }
    }

    /// A walk is owed, and when.
    fn owed(&self) -> Option<Duration> {
        let next = self.0.values().filter(|w| w.2).map(|w| w.1).min()?;
        Some(next.saturating_duration_since(Instant::now()))
    }
}

/// Tells of the folders each time they change, until dropped.
pub struct Watch {
    stop: Arc<AtomicBool>,
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Watch {
    /// SYN-06: on a thread of its own, which ends by itself some time after.
    /// `file` is where the settings are; `None`, where Syncthing has them.
    pub fn start(file: Option<PathBuf>, tell: impl Fn(Vec<Folder>) + Send + 'static) -> Watch {
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        std::thread::spawn(move || {
            let stop = || stopped.load(Ordering::Relaxed);
            let mut told = Vec::new();
            let mut tell = |folders: &[Folder]| {
                if told != folders && !stop() {
                    told = folders.to_vec();
                    tell(told.clone());
                }
            };
            let mut walks = Walks::default();
            while !stop() {
                let config = file.clone().or_else(config_file).and_then(|f| read(&f));
                if let Some(config) = &config {
                    if let Some(client) = Client::new(config) {
                        follow(&client, &mut walks, &stop, &mut tell);
                    }
                }
                // It does not answer (any more): no marks, but the conflicts
                // are there all the same.
                let mut folders = config.map(|c| c.folders).unwrap_or_default();
                for f in &folders {
                    walks.changed(&f.path);
                }
                walks.fill(&mut folders, &stop);
                tell(&folders);
                let until = Instant::now() + AGAIN;
                while Instant::now() < until && !stop() {
                    std::thread::sleep(Duration::from_millis(250));
                }
            }
        });
        Watch { stop }
    }
}

/// While it answers: the folders, and then only what its events say changed.
fn follow(client: &Client, walks: &mut Walks, stop: &dyn Fn() -> bool, tell: &mut dyn FnMut(&[Folder])) -> Option<()> {
    // From here on, before anything is asked, so that nothing is missed.
    let news = client.get("/rest/events", &[("events", EVENTS), ("since", "0"), ("limit", "1"), ("timeout", "0")])?;
    let mut since = last(&news).unwrap_or(0);
    let mut folders = Vec::new();
    let mut all = true;
    let mut changed: Vec<String> = Vec::new();
    while !stop() {
        if all {
            folders = client.folders()?;
        }
        for f in &mut folders {
            if all || changed.contains(&f.id) {
                walks.changed(&f.path);
                client.state(f);
            }
        }
        // The marks do not wait for the walk of a big folder.
        for f in &mut folders {
            f.conflicts = walks.0.get(&f.path).map(|w| w.0.clone()).unwrap_or_default();
        }
        tell(&folders);
        walks.fill(&mut folders, stop);
        tell(&folders);
        let hold = walks.owed().map_or(HOLD, |d| d.as_secs().clamp(1, HOLD));
        let news = client.get(
            "/rest/events",
            &[("events", EVENTS), ("since", &since.to_string()), ("timeout", &hold.to_string())],
        )?;
        let list = news.as_array()?;
        // Its count starts again when it does.
        all = list
            .iter()
            .any(|e| matches!(e["type"].as_str(), Some("ConfigSaved" | "FolderPaused" | "FolderResumed")));
        changed = list.iter().filter_map(|e| e["data"]["folder"].as_str().map(str::to_owned)).collect();
        if let Some(id) = last(&news) {
            since = id;
            // They come in bursts: one look for all of them.
            std::thread::sleep(Duration::from_millis(500));
        }
    }
    Some(())
}

fn last(news: &Value) -> Option<u64> {
    news.as_array()?.last()?["id"].as_u64()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{channel, Receiver};

    /// Until the folders are as `want` says.
    fn until(rx: &Receiver<Vec<Folder>>, what: &str, want: impl Fn(&[Folder]) -> bool) -> Vec<Folder> {
        let end = Instant::now() + Duration::from_secs(30);
        let mut seen = Vec::new();
        while let Ok(folders) = rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
            if want(&folders) {
                return folders;
            }
            seen.push(folders);
        }
        panic!("{what}: {seen:?}");
    }

    fn home(name: &str, xml: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("lana-syncthing-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("notas")).unwrap();
        let xml = xml.replace("CARPETA", d.join("notas").to_str().unwrap());
        std::fs::write(d.join("config.xml"), xml).unwrap();
        d
    }

    /// SYN-02, SYN-06 with a stand-in Syncthing: it is asked with the key,
    /// a redirection is not followed, and conflicts show without it.
    #[test]
    fn syn_06_a_stand_in_answers() {
        use std::io::{BufRead, BufReader, Write};
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        let xml = format!(
            r#"<configuration><folder id="n" path="CARPETA"/><gui tls="false"><address>127.0.0.1:{port}</address><apikey>k</apikey></gui></configuration>"#
        );
        let d = home("stand-in", &xml);
        let notas = d.join("notas");
        std::fs::write(notas.join("a.sync-conflict-20261223-151908-7ZWMZY3.txt"), b"").unwrap();
        let (asked_tx, asked) = channel();
        let folder = serde_json::json!([{"id": "n", "path": notas, "paused": false}]).to_string();
        std::thread::spawn(move || {
            for stream in server.incoming().flatten() {
                let (tx, folder) = (asked_tx.clone(), folder.clone());
                std::thread::spawn(move || {
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let mut stream = stream;
                    loop {
                        let mut lines = Vec::new();
                        loop {
                            let mut line = String::new();
                            if reader.read_line(&mut line).unwrap_or(0) == 0 {
                                return;
                            }
                            if line.trim().is_empty() {
                                break;
                            }
                            lines.push(line.trim().to_lowercase());
                        }
                        let first = lines[0].clone();
                        let _ = tx.send((first.clone(), lines.contains(&"x-api-key: k".to_string())));
                        let body = if first.contains("/rest/config/folders") {
                            folder.clone()
                        } else if first.contains("/rest/db/status") {
                            r#"{"state":"syncing"}"#.to_string()
                        } else if first.contains("since=0&limit=1") {
                            r#"[{"id":7,"type":"ConfigSaved"}]"#.to_string()
                        } else {
                            // The next request for news is sent elsewhere.
                            let _ = write!(stream, "HTTP/1.1 302 Found\r\nLocation: /robado\r\nContent-Length: 0\r\n\r\n");
                            continue;
                        };
                        let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}", body.len());
                    }
                });
            }
        });
        let (tx, rx) = channel();
        let watch = Watch::start(Some(d.join("config.xml")), move |f| drop(tx.send(f)));
        let got = until(&rx, "syncing", |f| f.len() == 1 && f[0].state == State::Syncing && !f[0].conflicts.is_empty());
        assert_eq!(got[0].path, notas);
        until(&rx, "no answer: no mark, the conflict still", |f| {
            f[0].state == State::Unknown && f[0].conflicts.len() == 1
        });
        drop(watch);
        let asked: Vec<_> = asked.try_iter().collect();
        assert!(asked.iter().all(|a| a.1), "{asked:?}");
        assert!(!asked.iter().any(|a| a.0.contains("robado")), "{asked:?}");
        std::fs::remove_dir_all(&d).unwrap();
    }

    /// Against a real one: LANA_SYNCTHING_CONFIG is the `config.xml` of a
    /// Syncthing that is running, with one folder in sync.
    #[test]
    #[ignore = "needs a Syncthing running"]
    fn syn_06_a_real_one() {
        let Some(file) = std::env::var_os("LANA_SYNCTHING_CONFIG") else { return };
        let (tx, rx) = channel();
        let _watch = Watch::start(Some(file.into()), move |f| drop(tx.send(f)));
        let first = until(&rx, "in sync", |f| f.len() == 1 && f[0].state == State::InSync);
        let copy = first[0].path.join("nuevo.sync-conflict-20261223-101010-ABCDEFG.txt");
        std::fs::write(&copy, b"x").unwrap();
        until(&rx, "a new conflict", |f| f[0].conflicts.contains(&copy));
        std::fs::remove_file(&copy).unwrap();
        until(&rx, "gone", |f| !f[0].conflicts.contains(&copy) && f[0].state == State::InSync);
    }
}
