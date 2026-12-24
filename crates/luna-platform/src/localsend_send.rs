//! LSD-05 to 08: files sent to a device: it is told what they are, whoever
//! is there says yes or no, and only then they go, one after another.

use super::*;
use std::sync::Mutex;

/// The longest that whoever is at the other device is waited for.
const DECIDING: Duration = Duration::from_secs(10 * 60);

/// How it is going.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum Stage {
    #[default]
    Calling,
    /// The other device is asking whether to take them.
    Waiting,
    Sending,
    Ended(End),
}

/// How it ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum End {
    /// All sent, or all but these; and how many they did not want.
    Sent {
        failed: Vec<String>,
        unwanted: usize,
    },
    /// It wants a PIN; `true` when the one given was wrong.
    Pin(bool),
    Rejected,
    /// It is busy with somebody else's.
    Busy,
    /// Too many wrong PINs.
    TooMany,
    /// Stopped from here.
    Cancelled,
    /// Stopped from there, once begun.
    Stopped,
    /// Somebody else is at that address now.
    Stranger,
    TooManyFiles,
    NoFiles,
    Failed(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    pub stage: Stage,
    pub files: usize,
    pub done: usize,
    pub bytes: u64,
    pub total: u64,
    pub current: String,
}

/// Something to send: a file, and the name it has for the other device.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Item {
    path: PathBuf,
    pub name: String,
    pub size: u64,
    modified: Option<String>,
}

/// The files of `paths`, with those inside of the folders (`photos/a.jpg`).
/// Links inside of a folder are left out: they may lead anywhere.
pub(super) fn collect(paths: &[PathBuf], stop: &AtomicBool) -> Result<Vec<Item>, End> {
    let mut items = Vec::new();
    let mut todo: Vec<(PathBuf, String, bool)> = Vec::new();
    for path in paths.iter().rev() {
        let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned();
        todo.push((path.clone(), name, true));
    }
    while let Some((path, name, chosen)) = todo.pop() {
        if stop.load(Ordering::Relaxed) {
            return Err(End::Cancelled);
        }
        // One chosen by hand is followed.
        let meta = if chosen { std::fs::metadata(&path) } else { std::fs::symlink_metadata(&path) };
        let meta = meta.map_err(|e| End::Failed(format!("{name}: {e}")))?;
        if meta.is_dir() {
            let inside = std::fs::read_dir(&path).map_err(|e| End::Failed(format!("{name}: {e}")))?;
            let mut inside: Vec<_> = inside
                .flatten()
                .map(|e| (e.path(), format!("{name}/{}", e.file_name().to_string_lossy()), false))
                .collect();
            inside.sort_by(|a, b| b.1.cmp(&a.1));
            todo.extend(inside);
        } else if meta.is_file() {
            if items.len() >= MAX_FILES {
                return Err(End::TooManyFiles);
            }
            items.push(Item {
                size: meta.len(),
                modified: meta.modified().ok().and_then(date),
                path,
                name,
            });
        }
    }
    if items.is_empty() {
        return Err(End::NoFiles);
    }
    Ok(items)
}

/// `None` for a date that makes no sense.
fn date(when: std::time::SystemTime) -> Option<String> {
    let since = when.duration_since(std::time::UNIX_EPOCH).ok()?;
    let when = chrono::DateTime::from_timestamp(i64::try_from(since.as_secs()).ok()?, 0)?;
    Some(when.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
}

/// Files on their way, on a thread of its own. Dropped, it is cancelled.
pub struct Sending {
    progress: Arc<Mutex<Progress>>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Sending {
    /// `told` is called when there is something new to show.
    pub fn start(
        identity: &Arc<Identity>,
        own_name: &str,
        peer: &Peer,
        paths: Vec<PathBuf>,
        pin: Option<String>,
        told: impl Fn() + Send + Sync + 'static,
    ) -> Sending {
        let progress = Arc::new(Mutex::new(Progress::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let job = Job {
            identity: identity.clone(),
            own_name: own_name.to_string(),
            peer: peer.clone(),
            progress: progress.clone(),
            stop: stop.clone(),
            told: Box::new(told),
        };
        let thread = std::thread::spawn(move || {
            let end = job.run(&paths, pin.as_deref()).unwrap_or_else(|end| end);
            // Cut on purpose, whatever it looked like from inside.
            let end = if job.stopped() && !matches!(end, End::Sent { .. }) {
                End::Cancelled
            } else {
                end
            };
            job.set(|p| p.stage = Stage::Ended(end));
        });
        Sending {
            progress,
            stop,
            thread: Some(thread),
        }
    }

    pub fn progress(&self) -> Progress {
        self.progress.lock().map(|p| p.clone()).unwrap_or_default()
    }

    /// Stops it; the other device is told.
    pub fn cancel(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Drop for Sending {
    /// Waits for the other device to be told: a moment.
    fn drop(&mut self) {
        self.cancel();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

struct Job {
    identity: Arc<Identity>,
    own_name: String,
    peer: Peer,
    progress: Arc<Mutex<Progress>>,
    stop: Arc<AtomicBool>,
    told: Box<dyn Fn() + Send + Sync>,
}

/// What a network error means to whoever is looking.
fn trouble(e: &io::Error) -> End {
    match e.kind() {
        io::ErrorKind::PermissionDenied => End::Stranger,
        _ => End::Failed(e.to_string()),
    }
}

impl Job {
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    fn set(&self, change: impl FnOnce(&mut Progress)) {
        if let Ok(mut p) = self.progress.lock() {
            change(&mut p);
        }
        (self.told)();
    }

    fn call(&self, config: &Arc<ClientConfig>) -> io::Result<Call> {
        connect(
            config,
            self.peer.address,
            Some(&self.peer.fingerprint),
            Duration::from_secs(5),
            std::slice::from_ref(&self.stop),
        )
    }

    /// Tells the other device that no more will come: with little patience,
    /// and also when everything here has been told to stop.
    fn tell_cancelled(&self, config: &Arc<ClientConfig>, session: Option<&str>) {
        let path = match session {
            Some(id) => format!("/cancel?sessionId={}", http::encode(id.as_bytes())),
            None => "/cancel".to_string(),
        };
        let _ = connect(config, self.peer.address, Some(&self.peer.fingerprint), Duration::from_secs(1), &[]).and_then(|mut call| {
            call.tls.sock.until = Some(Instant::now() + Duration::from_secs(1));
            call.ask("POST", &path, None)
        });
    }

    fn run(&self, paths: &[PathBuf], pin: Option<&str>) -> Result<End, End> {
        let items = collect(paths, &self.stop)?;
        self.set(|p| {
            p.files = items.len();
            p.total = items.iter().map(|i| i.size).sum();
        });
        let config = self.identity.client().map_err(|e| trouble(&e))?;
        let mut call = self.call(&config).map_err(|e| trouble(&e))?;
        let mut files = serde_json::Map::new();
        for (i, item) in items.iter().enumerate() {
            let id = i.to_string();
            let mut file = json!({
                "id": id,
                "fileName": item.name,
                "size": item.size,
                "fileType": mime(&item.name),
            });
            if let Some(when) = &item.modified {
                file["metadata"] = json!({ "modified": when });
            }
            files.insert(id, file);
        }
        let ask = json!({ "info": about(&self.identity, &self.own_name, PORT), "files": files });
        let path = match pin {
            Some(pin) => format!("/prepare-upload?pin={}", http::encode(pin.as_bytes())),
            None => "/prepare-upload".to_string(),
        };
        self.set(|p| p.stage = Stage::Waiting);
        call.tls.sock.patience = DECIDING;
        let answer = call.ask("POST", &path, Some(&ask));
        if self.stopped() {
            self.tell_cancelled(&config, None);
            return Err(End::Cancelled);
        }
        let (status, body) = answer.map_err(|e| trouble(&e))?;
        match status {
            200 => {}
            204 => {
                return Ok(End::Sent {
                    failed: Vec::new(),
                    unwanted: 0,
                })
            }
            401 => return Err(End::Pin(pin.is_some())),
            403 => return Err(End::Rejected),
            409 => return Err(End::Busy),
            429 => return Err(End::TooMany),
            other => return Err(End::Failed(format!("HTTP {other}"))),
        }
        let body: Value = serde_json::from_slice(&body).map_err(|e| End::Failed(e.to_string()))?;
        let session = body.get("sessionId").and_then(Value::as_str).ok_or_else(|| End::Failed("no session".into()))?;
        let end = self.send_all(&config, &items, session, body.get("files").unwrap_or(&Value::Null));
        if !matches!(&end, Ok(End::Sent { failed, .. }) if failed.is_empty()) {
            // It would wait for the ones that are not coming.
            self.tell_cancelled(&config, Some(session));
        }
        end
    }

    fn send_all(&self, config: &Arc<ClientConfig>, items: &[Item], session: &str, tokens: &Value) -> Result<End, End> {
        // Only what the other side wants.
        let wanted: Vec<(String, &Item, &str)> = items
            .iter()
            .enumerate()
            .filter_map(|(i, item)| {
                let id = i.to_string();
                let token = tokens.get(&id)?.as_str()?;
                Some((id, item, token))
            })
            .collect();
        if wanted.is_empty() {
            return Err(End::Rejected);
        }
        let unwanted = items.len() - wanted.len();
        self.set(|p| {
            p.stage = Stage::Sending;
            p.files = wanted.len();
            p.total = wanted.iter().map(|(_, item, _)| item.size).sum();
        });
        let mut failed = Vec::new();
        let mut before = 0;
        for (id, item, token) in wanted {
            self.set(|p| {
                p.current = item.name.clone();
                p.bytes = before;
            });
            match self.send_one(config, item, session, &id, token) {
                Ok(200..=299) => {}
                // The session is over: whoever was there stopped it.
                Ok(403 | 404 | 409) => return Err(End::Stopped),
                Ok(_) | Err(Trouble::File) => failed.push(item.name.clone()),
                Err(Trouble::Net(e)) => return Err(trouble(&e)),
            }
            before += item.size;
            self.set(|p| p.done += 1);
        }
        Ok(End::Sent { failed, unwanted })
    }

    fn send_one(&self, config: &Arc<ClientConfig>, item: &Item, session: &str, id: &str, token: &str) -> Result<u16, Trouble> {
        let mut file = std::fs::File::open(&item.path).map_err(|_| Trouble::File)?;
        // It has to be what was told, to the byte.
        if file.metadata().map_or(true, |m| !m.is_file() || m.len() != item.size) {
            return Err(Trouble::File);
        }
        let mut call = self.call(config).map_err(Trouble::Net)?;
        let e = |text: &str| http::encode(text.as_bytes());
        let path = format!("/upload?sessionId={}&fileId={}&token={}", e(session), e(id), e(token));
        call.head("POST", &path, "application/octet-stream", item.size).map_err(Trouble::Net)?;
        let mut left = item.size;
        let mut buf = vec![0u8; 64 * 1024];
        let mut shown = Instant::now();
        while left > 0 {
            let most = buf.len().min(usize::try_from(left).unwrap_or(usize::MAX));
            let n = file.read(&mut buf[..most]).map_err(|_| Trouble::File)?;
            if n == 0 {
                return Err(Trouble::File); // It has become shorter.
            }
            if let Err(e) = call.tls.write_all(&buf[..n]) {
                // It may have said why before closing.
                return match call.answer() {
                    Ok((status, _)) if !self.stopped() => Ok(status),
                    _ => Err(Trouble::Net(e)),
                };
            }
            left -= n as u64;
            let new = shown.elapsed() > Duration::from_millis(100);
            if let Ok(mut p) = self.progress.lock() {
                p.bytes += n as u64;
            }
            if new {
                shown = Instant::now();
                (self.told)();
            }
        }
        // The other side may still be writing it down.
        call.tls.sock.patience = Duration::from_secs(120);
        call.answer().map(|(status, _)| status).map_err(Trouble::Net)
    }
}

enum Trouble {
    /// It cannot be read, or is not what it was: the others go on.
    File,
    Net(io::Error),
}

fn mime(name: &str) -> &'static str {
    let last = name.rsplit('/').next().unwrap_or(name);
    luna_core::kind::mime_of_name(std::ffi::OsStr::new(last))
}
