//! «Compartir esta carpeta» (SHR): a folder as a web page, only to read,
//! on one address of this computer and behind a link nobody can guess.
//!
//! Everything asked for is opened from the folder itself, one name at a
//! time and never through a link, so that nothing outside it can be reached.

use crate::http;
use std::ffi::OsString;
use std::fs::File;
use std::io::{self, Read, Seek as _, SeekFrom, Write};
use std::net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

/// The port tried first, so that one rule in a firewall is enough.
pub const PORT: u16 = 53318;
/// Connections served at the same time, and those of one address.
const MAX_CLIENTS: usize = 32;
const MAX_OF_ADDRESS: usize = 12;
/// The rows of a page; of the rest it says how many there are.
const MAX_ROWS: usize = 5000;

/// An address of this computer where a folder can be shared.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Net {
    pub address: Ipv4Addr,
    pub interface: String,
    pub kind: NetKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum NetKind {
    /// Only the devices of the tailnet, and encrypted by it.
    Tailscale,
    /// Cable or Wi-Fi.
    Local,
    /// Any other: a VPN, for example.
    Other,
}

/// Whether an address is of those Tailscale gives (100.64.0.0/10).
pub(crate) fn of_tailscale(address: Ipv4Addr) -> bool {
    let [a, b, ..] = address.octets();
    a == 100 && (64..128).contains(&b)
}

/// What an interface is; `None` for this computer's own and those of
/// containers and virtual machines.
fn net_kind(interface: &str, address: Ipv4Addr) -> Option<NetKind> {
    let name = interface.to_ascii_lowercase();
    let starts = |list: &[&str]| list.iter().any(|p| name.starts_with(p));
    if address.is_loopback() || address.is_link_local() || address.is_unspecified() {
        None
    } else if of_tailscale(address) && starts(&["tailscale", "utun"]) {
        Some(NetKind::Tailscale)
    } else if starts(&[
        "podman",
        "docker",
        "veth",
        "br-",
        "virbr",
        "vnet",
        "lxc",
        "lxd",
        "cni",
        "vmnet",
        "vethernet",
        "vboxnet",
        "incus",
        "waydroid",
    ]) {
        None
    } else if starts(&["en", "eth", "wl", "wi-fi", "ethernet"]) {
        Some(NetKind::Local)
    } else {
        Some(NetKind::Other)
    }
}

/// The addresses where a folder can be shared, Tailscale's first.
pub fn networks() -> Vec<Net> {
    let mut found = Vec::new();
    for (interface, data) in &sysinfo::Networks::new_with_refreshed_list() {
        for ip in data.ip_networks() {
            let IpAddr::V4(address) = ip.addr else { continue };
            if let Some(kind) = net_kind(interface, address) {
                found.push(Net {
                    address,
                    interface: interface.clone(),
                    kind,
                });
            }
        }
    }
    found.sort_by(|a, b| (a.kind, &a.interface, a.address).cmp(&(b.kind, &b.interface, b.address)));
    found.dedup();
    found
}

/// The words of the page, in the window's language.
#[derive(Clone, Debug, Default)]
pub struct Texts {
    pub lang: String,
    pub empty: String,
    pub up: String,
    /// «… y %1 más», when they are too many for a page.
    pub more: String,
    /// «Solo lectura · compartida con Lana».
    pub foot: String,
}

/// What has been taken so far.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Taken {
    pub files: usize,
    /// The last one: its name and who took it.
    pub last: Option<(String, IpAddr)>,
}

struct Inner {
    root: Root,
    name: String,
    token: String,
    texts: Texts,
    /// Only to clients of the tailnet.
    tailnet: bool,
    stop: AtomicBool,
    clients: Mutex<Vec<Client>>,
    /// One folder read at a time: a large one takes memory.
    listing: Mutex<()>,
    taken: Mutex<Taken>,
    told: Box<dyn Fn() + Send + Sync>,
}

impl Inner {
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
}

/// A folder being shared, until this is dropped.
pub struct Share {
    inner: Arc<Inner>,
    pub folder: PathBuf,
    pub address: SocketAddr,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Share {
    /// Begins to share `folder` on `net`; `told` is called when something
    /// has been taken.
    pub fn start(folder: &Path, net: &Net, texts: Texts, told: impl Fn() + Send + Sync + 'static) -> io::Result<Share> {
        let tailnet = net.kind == NetKind::Tailscale;
        Share::start_at(folder, net.address, &[PORT, 0], tailnet, texts, told)
    }

    fn start_at(folder: &Path, address: Ipv4Addr, ports: &[u16], tailnet: bool, texts: Texts, told: impl Fn() + Send + Sync + 'static) -> io::Result<Share> {
        let root = Root::open(folder)?;
        let mut listener = Err(io::Error::from(io::ErrorKind::AddrInUse));
        for port in ports {
            listener = TcpListener::bind((address, *port));
            // Only a port taken is a reason to try another.
            if !matches!(&listener, Err(e) if e.kind() == io::ErrorKind::AddrInUse) {
                break;
            }
        }
        let listener = listener?;
        // Asked now and then: a thread waiting in `accept` could not be
        // stopped once the network is gone.
        listener.set_nonblocking(true)?;
        let inner = Arc::new(Inner {
            root,
            name: folder.file_name().unwrap_or(folder.as_os_str()).to_string_lossy().into_owned(),
            token: http::secret(16)?,
            texts,
            tailnet,
            stop: AtomicBool::new(false),
            clients: Mutex::default(),
            listing: Mutex::default(),
            taken: Mutex::default(),
            told: Box::new(told),
        });
        let address = listener.local_addr()?;
        let of_thread = inner.clone();
        let thread = std::thread::spawn(move || {
            serve(&listener, &of_thread);
            deafen(&listener);
        });
        Ok(Share {
            inner,
            folder: folder.to_path_buf(),
            address,
            thread: Some(thread),
        })
    }

    /// The link: who has it sees the folder.
    pub fn link(&self) -> String {
        format!("http://{}/{}/", self.address, self.inner.token)
    }

    pub fn taken(&self) -> Taken {
        self.inner.taken.lock().map(|t| t.clone()).unwrap_or_default()
    }
}

impl Drop for Share {
    /// No new connection from here on, and those under way are cut.
    fn drop(&mut self) {
        self.inner.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        // The thread that lets them in has ended: these are all.
        if let Ok(clients) = self.inner.clients.lock() {
            for c in clients.iter() {
                let _ = c.stream.shutdown(Shutdown::Both);
            }
        }
    }
}

/// A connection being served.
pub(crate) struct Client {
    pub number: u64,
    pub from: IpAddr,
    /// It showed the secret of the link.
    pub known: bool,
    /// To cut it from another thread.
    pub stream: TcpStream,
}

/// SHR-07: room for one more from that address. Whoever has not shown the
/// link gives way, the oldest first, so that nobody without it can fill
/// the places of those who have it.
pub(crate) fn make_room(clients: &mut Vec<Client>, from: IpAddr) -> bool {
    let of_address = clients.iter().filter(|c| c.from == from).count() >= MAX_OF_ADDRESS;
    if !of_address && clients.len() < MAX_CLIENTS {
        return true;
    }
    let Some(i) = clients.iter().position(|c| !c.known && (!of_address || c.from == from)) else {
        return false;
    };
    let _ = clients.remove(i).stream.shutdown(Shutdown::Both);
    true
}

/// Closing is not enough: a program being started at that moment has a
/// copy of every open file until it begins, and the port would go on
/// taking connections meanwhile. This ends it for all the copies.
pub(crate) fn deafen(listener: &TcpListener) {
    #[cfg(unix)]
    let _ = rustix::net::shutdown(listener, rustix::net::Shutdown::Both);
    #[cfg(not(unix))]
    let _ = listener;
}

fn serve(listener: &TcpListener, inner: &Arc<Inner>) {
    let mut number = 0;
    while !inner.stopped() {
        let Ok((stream, from)) = listener.accept() else {
            std::thread::sleep(Duration::from_millis(100));
            continue;
        };
        let from = from.ip();
        let allowed = !inner.tailnet || matches!(from, IpAddr::V4(ip) if of_tailscale(ip));
        let Ok(copy) = stream.try_clone() else { continue };
        number += 1;
        {
            let Ok(mut clients) = inner.clients.lock() else { return };
            if !allowed || !make_room(&mut clients, from) {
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
        let _ = std::thread::Builder::new().spawn(move || client(stream, from, leaves.1, &leaves.0));
    }
}

fn client(mut stream: TcpStream, from: IpAddr, number: u64, inner: &Inner) -> io::Result<()> {
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(Duration::from_secs(3)))?;
    // A phone may leave a download waiting for a while.
    stream.set_write_timeout(Some(Duration::from_secs(300)))?;
    let request = http::read_request(&mut stream)?;
    let token = request.path.trim_start_matches('/').split('/').next().unwrap_or_default();
    if http::same(token, &inner.token) {
        if let Ok(mut clients) = inner.clients.lock() {
            if let Some(c) = clients.iter_mut().find(|c| c.number == number) {
                c.known = true;
            }
        }
    }
    answer(&mut stream, &request, from, inner)
}

const SAFE: [(&str, &str); 3] = [
    ("X-Content-Type-Options", "nosniff"),
    ("Referrer-Policy", "no-referrer"),
    ("Cache-Control", "no-store"),
];

fn plain(to: &mut impl Write, status: u16) -> io::Result<()> {
    let mut headers = SAFE.to_vec();
    headers.push(("Content-Length", "0"));
    http::write_head(to, status, &headers)
}

fn answer(to: &mut impl Write, request: &http::Request, from: IpAddr, inner: &Inner) -> io::Result<()> {
    let head_only = request.method == "HEAD";
    let mut parts = request.path.trim_start_matches('/').split('/');
    // The same answer for a wrong link and for what is not there.
    if !http::same(parts.next().unwrap_or_default(), &inner.token) {
        return plain(to, 404);
    }
    if request.method != "GET" && !head_only {
        return plain(to, 405);
    }
    let Some(names) = parts.filter(|p| !p.is_empty()).map(safe_name).collect::<Option<Vec<_>>>() else {
        return plain(to, 404);
    };
    let one = inner.listing.lock();
    let found = inner.root.find(&names);
    // Stopped while it was being looked for.
    if inner.stopped() {
        return Err(io::ErrorKind::ConnectionAborted.into());
    }
    match found {
        Ok(Found::Folder(items, more)) => {
            let page = page(inner, &names, items, more);
            drop(one);
            let mut headers = SAFE.to_vec();
            let length = page.len().to_string();
            headers.extend([
                ("Content-Type", "text/html; charset=utf-8"),
                (
                    "Content-Security-Policy",
                    "default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
                ),
                ("Content-Length", &length),
            ]);
            http::write_head(to, 200, &headers)?;
            if !head_only {
                to.write_all(page.as_bytes())?;
            }
            Ok(())
        }
        Ok(Found::File(file, size)) => {
            drop(one);
            let name = names.last().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            send_file(to, request, inner, file, size, &name, from, head_only)
        }
        Err(_) => plain(to, 404),
    }
}

/// A name of the link, if it is one: nothing hidden, and nothing that a
/// system could take for a path.
fn safe_name(part: &str) -> Option<OsString> {
    let bytes = http::decode(part)?;
    if bytes.is_empty() || bytes[0] == b'.' || bytes.iter().any(|b| matches!(b, b'/' | 0)) {
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt as _;
        Some(OsString::from_vec(bytes))
    }
    #[cfg(not(unix))]
    {
        // Drives and streams (`C:`, `a.txt:b`), devices, and the names that
        // Windows reads as others.
        let name = String::from_utf8(bytes).ok()?;
        let stem = name.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
        let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL") || (stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")));
        (!name.contains(['\\', ':']) && !name.ends_with(['.', ' ']) && !device).then(|| name.into())
    }
}

/// What browsers show by themselves and cannot carry a program.
fn shown_type(name: &str) -> Option<&'static str> {
    let ext = name.rsplit_once('.')?.1.to_ascii_lowercase();
    Some(match ext.as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "heic" => "image/heic",
        "mp4" | "m4v" => "video/mp4",
        "mov" => "video/quicktime",
        "webm" => "video/webm",
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "ogg" | "opus" | "oga" => "audio/ogg",
        "flac" => "audio/flac",
        "wav" => "audio/wav",
        "txt" | "md" | "log" => "text/plain; charset=utf-8",
        _ => return None,
    })
}

/// `bytes=A-B`, `bytes=A-` and `bytes=-N` of a file; `Err` when it is
/// outside of it, `None` for the whole file (also for several ranges).
fn range(text: Option<&str>, size: u64) -> Result<Option<(u64, u64)>, ()> {
    let Some((from, to)) = text.and_then(|t| t.strip_prefix("bytes=")).and_then(|t| t.split_once('-')) else {
        return Ok(None);
    };
    let (start, end) = match (from.trim().parse::<u64>(), to.trim().parse::<u64>()) {
        (Ok(a), Ok(b)) if a <= b => (a, b.min(size.saturating_sub(1))),
        (Ok(a), Err(_)) if to.trim().is_empty() => (a, size.saturating_sub(1)),
        (Err(_), Ok(n)) if from.trim().is_empty() => (size.saturating_sub(n), size.saturating_sub(1)),
        _ => return Ok(None),
    };
    if start >= size || start > end {
        return Err(());
    }
    Ok(Some((start, end)))
}

#[allow(clippy::too_many_arguments)]
fn send_file(
    to: &mut impl Write,
    request: &http::Request,
    inner: &Inner,
    mut file: File,
    size: u64,
    name: &str,
    from: IpAddr,
    head_only: bool,
) -> io::Result<()> {
    let tag = file_tag(&file);
    // A part of what the file was before is of no use with the rest of now.
    let asked = request.range.as_deref().filter(|_| request.if_range.as_ref().is_none_or(|t| *t == tag));
    let Ok(range) = range(asked, size) else {
        let whole = format!("bytes */{size}");
        let mut headers = SAFE.to_vec();
        headers.extend([("Content-Length", "0"), ("Content-Range", whole.as_str())]);
        return http::write_head(to, 416, &headers);
    };
    let (start, length) = range.map_or((0, size), |(a, b)| (a, b - a + 1));
    let kind = shown_type(name);
    let way = if kind.is_some() { "inline" } else { "attachment" };
    let disposition = format!("{way}; filename*=UTF-8''{}", http::encode(name.as_bytes()));
    let length_text = length.to_string();
    let content_range = format!("bytes {start}-{}/{size}", (start + length).saturating_sub(1));
    let mut headers = SAFE.to_vec();
    headers.extend([
        ("Content-Type", kind.unwrap_or("application/octet-stream")),
        (
            "Content-Security-Policy",
            "default-src 'none'; img-src 'self'; media-src 'self'; style-src 'unsafe-inline'",
        ),
        ("Content-Disposition", &disposition),
        ("Content-Length", &length_text),
        ("Accept-Ranges", "bytes"),
        ("ETag", &tag),
    ]);
    if range.is_some() {
        headers.push(("Content-Range", &content_range));
    }
    http::write_head(to, if range.is_some() { 206 } else { 200 }, &headers)?;
    if head_only {
        return Ok(());
    }
    // A player asks for one file in many pieces, after a tiny one to try:
    // counted by its beginning.
    if start == 0 && (length == size || length > 1024) {
        if let Ok(mut taken) = inner.taken.lock() {
            taken.files += 1;
            taken.last = Some((name.to_string(), from));
        }
        (inner.told)();
    }
    file.seek(SeekFrom::Start(start))?;
    let mut left = file.take(length);
    let mut buf = vec![0u8; 128 * 1024];
    loop {
        if inner.stopped() {
            return Err(io::ErrorKind::ConnectionAborted.into());
        }
        let n = left.read(&mut buf)?;
        if n == 0 {
            return to.flush();
        }
        to.write_all(&buf[..n])?;
    }
}

/// Changes when the file does.
fn file_tag(file: &File) -> String {
    let Ok(meta) = file.metadata() else { return "\"\"".into() };
    let when = meta.modified().ok().and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok());
    #[cfg(unix)]
    let number = std::os::unix::fs::MetadataExt::ino(&meta);
    #[cfg(not(unix))]
    let number = 0;
    format!("\"{:x}-{:x}-{number:x}\"", when.unwrap_or_default().as_nanos(), meta.len())
}

/// A date of any file, also those no calendar has.
fn date_text(when: SystemTime) -> String {
    let secs = when.duration_since(SystemTime::UNIX_EPOCH).ok().and_then(|d| i64::try_from(d.as_secs()).ok());
    secs.and_then(|s| chrono::DateTime::from_timestamp(s, 0))
        .filter(|t| (1..=9999).contains(&chrono::Datelike::year(t)))
        .map(|t| t.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_default()
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

fn bytes_of(name: &std::ffi::OsStr) -> Vec<u8> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt as _;
        name.as_bytes().to_vec()
    }
    #[cfg(not(unix))]
    name.to_string_lossy().into_owned().into_bytes()
}

fn size_text(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "kB", "MB", "GB", "TB"];
    let (mut n, mut unit) = (bytes as f64, 0);
    while n >= 999.5 && unit < UNITS.len() - 1 {
        n /= 1000.0;
        unit += 1;
    }
    if unit == 0 || n >= 99.5 {
        format!("{n:.0} {}", UNITS[unit])
    } else {
        format!("{n:.1} {}", UNITS[unit])
    }
}

fn page(inner: &Inner, names: &[OsString], mut items: Vec<Item>, more: usize) -> String {
    items.sort_by_cached_key(|i| (!i.folder, i.name.to_string_lossy().to_lowercase()));
    let mut base = format!("/{}/", inner.token);
    for name in names {
        base.push_str(&http::encode(&bytes_of(name)));
        base.push('/');
    }
    let title = names.last().map_or(inner.name.clone(), |n| n.to_string_lossy().into_owned());
    let title = escape(&title);
    let mut rows = String::new();
    if !names.is_empty() {
        let up = base.trim_end_matches('/').rsplit_once('/').map_or("", |(up, _)| up);
        rows.push_str(&format!("<li><a href=\"{up}/\"><b>↑ {}</b></a></li>", escape(&inner.texts.up)));
    }
    if items.is_empty() {
        rows.push_str(&format!("<li><p>{}</p></li>", escape(&inner.texts.empty)));
    }
    for item in &items {
        let link = http::encode(&bytes_of(&item.name));
        let name = escape(&item.name.to_string_lossy());
        if item.folder {
            rows.push_str(&format!("<li><a href=\"{base}{link}/\"><b>📁 {name}</b></a></li>"));
        } else {
            let when = item.modified.map(date_text).unwrap_or_default();
            rows.push_str(&format!(
                "<li><a href=\"{base}{link}\"><b>{name}</b><small>{} · {when}</small></a></li>",
                size_text(item.size)
            ));
        }
    }
    if more > 0 {
        let text = inner.texts.more.replace("%1", &more.to_string());
        rows.push_str(&format!("<li><p>{}</p></li>", escape(&text)));
    }
    format!(
        "<!DOCTYPE html><html lang=\"{}\"><head><meta charset=\"utf-8\">\
<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><meta name=\"robots\" content=\"noindex\">\
<title>{title}</title><style>\
:root{{color-scheme:light dark;--bg:#f6f5fa;--card:#fff;--fg:#25222e;--dim:#6b6678;--line:#e4e1ec}}\
@media(prefers-color-scheme:dark){{:root{{--bg:#16151b;--card:#201e28;--fg:#eceaf3;--dim:#a5a0b5;--line:#322f3d}}}}\
body{{margin:0 auto;max-width:46rem;padding:1rem;background:var(--bg);color:var(--fg);font:1rem/1.4 system-ui,sans-serif}}\
h1{{font-size:1.3rem;overflow-wrap:anywhere}}ul{{list-style:none;margin:0;padding:0;background:var(--card);border-radius:12px}}\
li+li{{border-top:1px solid var(--line)}}a,p{{display:block;margin:0;padding:.8rem 1rem;color:inherit;text-decoration:none}}\
a:hover{{text-decoration:underline}}b{{font-weight:500;overflow-wrap:anywhere}}small{{display:block;color:var(--dim)}}\
footer{{margin:1rem 0;color:var(--dim);font-size:.85rem}}</style></head>\
<body><h1>{title}</h1><ul>{rows}</ul><footer>{}</footer></body></html>",
        escape(&inner.texts.lang),
        escape(&inner.texts.foot)
    )
}

/// One row of the page.
struct Item {
    name: OsString,
    folder: bool,
    size: u64,
    modified: Option<SystemTime>,
}

enum Found {
    /// What fits in a page, and how many more there are.
    Folder(Vec<Item>, usize),
    File(File, u64),
}

/// The shared folder, kept open: what is asked for is looked for from it.
#[cfg(unix)]
struct Root(std::os::fd::OwnedFd);

#[cfg(unix)]
impl Root {
    fn open(folder: &Path) -> io::Result<Root> {
        use rustix::fs::{Mode, OFlags};
        Ok(Root(rustix::fs::open(
            folder,
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
            Mode::empty(),
        )?))
    }

    /// SHR-05: a name at a time, each from the folder before, refusing
    /// links; not waiting for the other end of a pipe.
    fn find(&self, names: &[OsString]) -> io::Result<Found> {
        use rustix::fs::{Mode, OFlags};
        let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC | OFlags::NOCTTY;
        let mut at = File::from(rustix::fs::openat(&self.0, ".", flags | OFlags::DIRECTORY, Mode::empty())?);
        for (i, name) in names.iter().enumerate() {
            // Never opened: devices and pipes may do something by that alone.
            let stat = rustix::fs::statat(&at, name, rustix::fs::AtFlags::SYMLINK_NOFOLLOW)?;
            let kind = rustix::fs::FileType::from_raw_mode(stat.st_mode);
            let last = i + 1 == names.len();
            if !(kind.is_dir() || (last && kind.is_file())) {
                return Err(io::ErrorKind::NotFound.into());
            }
            at = File::from(rustix::fs::openat(&at, name, flags, Mode::empty())?);
        }
        let meta = at.metadata()?;
        if meta.is_file() {
            return Ok(Found::File(at, meta.len()));
        }
        if !meta.is_dir() {
            return Err(io::ErrorKind::NotFound.into());
        }
        let (mut items, mut more) = (Vec::new(), 0);
        for entry in rustix::fs::Dir::read_from(&at)? {
            let entry = entry?;
            let bytes = entry.file_name().to_bytes();
            if bytes.starts_with(b".") {
                continue; // SHR-06
            }
            if items.len() >= MAX_ROWS {
                more += 1;
                continue;
            }
            let Ok(stat) = rustix::fs::statat(&at, entry.file_name(), rustix::fs::AtFlags::SYMLINK_NOFOLLOW) else {
                continue;
            };
            let kind = rustix::fs::FileType::from_raw_mode(stat.st_mode);
            if !kind.is_dir() && !kind.is_file() {
                continue;
            }
            use std::os::unix::ffi::OsStringExt as _;
            items.push(Item {
                name: OsString::from_vec(bytes.to_vec()),
                folder: kind.is_dir(),
                size: u64::try_from(stat.st_size).unwrap_or_default(),
                modified: u64::try_from(stat.st_mtime)
                    .ok()
                    .and_then(|s| SystemTime::UNIX_EPOCH.checked_add(Duration::from_secs(s))),
            });
        }
        Ok(Found::Folder(items, more))
    }
}

/// Where a folder cannot be kept open: by its path, looking at each name.
#[cfg(not(unix))]
struct Root(PathBuf);

#[cfg(not(unix))]
impl Root {
    fn open(folder: &Path) -> io::Result<Root> {
        let folder = folder.canonicalize()?;
        if !folder.is_dir() {
            return Err(io::ErrorKind::NotADirectory.into());
        }
        Ok(Root(folder))
    }

    fn find(&self, names: &[OsString]) -> io::Result<Found> {
        let mut at = self.0.clone();
        for name in names {
            at.push(name);
            if hidden(&at.symlink_metadata()?) {
                return Err(io::ErrorKind::NotFound.into());
            }
        }
        // By its whole name: Windows also takes `SSH~1` for `.ssh`.
        let real = at.canonicalize()?;
        let below = real.strip_prefix(&self.0).map_err(|_| io::ErrorKind::NotFound)?;
        if below.iter().any(|n| n.to_string_lossy().starts_with('.')) {
            return Err(io::ErrorKind::NotFound.into());
        }
        let meta = at.symlink_metadata()?;
        if meta.is_file() {
            let file = File::open(&at)?;
            let size = file.metadata()?.len();
            return Ok(Found::File(file, size));
        }
        let (mut items, mut more) = (Vec::new(), 0);
        for entry in std::fs::read_dir(&at)?.flatten() {
            let Ok(meta) = entry.metadata() else { continue };
            if hidden(&meta) || entry.file_name().to_string_lossy().starts_with('.') || !(meta.is_dir() || meta.is_file()) {
                continue;
            }
            if items.len() >= MAX_ROWS {
                more += 1;
                continue;
            }
            items.push(Item {
                name: entry.file_name(),
                folder: meta.is_dir(),
                size: meta.len(),
                modified: meta.modified().ok(),
            });
        }
        Ok(Found::Folder(items, more))
    }
}

/// Hidden, of the system, or a link of any kind.
#[cfg(windows)]
fn hidden(meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt as _;
    meta.is_symlink() || meta.file_attributes() & (0x2 | 0x4 | 0x400) != 0
}

#[cfg(not(any(unix, windows)))]
fn hidden(meta: &std::fs::Metadata) -> bool {
    meta.is_symlink()
}

#[cfg(all(test, unix))]
#[path = "share_tests.rs"]
mod tests;
