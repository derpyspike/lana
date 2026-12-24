//! LSD-10 to 16: files that others send here. Off unless it is turned on.
//! One at a time, nothing is written before whoever is at this computer
//! has said yes, and all of it goes into one folder.

use super::search::{hear, listener, Peers};
use super::*;
use crate::share::{deafen, make_room, Client};
use luna_core::i18n::Lang;
use rustls::ServerConnection;
use std::collections::HashMap;
use std::net::{Shutdown, TcpListener, UdpSocket};
use std::sync::Mutex;

/// What is told before the files: names, sizes… For 10,000 it is some 3 MB.
const MAX_ASK: usize = 4 << 20;
const MAX_SMALL: usize = 64 << 10;
/// The folders of one go: each has to find a name.
const MAX_FOLDERS: usize = 1000;
/// How long a question waits for its answer.
const DECIDING: Duration = Duration::from_secs(5 * 60);
/// A session where nothing comes is over: the next one has to fit.
const IDLE: Duration = Duration::from_secs(60);

/// What is needed to receive.
pub struct Config {
    pub identity: Arc<Identity>,
    pub name: String,
    /// Where it all goes; made when something is first accepted.
    pub folder: PathBuf,
    pub lang: Lang,
    /// The addresses it is announced on.
    pub interfaces: Vec<Ipv4Addr>,
}

/// Someone wants to send something.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    pub id: String,
    pub name: String,
    pub model: String,
    pub address: IpAddr,
    /// The first ones.
    pub files: Vec<(String, u64)>,
    pub count: usize,
    pub total: u64,
    /// What there is on the disk, when it is not enough.
    pub short_of: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Coming {
    pub name: String,
    pub files: usize,
    pub done: usize,
    pub bytes: u64,
    pub total: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Asks(Offer),
    /// That question no longer matters: they gave up, or nobody answered.
    Gone(String),
    /// It was accepted, but there is nowhere to put it.
    Failed {
        name: String,
        why: String,
    },
    /// Something to draw again.
    Moved,
    Received {
        name: String,
        files: Vec<PathBuf>,
        failed: usize,
        /// They stopped it, or it was stopped here.
        cut: bool,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Status {
    Waiting,
    Coming,
    Done,
    Failed,
}

/// A file of an accepted session.
struct Expected {
    token: String,
    /// Below the folder: safe parts.
    parts: Vec<String>,
    size: u64,
    sha256: Option<String>,
    modified: Option<std::time::SystemTime>,
    status: Status,
    tries: u8,
}

struct Session {
    id: String,
    from: IpAddr,
    name: String,
    files: HashMap<String, Expected>,
    folders: Arc<Made>,
    came: Vec<PathBuf>,
    bytes: u64,
    total: u64,
    last: Instant,
    /// Cuts what is under way.
    stop: Arc<AtomicBool>,
}

/// The folders made for a session. When the session and the last of its
/// files are over, those where nothing came are gone again.
#[derive(Default)]
struct Made(Mutex<Vec<PathBuf>>);

impl Made {
    /// `folder` inside of `base`, and those between them.
    fn make(&self, base: &Path, below: &[String]) -> io::Result<PathBuf> {
        let mut at = base.to_path_buf();
        for name in below {
            at.push(name);
            match std::fs::create_dir(&at) {
                Ok(()) => {
                    if let Ok(mut made) = self.0.lock() {
                        made.push(at.clone());
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists && at.is_dir() => {}
                Err(e) => return Err(e),
            }
        }
        Ok(at)
    }
}

impl Drop for Made {
    fn drop(&mut self) {
        // The deepest are the last made. Only the empty ones go.
        for folder in self.0.lock().into_iter().flat_map(|mut m| std::mem::take(&mut *m)).rev() {
            let _ = std::fs::remove_dir(folder);
        }
    }
}

enum Slot {
    Free,
    /// Taken, before the question or after the yes.
    Preparing,
    Asking {
        offer: Offer,
        answer: Option<bool>,
        gone: bool,
    },
    Open(Box<Session>),
}

struct Inner {
    config: Config,
    server: Arc<ServerConfig>,
    client: Arc<ClientConfig>,
    port: u16,
    stop: Arc<AtomicBool>,
    clients: Mutex<Vec<Client>>,
    slot: Mutex<Slot>,
    /// One long question read at a time: they take memory.
    reading: Mutex<()>,
    /// Those that were told no: how many times, and the last one.
    refused: Mutex<HashMap<IpAddr, (u32, Instant)>>,
    peers: Peers,
    told: Box<dyn Fn(Event) + Send + Sync>,
}

/// Where what is sent here goes: LocalSend in the user's Downloads.
pub fn inbox() -> Option<PathBuf> {
    let downloads = dirs::download_dir().or_else(|| dirs::home_dir().map(|h| h.join("Downloads")))?;
    Some(downloads.join("LocalSend"))
}

/// Receiving, until this is dropped.
pub struct Receiver {
    inner: Arc<Inner>,
    threads: Vec<std::thread::JoinHandle<()>>,
    announcer: Option<Arc<Announcer>>,
}

impl Receiver {
    /// `told` is called from other threads.
    pub fn start(config: Config, told: impl Fn(Event) + Send + Sync + 'static) -> io::Result<Receiver> {
        let interfaces = config.interfaces.clone();
        Receiver::start_at(config, (Ipv4Addr::UNSPECIFIED, PORT).into(), Some((interfaces, PORT)), told)
    }

    /// Only from this computer, on a free port and announced nowhere: the
    /// tests'.
    pub fn start_here(config: Config, told: impl Fn(Event) + Send + Sync + 'static) -> io::Result<Receiver> {
        Receiver::start_at(config, (Ipv4Addr::LOCALHOST, 0).into(), None, told)
    }

    pub(super) fn start_at(
        config: Config,
        address: SocketAddr,
        multicast: Option<(Vec<Ipv4Addr>, u16)>,
        told: impl Fn(Event) + Send + Sync + 'static,
    ) -> io::Result<Receiver> {
        let tcp = TcpListener::bind(address)?;
        tcp.set_nonblocking(true)?;
        let port = tcp.local_addr()?.port();
        let inner = Arc::new(Inner {
            server: config.identity.server()?,
            client: config.identity.client()?,
            config,
            port,
            stop: Arc::default(),
            clients: Mutex::default(),
            slot: Mutex::new(Slot::Free),
            reading: Mutex::default(),
            refused: Mutex::default(),
            peers: Peers::default(),
            told: Box::new(told),
        });
        let of_thread = inner.clone();
        let mut threads = vec![std::thread::spawn(move || {
            serve(&tcp, &of_thread);
            deafen(&tcp);
        })];
        // Without it others do not see this computer by themselves, but
        // can still write its address: no reason not to receive.
        let announcer = multicast.and_then(|(interfaces, udp_port)| {
            let socket = listener(&interfaces, udp_port).ok()?;
            let own = inner.config.identity.fingerprint.clone();
            let i = inner.clone();
            hear(socket, own, inner.stop.clone(), move |heard| {
                // LSD-15: who announces itself is told who is here; that
                // is also the proof that it is who it says.
                if heard.asks {
                    i.register(&heard);
                }
            });
            Some(Arc::new(Announcer {
                text: {
                    let mut text = about(&inner.config.identity, &inner.config.name, port);
                    text["announce"] = json!(true);
                    text.to_string()
                },
                interfaces,
                port: udp_port,
                stop: inner.stop.clone(),
            }))
        });
        if let Some(a) = announcer.clone() {
            threads.push(std::thread::spawn(move || a.burst()));
        }
        Ok(Receiver { inner, threads, announcer })
    }

    /// Asks again who is there (the window for sending has opened): those
    /// that have left are no longer listed.
    pub fn announce(&self) {
        self.inner.peers.clear();
        if let Some(a) = self.announcer.clone() {
            std::thread::spawn(move || a.burst());
        }
    }

    /// The devices that have said they are there.
    pub fn peers(&self) -> Vec<Peer> {
        self.inner.peers.list()
    }

    pub fn port(&self) -> u16 {
        self.inner.port
    }

    /// The question there is now, if any.
    pub fn offer(&self) -> Option<Offer> {
        match &*self.inner.slot.lock().ok()? {
            Slot::Asking {
                offer,
                answer: None,
                gone: false,
            } => Some(offer.clone()),
            _ => None,
        }
    }

    /// What is coming now.
    pub fn coming(&self) -> Option<Coming> {
        match &*self.inner.slot.lock().ok()? {
            Slot::Open(s) => Some(Coming {
                name: s.name.clone(),
                files: s.files.len(),
                done: s.files.values().filter(|f| matches!(f.status, Status::Done | Status::Failed)).count(),
                bytes: s.bytes,
                total: s.total,
            }),
            _ => None,
        }
    }

    /// Yes or no to the question `id`, and to no other that may have come
    /// in its place.
    pub fn answer(&self, id: &str, yes: bool) {
        if let Ok(mut slot) = self.inner.slot.lock() {
            if let Slot::Asking { offer, answer, .. } = &mut *slot {
                if offer.id == id && answer.is_none() {
                    *answer = Some(yes);
                }
            }
        }
    }

    /// Stops what is coming; what had come in full stays.
    pub fn cancel(&self) {
        self.inner.close(true, |_| true);
    }
}

impl Drop for Receiver {
    fn drop(&mut self) {
        self.inner.stop.store(true, Ordering::Relaxed);
        self.inner.close(true, |_| true);
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
        if let Ok(clients) = self.inner.clients.lock() {
            for c in clients.iter() {
                let _ = c.stream.shutdown(Shutdown::Both);
            }
        }
        // Each takes its unfinished file with it: a moment for them.
        let since = Instant::now();
        while since.elapsed() < Duration::from_secs(2) && self.inner.clients.lock().is_ok_and(|c| !c.is_empty()) {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

struct Announcer {
    text: String,
    interfaces: Vec<Ipv4Addr>,
    port: u16,
    stop: Arc<AtomicBool>,
}

impl Announcer {
    /// Three times, as the app does: datagrams get lost.
    fn burst(&self) {
        for wait in [100u64, 500, 2000] {
            let since = Instant::now();
            while since.elapsed() < Duration::from_millis(wait) {
                if self.stop.load(Ordering::Relaxed) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            for interface in &self.interfaces {
                let _ = UdpSocket::bind((*interface, 0)).and_then(|socket| {
                    let socket = socket2::Socket::from(socket);
                    socket.set_multicast_if_v4(interface)?;
                    socket.send_to(self.text.as_bytes(), &SocketAddr::from((GROUP, self.port)).into())
                });
            }
        }
    }
}

fn serve(tcp: &TcpListener, inner: &Arc<Inner>) {
    let mut number = 0;
    while !inner.stopped() {
        // Nothing has come for a while, nor is coming.
        inner.close(true, |s| s.last.elapsed() > IDLE && s.files.values().all(|f| f.status != Status::Coming));
        let Ok((stream, from)) = tcp.accept() else {
            std::thread::sleep(Duration::from_millis(100));
            continue;
        };
        let from = from.ip();
        let Ok(copy) = stream.try_clone() else { continue };
        number += 1;
        {
            let Ok(mut clients) = inner.clients.lock() else { return };
            if !near(from) || !make_room(&mut clients, from) {
                continue;
            }
            clients.push(Client {
                number,
                from,
                known: false,
                stream: copy,
            });
        }
        // Out of the list when it ends, however it ends.
        struct Leaves(Arc<Inner>, u64);
        impl Drop for Leaves {
            fn drop(&mut self) {
                if let Ok(mut clients) = self.0.clients.lock() {
                    clients.retain(|c| c.number != self.1);
                }
            }
        }
        let leaves = Leaves(inner.clone(), number);
        let _ = std::thread::Builder::new().spawn(move || leaves.0.client(stream, from, leaves.1));
    }
}

type Tls = StreamOwned<ServerConnection, Wire>;

/// The answer to a request: a status, and a body when there is one.
type Answer = (u16, Option<Value>);

impl Inner {
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    /// Says who is here to a device that has announced itself.
    fn register(&self, heard: &super::search::Heard) {
        let within = Duration::from_millis(800);
        let peer = connect(&self.client, heard.address, Some(&heard.fingerprint), within, std::slice::from_ref(&self.stop)).and_then(|mut call| {
            call.tls.sock.until = Some(Instant::now() + Duration::from_secs(5));
            let (status, body) = call.ask("POST", "/register", Some(&about(&self.config.identity, &self.config.name, self.port)))?;
            let info: Value = serde_json::from_slice(&body).map_err(io::Error::other)?;
            let peer = (status == 200).then(|| read_peer(&info, heard.address, call.fingerprint.clone())).flatten();
            peer.ok_or_else(|| io::ErrorKind::InvalidData.into())
        });
        if peer.is_ok_and(|p| self.peers.add(p)) {
            (self.told)(Event::Moved);
        }
    }

    fn client(&self, stream: TcpStream, from: IpAddr, number: u64) -> io::Result<()> {
        let mut wire = Wire::new(stream, vec![self.stop.clone()])?;
        // To begin with, all of it at once: encryption, headers, and the
        // question. The files have their own patience.
        wire.until = Some(Instant::now() + Duration::from_secs(10));
        let mut conn = ServerConnection::new(self.server.clone()).map_err(io::Error::other)?;
        while conn.is_handshaking() {
            conn.complete_io(&mut wire)?;
        }
        let shown = conn.peer_certificates().and_then(|c| c.first()).map(|c| fingerprint(c));
        let mut tls = StreamOwned::new(conn, wire);
        let mut request = http::read_request(&mut tls)?;
        let known = || {
            if let Ok(mut clients) = self.clients.lock() {
                if let Some(c) = clients.iter_mut().find(|c| c.number == number) {
                    c.known = true;
                }
            }
        };
        let path = request.path.strip_prefix(API).unwrap_or_default().to_string();
        let query = queries(&request.query);
        let (status, body) = match (request.method.as_str(), path.as_str()) {
            ("GET", "/info") => (200, Some(self.about())),
            ("POST", "/register") => self.registered(&mut tls, &mut request, from, shown)?,
            ("POST", "/prepare-upload") => self.prepare(&mut tls, &mut request, from, shown, &known)?,
            ("POST", "/upload") => (self.upload(&mut tls, &mut request, from, &query, &known), None),
            ("POST", "/cancel") => {
                self.cancelled(from, query.get("sessionId").map(String::as_str));
                (200, None)
            }
            (_, "/info" | "/register" | "/prepare-upload" | "/upload" | "/cancel") => (405, None),
            _ => (404, None),
        };
        tls.sock.until = Some(Instant::now() + Duration::from_secs(10));
        let text = body.map(|b| b.to_string()).unwrap_or_default();
        let length = text.len().to_string();
        let mut headers = vec![("Content-Length", length.as_str())];
        if !text.is_empty() {
            headers.push(("Content-Type", "application/json"));
        }
        let written = http::write_head(&mut tls, status, if status == 204 { &[] } else { &headers })
            .and_then(|()| tls.write_all(text.as_bytes()))
            .and_then(|()| {
                tls.conn.send_close_notify();
                tls.flush()
            });
        if written.is_err() && status == 200 && path == "/prepare-upload" {
            // They never got to know that it was accepted.
            self.close(true, |s| s.from == from);
        }
        // What they are still sending is read for a moment: closing on it
        // would lose the answer on its way.
        if status >= 400 {
            tls.sock.until = Some(Instant::now() + Duration::from_secs(1));
            let _ = tls.sock.stream.shutdown(Shutdown::Write);
            let _ = io::copy(&mut tls.sock, &mut io::sink());
        }
        written
    }

    fn about(&self) -> Value {
        about(&self.config.identity, &self.config.name, self.port)
    }

    /// Someone says that it is there, and gets the same back.
    fn registered(&self, tls: &mut Tls, request: &mut http::Request, from: IpAddr, shown: Option<String>) -> io::Result<Answer> {
        let body = http::Body::of(tls, request).whole(MAX_SMALL)?;
        let Ok(info) = serde_json::from_slice::<Value>(&body) else {
            return Ok((400, None));
        };
        // Only one that shows its certificate can be sent to later, and
        // not Lana itself.
        let claimed = info.get("fingerprint").and_then(Value::as_str).unwrap_or_default();
        let port = info
            .get("port")
            .and_then(Value::as_u64)
            .and_then(|p| u16::try_from(p).ok())
            .filter(|p| *p >= 1024);
        if let (Some(shown), Some(port), Some("https")) = (shown, port, info.get("protocol").and_then(Value::as_str)) {
            if shown.eq_ignore_ascii_case(claimed) && shown != self.config.identity.fingerprint {
                if let Some(peer) = read_peer(&info, (from, port).into(), shown) {
                    if self.peers.add(peer) {
                        (self.told)(Event::Moved);
                    }
                }
            }
        }
        Ok((200, Some(self.about())))
    }

    /// Another time that nothing came of it. The first one that they gave
    /// up themselves costs nothing.
    fn refuse(&self, from: IpAddr, no: bool) {
        if let Ok(mut refused) = self.refused.lock() {
            let times = refused.get(&from).map_or(u32::from(no), |r| r.0 + 1);
            refused.insert(from, (times, Instant::now()));
        }
    }

    /// LSD-13: whoever has been told no, or asks only to leave, waits longer
    /// each time before asking again: 10 seconds, 30, 90… up to an hour.
    fn insists(&self, from: IpAddr) -> bool {
        let Ok(mut refused) = self.refused.lock() else { return true };
        refused.retain(|_, (_, last)| last.elapsed() < Duration::from_secs(2 * 3600));
        refused.get(&from).is_some_and(|(times, last)| last.elapsed() < quiet(*times))
    }

    fn prepare(&self, tls: &mut Tls, request: &mut http::Request, from: IpAddr, shown: Option<String>, known: &dyn Fn()) -> io::Result<Answer> {
        if self.insists(from) {
            return Ok((429, None));
        }
        // Before reading anything long.
        if !self.slot.lock().is_ok_and(|s| matches!(*s, Slot::Free)) {
            return Ok((409, None));
        }
        tls.sock.until = Some(Instant::now() + Duration::from_secs(30));
        if request.length.is_some_and(|n| n > MAX_ASK as u64) {
            return Ok((413, None));
        }
        let body = http::Body::of(tls, request).whole(MAX_ASK)?;
        let id = http::secret(16)?;
        let asked = {
            let _one = self.reading.lock();
            read_ask(&body, id.clone(), from, shown.as_deref())
        };
        drop(body);
        let (mut offer, files) = match asked {
            Ok(asked) => asked,
            Err(status) => return Ok((status, None)),
        };
        {
            let Ok(mut slot) = self.slot.lock() else { return Ok((500, None)) };
            if !matches!(*slot, Slot::Free) {
                return Ok((409, None));
            }
            *slot = Slot::Preparing;
        }
        offer.short_of = self.free().filter(|free| *free < offer.total);
        self.put(Slot::Asking {
            offer: offer.clone(),
            answer: None,
            gone: false,
        });
        known();
        (self.told)(Event::Asks(offer.clone()));
        let answer = self.decide(tls);
        if answer != Some(true) {
            self.refuse(from, answer.is_some());
            self.put(Slot::Free);
            (self.told)(if answer.is_some() { Event::Moved } else { Event::Gone(id) });
            return Ok((403, None));
        }
        // Not with the slot locked: the window looks at it, and a slow disk
        // would stop it.
        self.put(Slot::Preparing);
        let (files, folders) = match self.places(files) {
            Ok(places) => places,
            Err(e) => {
                self.put(Slot::Free);
                (self.told)(Event::Failed {
                    name: offer.name,
                    why: e.to_string(),
                });
                return Ok((500, None));
            }
        };
        let tokens: serde_json::Map<String, Value> = files.iter().map(|(id, f)| (id.clone(), json!(f.token))).collect();
        self.put(Slot::Open(Box::new(Session {
            id: id.clone(),
            from,
            name: offer.name,
            files,
            folders,
            came: Vec::new(),
            bytes: 0,
            total: offer.total,
            last: Instant::now(),
            stop: Arc::default(),
        })));
        if let Ok(mut refused) = self.refused.lock() {
            refused.remove(&from);
        }
        (self.told)(Event::Moved);
        Ok((200, Some(json!({ "sessionId": id, "files": tokens }))))
    }

    fn put(&self, new: Slot) {
        if let Ok(mut slot) = self.slot.lock() {
            *slot = new;
        }
    }

    /// Waits for yes or no. `None` when it no longer matters: they gave up
    /// or left, or nobody answered here.
    fn decide(&self, tls: &mut Tls) -> Option<bool> {
        let since = Instant::now();
        tls.sock.until = None;
        tls.sock.polling = true;
        let answer = loop {
            match self.slot.lock().ok().as_deref() {
                Some(Slot::Asking { answer: Some(answer), .. }) => break Some(*answer),
                Some(Slot::Asking { gone: false, .. }) => {}
                _ => break None,
            }
            if self.stopped() || since.elapsed() > DECIDING {
                break None;
            }
            // Nothing more has to come: anything but silence is that they
            // have gone. This is also the pause between two looks.
            match tls.read(&mut [0u8; 16]) {
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                _ => break None,
            }
        };
        tls.sock.polling = false;
        answer
    }

    fn free(&self) -> Option<u64> {
        let mut folder = self.config.folder.as_path();
        while !folder.exists() {
            folder = folder.parent()?;
        }
        crate::free_space(folder)
    }

    /// LSD-12: a folder that comes gets a name that was free, so that
    /// nothing is mixed with what was there.
    fn places(&self, mut files: HashMap<String, Expected>) -> io::Result<(HashMap<String, Expected>, Arc<Made>)> {
        let base = &self.config.folder;
        std::fs::create_dir_all(base)?;
        let mut tops: HashMap<String, String> = HashMap::new();
        let folders = Made::default();
        for f in files.values_mut().filter(|f| f.parts.len() > 1) {
            let top = f.parts[0].clone();
            if !tops.contains_key(&top) {
                let name = luna_core::ops::unique_name(base, &top, self.config.lang);
                if self.stopped() {
                    return Err(io::ErrorKind::ConnectionAborted.into());
                }
                folders.make(base, std::slice::from_ref(&name))?;
                tops.insert(top.clone(), name);
            }
            f.parts[0] = tops[&top].clone();
        }
        Ok((files, Arc::new(folders)))
    }

    /// One file. The status says how it went.
    fn upload(&self, tls: &mut Tls, request: &mut http::Request, from: IpAddr, query: &HashMap<String, String>, known: &dyn Fn()) -> u16 {
        let (Some(session), Some(id), Some(token)) = (query.get("sessionId"), query.get("fileId"), query.get("token")) else {
            return 400;
        };
        let what = {
            let Ok(mut slot) = self.slot.lock() else { return 500 };
            let Slot::Open(s) = &mut *slot else { return 403 };
            if s.from != from || !http::same(&s.id, session) {
                return 403;
            }
            let Some(f) = s.files.get_mut(id) else { return 403 };
            if !http::same(&f.token, token) || f.status != Status::Waiting {
                return 403;
            }
            if request.length.is_some_and(|n| n != f.size) {
                return 400;
            }
            f.status = Status::Coming;
            f.tries += 1;
            tls.sock.stop.push(s.stop.clone());
            (f.parts.clone(), f.size, f.sha256.clone(), f.modified, s.folders.clone())
        };
        known();
        tls.sock.until = None;
        tls.sock.patience = IDLE;
        let (parts, size, sha256, modified, folders) = what;
        let mut counted = 0;
        let saved = self.save(
            http::Body::of(tls, request),
            &folders,
            &parts,
            size,
            sha256.as_deref(),
            modified,
            session,
            &mut counted,
        );
        // The end of the session cuts the files, not the answer to this one.
        tls.sock.stop.truncate(1);
        let mut over = false;
        let status = {
            let Ok(mut slot) = self.slot.lock() else { return 500 };
            // Closed meanwhile: what came of this one is no longer wanted.
            let Slot::Open(s) = &mut *slot else {
                if let Ok(path) = saved {
                    let _ = std::fs::remove_file(path);
                }
                return 403;
            };
            if s.id != *session {
                return 403;
            }
            s.last = Instant::now();
            let Some(f) = s.files.get_mut(id) else { return 500 };
            let status = match saved {
                Ok(path) => {
                    f.status = Status::Done;
                    s.came.push(path);
                    200
                }
                Err(Unsaved::Differs) => {
                    // It got damaged on its way: it may come again.
                    f.status = if f.tries < 3 { Status::Waiting } else { Status::Failed };
                    s.bytes = s.bytes.saturating_sub(counted);
                    422
                }
                Err(Unsaved::Failed) => {
                    f.status = Status::Failed;
                    500
                }
            };
            over |= s.files.values().all(|f| matches!(f.status, Status::Done | Status::Failed));
            status
        };
        if over {
            self.close(false, |s| s.id == *session);
        } else {
            (self.told)(Event::Moved);
        }
        status
    }

    /// Writes one file: with another name until it is whole, and never
    /// over one that was there.
    #[allow(clippy::too_many_arguments)]
    fn save(
        &self,
        mut body: http::Body<'_, Tls>,
        folders: &Made,
        parts: &[String],
        size: u64,
        sha256: Option<&str>,
        modified: Option<std::time::SystemTime>,
        session: &str,
        counted: &mut u64,
    ) -> Result<PathBuf, Unsaved> {
        struct Draft(PathBuf);
        impl Drop for Draft {
            fn drop(&mut self) {
                let _ = std::fs::remove_file(&self.0);
            }
        }
        let (name, above) = parts.split_last().ok_or(Unsaved::Failed)?;
        let folder = folders.make(&self.config.folder, above)?;
        let draft = folder.join(format!(".{}.lana-part", http::secret(8)?));
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&draft)?;
        let draft = Draft(draft);
        let mut sum = Sha256::new();
        let mut buf = vec![0u8; 64 * 1024];
        let mut shown = Instant::now();
        loop {
            let n = body.read(&mut buf)?;
            if n == 0 {
                break;
            }
            *counted += n as u64;
            // More than it was said to be: what was accepted was not this.
            if *counted > size {
                return Err(Unsaved::Failed);
            }
            file.write_all(&buf[..n])?;
            if sha256.is_some() {
                sum.update(&buf[..n]);
            }
            if let Ok(mut slot) = self.slot.lock() {
                if let Slot::Open(s) = &mut *slot {
                    if s.id == session {
                        s.bytes += n as u64;
                        s.last = Instant::now();
                    }
                }
            }
            if shown.elapsed() > Duration::from_millis(100) {
                shown = Instant::now();
                (self.told)(Event::Moved);
            }
        }
        if *counted != size {
            return Err(Unsaved::Failed);
        }
        if sha256.is_some_and(|said| !said.eq_ignore_ascii_case(&hex(&sum.finalize()))) {
            return Err(Unsaved::Differs);
        }
        if let Some(when) = modified {
            let _ = file.set_modified(when);
        }
        drop(file);
        for _ in 0..100 {
            let to = folder.join(luna_core::ops::unique_name(&folder, name, self.config.lang));
            match luna_core::jobs::rename_to_free(&draft.0, &to) {
                Ok(()) => return Ok(to),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(_) => break,
            }
        }
        Err(Unsaved::Failed)
    }

    /// They want no more of it.
    fn cancelled(&self, from: IpAddr, session: Option<&str>) {
        if let Ok(mut slot) = self.slot.lock() {
            if let Slot::Asking { offer, gone, .. } = &mut *slot {
                if offer.address == from && session.is_none_or(|id| id == offer.id) {
                    *gone = true;
                }
                return;
            }
        }
        if let Some(id) = session {
            self.close(true, |s| s.from == from && http::same(&s.id, id));
        }
    }

    /// Ends the session, if there is one and it is `which`.
    fn close(&self, cut: bool, which: impl Fn(&Session) -> bool) {
        let ended = {
            let Ok(mut slot) = self.slot.lock() else { return };
            if !matches!(&*slot, Slot::Open(s) if which(s)) {
                return;
            }
            std::mem::replace(&mut *slot, Slot::Free)
        };
        let Slot::Open(s) = ended else { return };
        s.stop.store(true, Ordering::Relaxed);
        let failed = s.files.len() - s.came.len();
        (self.told)(Event::Received {
            name: s.name,
            files: s.came,
            failed,
            cut,
        });
    }
}

enum Unsaved {
    Failed,
    /// Its SHA-256 is not the one that was told.
    Differs,
}

impl From<io::Error> for Unsaved {
    fn from(_: io::Error) -> Self {
        Unsaved::Failed
    }
}

pub(super) fn quiet(times: u32) -> Duration {
    if times == 0 {
        return Duration::ZERO;
    }
    Duration::from_secs(10u64.saturating_mul(3u64.saturating_pow(times.saturating_sub(1))).min(3600))
}

pub(super) fn queries(query: &str) -> HashMap<String, String> {
    let text = |t: &str| http::decode(&t.replace('+', " ")).and_then(|b| String::from_utf8(b).ok());
    query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .filter_map(|(k, v)| Some((text(k)?, text(v)?)))
        .collect()
}

/// The question, or the status for one that is not right.
fn read_ask(body: &[u8], id: String, from: IpAddr, shown: Option<&str>) -> Result<(Offer, HashMap<String, Expected>), u16> {
    let ask: Value = serde_json::from_slice(body).map_err(|_| 400u16)?;
    let info = ask.get("info").ok_or(400u16)?;
    let claimed = info.get("fingerprint").and_then(Value::as_str).unwrap_or_default();
    if shown.is_some_and(|s| !s.eq_ignore_ascii_case(claimed)) {
        return Err(403);
    }
    let sender = read_peer(info, (from, PORT).into(), claimed.to_string()).ok_or(400u16)?;
    let asked = ask.get("files").and_then(Value::as_object).ok_or(400u16)?;
    if asked.is_empty() {
        return Err(400);
    }
    if asked.len() > MAX_FILES {
        return Err(413);
    }
    let mut tops = std::collections::HashSet::new();
    let mut files = HashMap::new();
    let mut names = Vec::new();
    let mut total = 0u64;
    for (id, file) in asked {
        let name = file.get("fileName").and_then(Value::as_str).ok_or(400u16)?;
        let size = file.get("size").and_then(Value::as_u64).ok_or(400u16)?;
        total = total.checked_add(size).ok_or(400u16)?;
        let parts = safe_parts(name).ok_or(400u16)?;
        // What is shown is where it will go, not what they wrote.
        names.push((to_show(&parts.join("/")), size));
        if parts.len() > 1 {
            tops.insert(parts[0].clone());
        }
        files.insert(
            id.clone(),
            Expected {
                token: http::secret(16).map_err(|_| 500u16)?,
                parts,
                size,
                sha256: file.get("sha256").and_then(Value::as_str).map(str::to_string),
                modified: file.pointer("/metadata/modified").and_then(Value::as_str).and_then(read_date),
                status: Status::Waiting,
                tries: 0,
            },
        );
    }
    if tops.len() > MAX_FOLDERS {
        return Err(413);
    }
    names.sort();
    names.truncate(100);
    let offer = Offer {
        id,
        name: sender.name,
        model: sender.model,
        address: from,
        files: names,
        count: files.len(),
        total,
        short_of: None,
    };
    Ok((offer, files))
}

/// A date that a file may have: nothing before 1970 nor far ahead.
fn read_date(text: &str) -> Option<std::time::SystemTime> {
    let secs = u64::try_from(chrono::DateTime::parse_from_rfc3339(text).ok()?.timestamp()).ok()?;
    (secs < 1 << 33).then(|| std::time::UNIX_EPOCH + Duration::from_secs(secs))
}

/// LSD-12: where a file may go below the folder: no `..`, nothing from the
/// root, no name that the system cannot hold or that shows as another.
pub(super) fn safe_parts(name: &str) -> Option<Vec<String>> {
    // Windows' own bars, from apps that do not turn them around.
    let name = clean(&name.replace('\\', "/"), 8192);
    let parts = luna_core::archive::safe_path(&name, cfg!(windows)).ok()?;
    (parts.len() <= 32).then(|| parts.iter().map(|part| shorten(part)).collect())
}

/// At most 200 bytes, keeping the extension: room for « (copia 2)».
fn shorten(name: &str) -> String {
    const MOST: usize = 200;
    if name.len() <= MOST {
        return name.to_string();
    }
    let ext = name.rfind('.').map(|i| &name[i..]).filter(|e| e.len() <= 12).unwrap_or_default();
    let mut end = MOST - ext.len();
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{ext}", name[..end].trim_end())
}
