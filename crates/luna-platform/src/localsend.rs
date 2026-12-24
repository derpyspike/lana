//! LocalSend (LSD): files to and from the LocalSend apps of the same
//! network, with their protocol (v2, <https://github.com/localsend/protocol>).
//!
//! Always encrypted. Each device has a certificate made by itself; the
//! SHA-256 of it is the device's fingerprint, and whoever answers is
//! compared with it before anything is said. Here: what sending
//! ([`send`]), looking for devices ([`search`]) and receiving
//! ([`receive`]) share.

use crate::http;
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use rustls::{ClientConfig, ClientConnection, DigitallySignedStruct, ServerConfig, SignatureScheme, StreamOwned};
use serde_json::{json, Value};
use sha2::{Digest as _, Sha256};
use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[path = "localsend_receive.rs"]
pub mod receive;
#[path = "localsend_search.rs"]
pub mod search;
#[path = "localsend_send.rs"]
pub mod send;

/// The port of LocalSend, TCP and UDP.
pub const PORT: u16 = 53317;
const GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 167);
const API: &str = "/api/localsend/v2";
const VERSION: &str = "2.0";
/// The most files in one go, sent or received.
pub const MAX_FILES: usize = 10_000;
/// How often something waiting looks whether it has to stop.
const SLICE: Duration = Duration::from_millis(200);

/// This computer for the others: a certificate and its key.
pub struct Identity {
    certificate: CertificateDer<'static>,
    key: Vec<u8>,
    pub fingerprint: String,
}

impl Identity {
    /// Where it is kept.
    pub fn file() -> Option<PathBuf> {
        Some(dirs::data_local_dir()?.join("lana").join("localsend.identity"))
    }

    /// The one kept in `file`, or a new one kept there: devices know this
    /// computer by it.
    pub fn load_or_create(file: &Path) -> io::Result<Identity> {
        match std::fs::read_to_string(file) {
            Ok(text) => {
                if let Some(identity) = Identity::parse(&text) {
                    return Ok(identity);
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        let identity = Identity::create()?;
        let folder = file.parent().ok_or(io::ErrorKind::InvalidInput)?;
        crate::private::make_private(folder)?;
        let draft = folder.join(format!(".localsend-{}", crate::private::random_name()));
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            options.mode(0o600);
        }
        let written = options
            .open(&draft)
            .and_then(|mut f| f.write_all(format!("{}\n{}\n", hex(&identity.certificate), hex(&identity.key)).as_bytes()))
            .and_then(|()| std::fs::rename(&draft, file));
        if written.is_err() {
            let _ = std::fs::remove_file(&draft);
        }
        written.map(|()| identity)
    }

    fn parse(text: &str) -> Option<Identity> {
        let mut lines = text.lines();
        let (certificate, key) = (unhex(lines.next()?)?, unhex(lines.next()?)?);
        let identity = Identity::of(certificate, key);
        // A damaged one is made anew rather than failing each time.
        identity.client().ok().map(|_| identity)
    }

    /// RSA of 2048 bits, as LocalSend's own.
    pub fn create() -> io::Result<Identity> {
        let why = |e: rcgen::Error| io::Error::other(e.to_string());
        let key = rcgen::KeyPair::generate_rsa_for(&rcgen::PKCS_RSA_SHA256, rcgen::RsaKeySize::_2048).map_err(why)?;
        let mut params = rcgen::CertificateParams::default();
        params.distinguished_name = rcgen::DistinguishedName::new();
        params.distinguished_name.push(rcgen::DnType::CommonName, "LocalSend User");
        let certificate = params.self_signed(&key).map_err(why)?;
        Ok(Identity::of(certificate.der().to_vec(), key.serialize_der()))
    }

    fn of(certificate: Vec<u8>, key: Vec<u8>) -> Identity {
        Identity {
            fingerprint: fingerprint(&certificate),
            certificate: certificate.into(),
            key,
        }
    }

    /// How it speaks to others. Who answers is looked at by [`connect`].
    fn client(&self) -> io::Result<Arc<ClientConfig>> {
        let config = ClientConfig::builder_with_provider(provider())
            .with_safe_default_protocol_versions()
            .map_err(io::Error::other)?
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(AnyDevice))
            .with_client_auth_cert(vec![self.certificate.clone()], PrivatePkcs8KeyDer::from(self.key.clone()).into())
            .map_err(io::Error::other)?;
        Ok(Arc::new(config))
    }

    fn server(&self) -> io::Result<Arc<ServerConfig>> {
        let config = ServerConfig::builder_with_provider(provider())
            .with_safe_default_protocol_versions()
            .map_err(io::Error::other)?
            .with_client_cert_verifier(Arc::new(AnyDevice))
            .with_single_cert(vec![self.certificate.clone()], PrivatePkcs8KeyDer::from(self.key.clone()).into())
            .map_err(io::Error::other)?;
        Ok(Arc::new(config))
    }
}

/// For a server whose certificate is known beforehand: [`connect`] looks at
/// it, and shows none of ours.
pub(crate) fn nameless() -> io::Result<Arc<ClientConfig>> {
    let config = ClientConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .map_err(io::Error::other)?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(AnyDevice))
        .with_no_client_auth();
    Ok(Arc::new(config))
}

fn provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::aws_lc_rs::default_provider())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02X}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    let text = text.trim().as_bytes();
    if !text.len().is_multiple_of(2) {
        return None;
    }
    text.chunks(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok())
        .collect()
}

pub(crate) fn fingerprint(certificate: &[u8]) -> String {
    hex(&Sha256::digest(certificate))
}

/// Any certificate will do, as long as the other side has its key (the
/// signatures are checked): who it is, is told by the fingerprint.
#[derive(Debug)]
struct AnyDevice;

impl AnyDevice {
    fn schemes() -> Vec<SignatureScheme> {
        rustls::crypto::aws_lc_rs::default_provider()
            .signature_verification_algorithms
            .supported_schemes()
    }

    fn tls12(message: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        let provider = rustls::crypto::aws_lc_rs::default_provider();
        rustls::crypto::verify_tls12_signature(message, cert, dss, &provider.signature_verification_algorithms)
    }

    fn tls13(message: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        let provider = rustls::crypto::aws_lc_rs::default_provider();
        rustls::crypto::verify_tls13_signature(message, cert, dss, &provider.signature_verification_algorithms)
    }
}

impl rustls::client::danger::ServerCertVerifier for AnyDevice {
    fn verify_server_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        Ok(rustls::client::danger::ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        AnyDevice::tls12(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        AnyDevice::tls13(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        AnyDevice::schemes()
    }
}

impl rustls::server::danger::ClientCertVerifier for AnyDevice {
    /// Older apps show none. With one, what they say they are must match it.
    fn client_auth_mandatory(&self) -> bool {
        false
    }

    fn root_hint_subjects(&self) -> &[rustls::DistinguishedName] {
        &[]
    }

    fn verify_client_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: UnixTime,
    ) -> Result<rustls::server::danger::ClientCertVerified, rustls::Error> {
        Ok(rustls::server::danger::ClientCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        AnyDevice::tls12(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        AnyDevice::tls13(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        AnyDevice::schemes()
    }
}

/// A device that can take files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Peer {
    pub name: String,
    /// «iPhone», «Windows»…
    pub model: String,
    pub address: SocketAddr,
    pub fingerprint: String,
}

/// LSD-03: the places of `peers` whose name, model or address has every
/// word of `text`.
pub fn matching(peers: &[Peer], text: &str) -> Vec<usize> {
    let words: Vec<String> = text.split_whitespace().map(str::to_lowercase).collect();
    let has = |p: &Peer| {
        let all = format!("{} {} {}", p.name, p.model, p.address.ip()).to_lowercase();
        words.iter().all(|w| all.contains(w.as_str()))
    };
    (0..peers.len()).filter(|&i| has(&peers[i])).collect()
}

/// Text of a stranger's to be shown: one line, not too long, and nothing
/// that turns the writing around (a name could seem to end otherwise).
pub(crate) fn clean(text: &str, most: usize) -> String {
    let turns =
        |c: char| matches!(c, '\u{200e}' | '\u{200f}' | '\u{061c}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{2028}' | '\u{2029}' | '\u{feff}');
    let mut out: String = text.chars().filter(|c| !c.is_control() && !turns(*c)).take(most).collect();
    out.truncate(out.trim_end().len());
    out.trim_start().to_string()
}

/// A name of a stranger's file as it is shown: also without what takes no
/// room, or a lot of it, and hides how the name ends.
fn to_show(name: &str) -> String {
    let nothing =
        |c: char| matches!(c, '\u{ad}' | '\u{115f}' | '\u{1160}' | '\u{180e}' | '\u{200b}'..='\u{200d}' | '\u{2060}'..='\u{2064}' | '\u{3164}' | '\u{ffa0}');
    let name: String = name.chars().filter(|c| !nothing(*c)).collect();
    name.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The name shown to the others: the one of the settings, or the computer's.
pub fn own_name(chosen: &str) -> String {
    let name = clean(chosen, 40);
    if !name.is_empty() {
        return name;
    }
    let host = crate::remote::host_name();
    if host.is_empty() {
        "Lana".to_string()
    } else {
        clean(&host, 40)
    }
}

/// What this computer says of itself.
fn about(identity: &Identity, name: &str, port: u16) -> Value {
    let model = match std::env::consts::OS {
        "linux" => "Linux",
        "macos" => "macOS",
        "windows" => "Windows",
        other => other,
    };
    json!({
        "alias": name,
        "version": VERSION,
        "deviceModel": model,
        "deviceType": "desktop",
        "fingerprint": identity.fingerprint,
        "port": port,
        "protocol": "https",
        "download": false,
    })
}

/// A device by what it says of itself.
fn read_peer(info: &Value, address: SocketAddr, fingerprint: String) -> Option<Peer> {
    let text = |key: &str| info.get(key).and_then(Value::as_str).map(|t| clean(t, 60)).unwrap_or_default();
    let name = text("alias");
    Some(Peer {
        name: if name.is_empty() { return None } else { name },
        model: text("deviceModel"),
        address,
        fingerprint,
    })
}

/// A connection that never waits without looking whether it has to stop,
/// nor for ever.
pub(crate) struct Wire {
    stream: TcpStream,
    stop: Vec<Arc<AtomicBool>>,
    /// All that is being done has to be done by then.
    until: Option<Instant>,
    /// The longest with nothing coming or going.
    patience: Duration,
    /// Does not wait: a read with nothing there says so.
    polling: bool,
}

impl Wire {
    fn new(stream: TcpStream, stop: Vec<Arc<AtomicBool>>) -> io::Result<Wire> {
        stream.set_nonblocking(false)?;
        stream.set_nodelay(true)?;
        stream.set_read_timeout(Some(SLICE))?;
        stream.set_write_timeout(Some(SLICE))?;
        Ok(Wire {
            stream,
            stop,
            until: None,
            patience: Duration::from_secs(60),
            polling: false,
        })
    }

    fn again(&self, since: Instant) -> io::Result<()> {
        if self.stop.iter().any(|s| s.load(Ordering::Relaxed)) {
            return Err(io::ErrorKind::ConnectionAborted.into());
        }
        if self.until.is_some_and(|t| Instant::now() >= t) || since.elapsed() > self.patience {
            return Err(io::ErrorKind::TimedOut.into());
        }
        Ok(())
    }
}

fn not_yet(e: &io::Error) -> bool {
    matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted)
}

impl Read for Wire {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let since = Instant::now();
        loop {
            self.again(since)?;
            match self.stream.read(buf) {
                Err(e) if not_yet(&e) => {
                    if self.polling {
                        return Err(io::ErrorKind::WouldBlock.into());
                    }
                }
                done => return done,
            }
        }
    }
}

impl Write for Wire {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let since = Instant::now();
        loop {
            self.again(since)?;
            match self.stream.write(buf) {
                Err(e) if not_yet(&e) => {}
                done => return done,
            }
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}

/// A device spoken to, already encrypted and with its fingerprint known.
pub(crate) struct Call {
    pub(crate) tls: StreamOwned<ClientConnection, Wire>,
    fingerprint: String,
    host: String,
}

/// Calls a device. With `expected`, one with another fingerprint is told
/// nothing: it is somebody else at the same address.
pub(crate) fn connect(config: &Arc<ClientConfig>, address: SocketAddr, expected: Option<&str>, within: Duration, stop: &[Arc<AtomicBool>]) -> io::Result<Call> {
    let stream = TcpStream::connect_timeout(&address, within)?;
    let mut wire = Wire::new(stream, stop.to_vec())?;
    wire.until = Some(Instant::now() + within.max(Duration::from_secs(3)));
    let mut conn = ClientConnection::new(config.clone(), ServerName::from(address.ip())).map_err(io::Error::other)?;
    while conn.is_handshaking() {
        conn.complete_io(&mut wire)?;
    }
    let theirs = conn.peer_certificates().and_then(|c| c.first()).map(|c| fingerprint(c));
    let theirs = theirs.ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "no certificate"))?;
    if expected.is_some_and(|e| !e.eq_ignore_ascii_case(&theirs)) {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "another device answered at that address"));
    }
    wire.until = None;
    Ok(Call {
        tls: StreamOwned::new(conn, wire),
        fingerprint: theirs,
        host: address.to_string(),
    })
}

impl Call {
    fn head(&mut self, method: &str, path: &str, kind: &str, length: u64) -> io::Result<()> {
        let head = format!(
            "{method} {API}{path} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\nContent-Type: {kind}\r\nContent-Length: {length}\r\n\r\n",
            self.host
        );
        self.tls.write_all(head.as_bytes())
    }

    /// The whole answer, which is always short.
    fn answer(&mut self) -> io::Result<(u16, Vec<u8>)> {
        self.tls.flush()?;
        let (status, body) = http::read_answer(&mut self.tls)?;
        Ok((status, body.whole(4 << 20)?))
    }

    fn ask(&mut self, method: &str, path: &str, body: Option<&Value>) -> io::Result<(u16, Vec<u8>)> {
        let body = body.map(Value::to_string).unwrap_or_default();
        self.head(method, path, "application/json", body.len() as u64)?;
        self.tls.write_all(body.as_bytes())?;
        self.answer()
    }
}

/// Whether an address is of a network at home or Tailscale's: what comes by
/// UDP may name any, and none of the internet's is called because of it.
fn near(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(ip) => ip.is_private() || ip.is_link_local() || ip.is_loopback() || crate::share::of_tailscale(ip),
        IpAddr::V6(_) => false,
    }
}

#[cfg(all(test, unix))]
#[path = "localsend_tests.rs"]
mod tests;
