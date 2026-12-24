//! LSD-02: who can take files. While the window for sending is open the
//! addresses beside this computer's are asked one by one, and what other
//! devices announce is listened to. Nothing is said of this computer to
//! those that are not LocalSend, and no port of it is opened to TCP.

use super::*;
use crate::share::{Net, NetKind};
use std::collections::HashMap;
use std::net::UdpSocket;
use std::sync::atomic::AtomicUsize;
use std::sync::mpsc::{sync_channel, SyncSender};
use std::sync::Mutex;

/// Addresses asked at the same time.
const AT_ONCE: usize = 48;
/// How long one may take to answer the first call.
const PATIENCE: Duration = Duration::from_millis(800);
/// Devices kept: a network cannot make the list grow for ever.
const MAX_PEERS: usize = 500;

/// Of those, the ones of one address: nobody fills the list alone.
const MAX_OF_ADDRESS: usize = 8;

/// The devices found, in the order they were.
#[derive(Default)]
pub(super) struct Peers(Mutex<Vec<Peer>>);

impl Peers {
    pub(super) fn list(&self) -> Vec<Peer> {
        self.0.lock().map(|p| p.clone()).unwrap_or_default()
    }

    pub(super) fn clear(&self) {
        if let Ok(mut peers) = self.0.lock() {
            peers.clear();
        }
    }

    /// `true` when it was not there, or has changed. One device is one row,
    /// however many addresses it has.
    pub(super) fn add(&self, peer: Peer) -> bool {
        let Ok(mut peers) = self.0.lock() else { return false };
        if let Some(there) = peers.iter_mut().find(|p| p.fingerprint == peer.fingerprint) {
            let same = *there == peer;
            *there = peer;
            return !same;
        }
        if peers.iter().filter(|p| p.address.ip() == peer.address.ip()).count() >= MAX_OF_ADDRESS {
            return false;
        }
        if peers.len() >= MAX_PEERS {
            peers.remove(0);
        }
        peers.push(peer);
        true
    }
}

/// Asks one address who it is.
fn probe(config: &Arc<ClientConfig>, address: SocketAddr, expected: Option<&str>, within: Duration, stop: &[Arc<AtomicBool>]) -> io::Result<Peer> {
    let mut call = connect(config, address, expected, within, stop)?;
    call.tls.sock.until = Some(Instant::now() + Duration::from_secs(5));
    let (status, body) = call.ask("GET", "/info", None)?;
    let info = (status == 200).then(|| serde_json::from_slice(&body).ok()).flatten();
    info.and_then(|info: Value| read_peer(&info, address, call.fingerprint.clone()))
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "not LocalSend"))
}

/// Why an address that was typed cannot be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotFound {
    /// No such name.
    NoName,
    /// Nobody answers: off, LocalSend closed, or a firewall.
    Silent,
    /// Somebody answers, but not LocalSend encrypted.
    Other,
}

/// LSD-04: the device at an address that was typed: a name or an address,
/// with its port if it is another. Waits: for a thread.
pub fn look_up(identity: &Identity, typed: &str) -> Result<Peer, NotFound> {
    use std::net::ToSocketAddrs as _;
    let typed = typed.trim().trim_start_matches("https://").trim_end_matches('/');
    let found = if typed.parse::<IpAddr>().is_err() && typed.rsplit_once(':').is_some_and(|(_, port)| port.parse::<u16>().is_ok()) {
        typed.to_socket_addrs()
    } else {
        (typed, PORT).to_socket_addrs()
    };
    let mut addresses: Vec<SocketAddr> = found.map_err(|_| NotFound::NoName)?.collect();
    // IPv4 first: it is what the app listens on everywhere.
    addresses.sort_by_key(|a| !a.is_ipv4());
    if addresses.is_empty() {
        return Err(NotFound::NoName);
    }
    let config = identity.client().map_err(|_| NotFound::Other)?;
    let mut why = NotFound::Silent;
    for address in addresses.into_iter().take(4) {
        match probe(&config, address, None, Duration::from_secs(4), &[]) {
            Ok(peer) => return Ok(peer),
            Err(e) if e.kind() == io::ErrorKind::InvalidData => why = NotFound::Other,
            Err(_) => {}
        }
    }
    Err(why)
}

/// The search of one window, until this is dropped.
pub struct Search {
    peers: Arc<Peers>,
    left: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
}

impl Search {
    /// `told` is called when there is somebody new, and at the end.
    pub fn start(identity: &Identity, nets: &[Net], told: impl Fn() + Send + Sync + 'static) -> io::Result<Search> {
        // Never a public one, as a server's may be: the addresses beside it
        // are other people's.
        let at_home = |n: &&Net| n.kind == NetKind::Local && near(n.address.into());
        let local: Vec<&Net> = nets.iter().filter(at_home).take(3).collect();
        let addresses = local.iter().flat_map(|n| beside(n.address)).collect();
        let interfaces: Vec<Ipv4Addr> = local.iter().map(|n| n.address).collect();
        Search::over(identity, addresses, (!interfaces.is_empty()).then_some((interfaces, PORT)), told)
    }

    /// Only among these addresses, with nothing listened to: the tests'.
    pub fn among(identity: &Identity, addresses: Vec<SocketAddr>, told: impl Fn() + Send + Sync + 'static) -> io::Result<Search> {
        Search::over(identity, addresses, None, told)
    }

    pub(super) fn over(
        identity: &Identity,
        addresses: Vec<SocketAddr>,
        listen: Option<(Vec<Ipv4Addr>, u16)>,
        told: impl Fn() + Send + Sync + 'static,
    ) -> io::Result<Search> {
        let config = identity.client()?;
        let search = Search {
            peers: Arc::default(),
            left: Arc::new(AtomicUsize::new(AT_ONCE.min(addresses.len()))),
            stop: Arc::default(),
        };
        let own = identity.fingerprint.clone();
        let told: Arc<dyn Fn() + Send + Sync> = Arc::new(told);
        let (peers, tell) = (search.peers.clone(), told.clone());
        let found: Arc<dyn Fn(Peer) + Send + Sync> = Arc::new(move |peer: Peer| {
            if peer.fingerprint != own && peers.add(peer) {
                tell();
            }
        });
        let next = Arc::new(AtomicUsize::new(0));
        let addresses = Arc::new(addresses);
        for _ in 0..search.left.load(Ordering::Relaxed) {
            let (config, addresses, next) = (config.clone(), addresses.clone(), next.clone());
            let (found, told) = (found.clone(), told.clone());
            let (left, stop) = (search.left.clone(), search.stop.clone());
            std::thread::spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    let Some(address) = addresses.get(next.fetch_add(1, Ordering::Relaxed)) else {
                        break;
                    };
                    if let Ok(peer) = probe(&config, *address, None, PATIENCE, std::slice::from_ref(&stop)) {
                        found(peer);
                    }
                }
                if left.fetch_sub(1, Ordering::Relaxed) == 1 {
                    told();
                }
            });
        }
        // Not being able to listen is no reason not to ask.
        if let Some(socket) = listen.and_then(|(interfaces, port)| listener(&interfaces, port).ok()) {
            let stop = search.stop.clone();
            let own = identity.fingerprint.clone();
            hear(socket, own, search.stop.clone(), move |heard| {
                if let Ok(peer) = probe(&config, heard.address, Some(&heard.fingerprint), PATIENCE, std::slice::from_ref(&stop)) {
                    found(peer);
                }
            });
        }
        Ok(search)
    }

    pub fn peers(&self) -> Vec<Peer> {
        self.peers.list()
    }

    /// Whether there are still addresses to ask.
    pub fn busy(&self) -> bool {
        self.left.load(Ordering::Relaxed) > 0
    }
}

impl Drop for Search {
    /// The threads end by themselves, within a second.
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// The other 253 addresses that begin like this one.
fn beside(own: Ipv4Addr) -> Vec<SocketAddr> {
    let [a, b, c, d] = own.octets();
    (1..255u8).filter(|n| *n != d).map(|n| SocketAddr::from(([a, b, c, n], PORT))).collect()
}

/// A socket that hears what is announced on these interfaces, beside the
/// LocalSend app of this same computer if it is open.
pub(super) fn listener(interfaces: &[Ipv4Addr], port: u16) -> io::Result<UdpSocket> {
    use socket2::{Domain, Protocol, Socket, Type};
    let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    socket.set_reuse_address(true)?;
    #[cfg(unix)]
    socket.set_reuse_port(true)?;
    socket.bind(&SocketAddr::from((Ipv4Addr::UNSPECIFIED, port)).into())?;
    let joined = interfaces.iter().filter(|i| socket.join_multicast_v4(&GROUP, i).is_ok()).count();
    if joined == 0 && !interfaces.is_empty() {
        return Err(io::ErrorKind::AddrNotAvailable.into());
    }
    let socket = UdpSocket::from(socket);
    socket.set_read_timeout(Some(SLICE))?;
    Ok(socket)
}

/// A device that has announced itself. Anybody can write one of these:
/// nothing in it is taken for true until the device itself is called.
pub(super) struct Heard {
    pub address: SocketAddr,
    pub fingerprint: String,
    /// It asks the others to say who they are.
    pub asks: bool,
}

/// What a datagram says, if it is of another encrypted LocalSend.
pub(super) fn read_heard(data: &[u8], from: SocketAddr, own: &str) -> Option<Heard> {
    let said: Value = serde_json::from_slice(data).ok()?;
    let text = |key: &str| said.get(key).and_then(Value::as_str);
    let fingerprint = text("fingerprint")?;
    let is_one = fingerprint.len() == 64 && fingerprint.bytes().all(|b| b.is_ascii_hexdigit());
    if !is_one || fingerprint.eq_ignore_ascii_case(own) || text("protocol") != Some("https") || !near(from.ip()) {
        return None;
    }
    let port = match said.get("port") {
        None => PORT,
        Some(port) => u16::try_from(port.as_u64()?).ok().filter(|p| *p >= 1024)?,
    };
    Some(Heard {
        address: (from.ip(), port).into(),
        fingerprint: fingerprint.to_ascii_uppercase(),
        asks: said
            .get("announce")
            .or_else(|| said.get("announcement"))
            .and_then(Value::as_bool)
            .unwrap_or(false),
    })
}

/// Listens until `stop`. What is heard is answered on one thread, one at a
/// time, and each address once every few seconds: a stranger's datagrams
/// cannot make this computer call others without end.
pub(super) fn hear(socket: UdpSocket, own: String, stop: Arc<AtomicBool>, mut answer: impl FnMut(Heard) + Send + 'static) {
    let (tx, rx): (SyncSender<Heard>, _) = sync_channel(32);
    std::thread::spawn(move || {
        while let Ok(heard) = rx.recv() {
            answer(heard);
        }
    });
    std::thread::spawn(move || {
        let mut last: HashMap<IpAddr, Instant> = HashMap::new();
        let mut buf = [0u8; 4096];
        while !stop.load(Ordering::Relaxed) {
            let (n, from) = match socket.recv_from(&mut buf) {
                Ok(got) => got,
                Err(e) if not_yet(&e) => continue,
                Err(_) => {
                    std::thread::sleep(SLICE);
                    continue;
                }
            };
            let Some(heard) = read_heard(&buf[..n], from, &own) else { continue };
            last.retain(|_, when| when.elapsed() < Duration::from_secs(5));
            if last.len() < 256 && !last.contains_key(&from.ip()) {
                last.insert(from.ip(), Instant::now());
                let _ = tx.try_send(heard);
            }
        }
    });
}
