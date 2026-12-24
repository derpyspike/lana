//! Taildrive (TDV): the shared folders of the tailnet's devices, asked of
//! the WebDAV server Tailscale has on this computer.
//!
//! Not through GVFS: its FUSE folder says a file was written before it is,
//! and says so too when the server refuses it, so a move could take away
//! the only copy (seen on 2026-12-24 with gvfs 1.62). Here a file is there
//! only once the server has all of it: it goes up under a name of its own,
//! its size is asked, and then it gets the name it is to have, never
//! another's place.

use crate::admin::{rename_to_free, Local};
use luna_core::admin::{self as adm, Failure, Item, Ops, Type, Why};
use luna_core::jobs::Control;
use luna_core::proc::{self, Cmd};
use luna_core::taildrive::{self as core, Rights, Shared};
use std::io::{self, Read, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// Tailscale's own address, the same in every tailnet and system.
const SERVER: &str = "http://100.100.100.100:8080";
/// A listing is never this long.
const MOST_XML: u64 = 64 << 20;
/// Nothing at all for this long: the device went away.
const STALLED: Duration = Duration::from_secs(60);

type Answer = ureq::http::Response<ureq::Body>;

/// The operations on `taildrive:///…`; a path without that prefix is a
/// file of this computer, done as the plain user.
pub struct Drive {
    agent: ureq::Agent,
    server: String,
    control: Option<Arc<Control>>,
    local: Local,
}

fn said(why: Why, text: &str) -> Failure {
    Failure::new(why, text)
}

fn silent(e: ureq::Error) -> Failure {
    match e {
        ureq::Error::Timeout(ureq::Timeout::Connect) | ureq::Error::ConnectionFailed | ureq::Error::Io(_) => said(Why::Other, core::SILENT),
        ureq::Error::Timeout(_) => said(Why::Other, core::AWAY),
        _ => said(Why::Other, core::ODD),
    }
}

/// What a refusal of the server means.
fn refused(status: u16) -> Failure {
    match status {
        401 | 403 => said(Why::Other, core::REFUSED),
        404 | 409 | 410 => said(Why::NotFound, core::GONE),
        405 | 412 => said(Why::Exists, core::TAKEN),
        423 => said(Why::Other, core::LOCKED),
        502..=504 => said(Why::Other, core::AWAY),
        507 => said(Why::Other, core::FULL),
        n => Failure::new(Why::Other, format!("Taildrive: HTTP {n}")),
    }
}

fn fine(answer: Answer) -> Result<Answer, Failure> {
    let status = answer.status().as_u16();
    if (200..300).contains(&status) {
        Ok(answer)
    } else {
        Err(refused(status))
    }
}

fn length_of(answer: &Answer) -> Option<u64> {
    answer.headers().get("content-length")?.to_str().ok()?.parse().ok()
}

/// The names of `taildrive:///device/share/a`; `None` for one that is not
/// text, which an address cannot carry.
fn names(path: &Path) -> Result<Vec<String>, Failure> {
    let local = adm::local_part(path);
    let all: Option<Vec<String>> = local.components().skip(1).map(|c| c.as_os_str().to_str().map(str::to_string)).collect();
    all.ok_or_else(|| said(Why::NotFound, core::GONE))
}

/// A name nothing else has, in the folder of `path`.
fn part_beside(path: &Path) -> Result<PathBuf, Failure> {
    let mark = crate::http::secret(8).map_err(|e| Failure::of(&e))?;
    Ok(path.with_file_name(format!(".lana-{mark}.part")))
}

/// Counts what goes by, and stops when the job is cancelled.
struct Counted<'a> {
    from: &'a mut dyn Read,
    progress: &'a mut dyn FnMut(u64),
    control: Option<&'a Control>,
    count: u64,
}

impl Read for Counted<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.control.is_some_and(Control::cancelled) {
            return Err(io::ErrorKind::ConnectionAborted.into());
        }
        let n = self.from.read(buf)?;
        self.count += n as u64;
        (self.progress)(n as u64);
        Ok(n)
    }
}

impl Default for Drive {
    fn default() -> Drive {
        Drive::at(SERVER, None)
    }
}

impl Drive {
    /// For a job: cancelling it stops in the middle of a file.
    pub fn for_job(control: Arc<Control>) -> Drive {
        Drive::at(SERVER, Some(control))
    }

    /// Another server (the tests').
    pub fn at(server: &str, control: Option<Arc<Control>>) -> Drive {
        let agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .allow_non_standard_methods(true)
            .max_redirects(0)
            // It is this computer: never through a proxy of the user's.
            .proxy(None)
            .timeout_connect(Some(Duration::from_secs(5)))
            .timeout_recv_response(Some(Duration::from_secs(30)))
            .timeout_per_read(Some(STALLED))
            .timeout_per_write(Some(STALLED))
            .build();
        Drive {
            agent: agent.into(),
            server: server.to_string(),
            control,
            local: Local::default(),
        }
    }

    fn cancelled(&self) -> bool {
        self.control.as_ref().is_some_and(|c| c.cancelled())
    }

    /// A failure, or that it was cancelled if it was.
    fn or_cancelled(&self, f: Failure) -> Failure {
        if self.cancelled() {
            said(Why::Cancelled, "")
        } else {
            f
        }
    }

    fn ask(&self, method: &str, address: &str, headers: &[(&str, &str)]) -> Result<Answer, Failure> {
        let mut request = ureq::http::Request::builder().method(method).uri(address);
        for (k, v) in headers {
            request = request.header(*k, *v);
        }
        let request = request.body(()).map_err(|_| said(Why::Other, core::ODD))?;
        self.agent.run(request).map_err(silent)
    }

    fn address(&self, names: &[String]) -> String {
        names.iter().fold(self.server.clone(), |a, n| a + "/" + &core::encode(n))
    }

    fn propfind(&self, asked: &[String], depth: &str) -> Result<(Option<Item>, Vec<Item>), Failure> {
        let mut address = self.address(asked);
        if asked.is_empty() {
            address.push('/');
        }
        let mut answer = fine(self.ask("PROPFIND", &address, &[("Depth", depth)])?)?;
        let xml = answer.body_mut().with_config().limit(MOST_XML).read_to_string().map_err(silent)?;
        core::read_listing(&xml, asked).ok_or_else(|| said(Why::Other, core::ODD))
    }

    /// The names with the tailnet's before, which is the only folder the
    /// server has at its root. Asked each time: the user can change tailnet.
    fn whole(&self, path: &Path) -> Result<Vec<String>, Failure> {
        let (_, tailnets) = self.propfind(&[], "1")?;
        let tailnet = tailnets.first().ok_or_else(|| said(Why::Other, core::SILENT))?;
        let mut all = vec![tailnet.name.to_string_lossy().into_owned()];
        all.extend(names(path)?);
        Ok(all)
    }

    fn at_path(&self, path: &Path) -> Result<String, Failure> {
        Ok(self.address(&self.whole(path)?))
    }

    /// TDV-04: nothing is changed above the shares, nor the shares.
    fn changeable(&self, path: &Path) -> Result<(), Failure> {
        if adm::is_fixed(path) {
            Err(said(Why::Other, core::FIXED))
        } else {
            Ok(())
        }
    }

    /// `from` moved to `to`, never over another.
    fn put_name(&self, from: &str, to: &str) -> Result<(), Failure> {
        fine(self.ask("MOVE", from, &[("Destination", to), ("Overwrite", "F")])?).map(drop)
    }

    /// TDV-05: `size` bytes of `from` up to `to`.
    fn upload(&self, from: &mut dyn Read, size: u64, to: &Path, progress: &mut dyn FnMut(u64)) -> Result<(), Failure> {
        self.changeable(to)?;
        let (part, whole) = (self.at_path(&part_beside(to)?)?, self.at_path(to)?);
        let done = (|| {
            // `take`: one that grows meanwhile does not break the length told.
            let mut rest = from.take(size);
            let mut body = Counted {
                from: &mut rest,
                progress,
                control: self.control.as_deref(),
                count: 0,
            };
            // The device answers once it has written all of it.
            let request = self.agent.put(&part).config().timeout_recv_response(Some(STALLED * 2)).build();
            let answer = request.header("Content-Length", size.to_string()).send(ureq::SendBody::from_reader(&mut body));
            fine(answer.map_err(silent)?)?;
            // What the server has, not what was sent; `HEAD` is not taken
            // from Tailscale's memory of the listings.
            let there = length_of(&fine(self.ask("HEAD", &part, &[])?)?);
            if body.count != size || there != Some(size) {
                return Err(said(Why::Other, core::CUT_SHORT));
            }
            self.put_name(&part, &whole)
        })();
        done.map_err(|f| {
            let _ = self.ask("DELETE", &part, &[]);
            self.or_cancelled(f)
        })
    }

    /// The contents of a file, how long it is and when it was changed.
    fn open(&self, from: &Path) -> Result<(Answer, u64, i64), Failure> {
        let item = self.stat(from)?.ok_or_else(|| said(Why::NotFound, core::GONE))?;
        if item.kind != Type::File {
            return Err(said(Why::NotSupported, core::NOT_FILE));
        }
        let request = self.agent.get(self.at_path(from)?).header("Accept-Encoding", "identity");
        let answer = fine(request.call().map_err(silent)?)?;
        // The listing can be some seconds old; the answer is not.
        let size = length_of(&answer).unwrap_or(item.size);
        Ok((answer, size, item.mtime))
    }

    /// TDV-06: down to a file of this computer, whole or not at all.
    fn download(&self, from: &Path, to: &Path, progress: &mut dyn FnMut(u64)) -> Result<(), Failure> {
        let (mut answer, size, mtime) = self.open(from)?;
        let part = part_beside(to)?;
        let fail = |e: io::Error| Failure::of(&e);
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&part).map_err(fail)?;
        let done = (|| {
            let mut from = answer.body_mut().as_reader();
            let mut body = Counted {
                from: &mut from,
                progress,
                control: self.control.as_deref(),
                count: 0,
            };
            let mut buf = vec![0u8; 256 << 10];
            loop {
                let n = body.read(&mut buf).map_err(|_| said(Why::Other, core::CUT_SHORT))?;
                if n == 0 {
                    break;
                }
                file.write_all(&buf[..n]).map_err(fail)?;
            }
            if body.count != size {
                return Err(said(Why::Other, core::CUT_SHORT));
            }
            if let Ok(secs) = u64::try_from(mtime) {
                if secs > 0 {
                    let _ = file.set_modified(std::time::UNIX_EPOCH + Duration::from_secs(secs));
                }
            }
            file.sync_all().map_err(fail)?;
            rename_to_free(&part, to).map_err(fail)
        })();
        drop(file);
        done.map_err(|f| {
            let _ = std::fs::remove_file(&part);
            self.or_cancelled(f)
        })
    }
}

impl Ops for Drive {
    fn list(&self, dir: &Path) -> Result<Vec<Item>, Failure> {
        if !adm::is_drive(dir) {
            return self.local.list(dir);
        }
        Ok(self.propfind(&self.whole(dir)?, "1")?.1)
    }

    fn stat(&self, path: &Path) -> Result<Option<Item>, Failure> {
        if !adm::is_drive(path) {
            return self.local.stat(path);
        }
        match self.whole(path).and_then(|names| self.propfind(&names, "0")) {
            Ok((own, _)) => Ok(own),
            Err(f) if f.why == Why::NotFound => Ok(None),
            Err(f) => Err(f),
        }
    }

    fn remove(&self, path: &Path) -> Result<(), Failure> {
        if !adm::is_drive(path) {
            return self.local.remove(path);
        }
        self.changeable(path)?;
        fine(self.ask("DELETE", &self.at_path(path)?, &[])?).map(drop)
    }

    fn rename(&self, from: &Path, to: &Path) -> Result<(), Failure> {
        match (adm::is_drive(from), adm::is_drive(to)) {
            (false, false) => return self.local.rename(from, to),
            (true, true) => {}
            _ => return Err(said(Why::NotSupported, core::APART)),
        }
        self.changeable(from)?;
        self.changeable(to)?;
        let (from, to) = (self.whole(from)?, self.whole(to)?);
        if from[..3] != to[..3] {
            return Err(said(Why::NotSupported, core::APART)); // copied, then
        }
        self.put_name(&self.address(&from), &self.address(&to))
    }

    fn make_dir(&self, path: &Path) -> Result<(), Failure> {
        if !adm::is_drive(path) {
            return self.local.make_dir(path);
        }
        self.changeable(path)?;
        fine(self.ask("MKCOL", &self.at_path(path)?, &[])?).map(drop)
    }

    fn make_file(&self, path: &Path) -> Result<(), Failure> {
        if !adm::is_drive(path) {
            return self.local.make_file(path);
        }
        self.upload(&mut io::empty(), 0, path, &mut |_| {})
    }

    fn symlink(&self, target: &Path, at: &Path) -> Result<(), Failure> {
        if adm::is_drive(at) {
            Err(said(Why::NotSupported, core::NO_LINKS))
        } else {
            self.local.symlink(target, at)
        }
    }

    fn copy_file(&self, from: &Path, to: &Path, progress: &mut dyn FnMut(u64)) -> Result<(), Failure> {
        match (adm::is_drive(from), adm::is_drive(to)) {
            (false, false) => self.local.copy_file(from, to, progress),
            (true, false) => self.download(from, to, progress),
            (true, true) => {
                let (mut answer, size, _) = self.open(from)?;
                self.upload(&mut answer.body_mut().as_reader(), size, to, progress)
            }
            (false, true) => {
                let fail = |e: io::Error| Failure::of(&e);
                // A pipe would wait for ever, a device would read for ever.
                if !std::fs::symlink_metadata(from).map_err(fail)?.is_file() {
                    return Err(said(Why::NotSupported, core::NOT_FILE));
                }
                let mut file = std::fs::File::open(from).map_err(fail)?;
                let size = file.metadata().map_err(fail)?.len();
                self.upload(&mut file, size, to, progress)
            }
        }
    }

    /// WebDAV has no dates or permissions to give.
    fn finish(&self, path: &Path, mode: u32, mtime: i64) -> Result<(), Failure> {
        if adm::is_drive(path) {
            Ok(())
        } else {
            self.local.finish(path, mode, mtime)
        }
    }

    fn give(&self, _path: &Path) -> Result<(), Failure> {
        Ok(())
    }
}

// ---- the `tailscale` command ----

const LIMIT: Duration = Duration::from_secs(10);

fn tailscale<const N: usize>(args: [&std::ffi::OsStr; N]) -> Result<String, String> {
    let mut cmd = Cmd::new("tailscale");
    for a in args {
        cmd = cmd.arg(a);
    }
    match proc::run(&cmd, None, Some(LIMIT), None) {
        Ok(out) if out.ok() => Ok(out.stdout_text()),
        Ok(out) => Err(crate::tailscale::reason(&out.stderr_text())),
        Err(_) => Err("tailscale".to_string()),
    }
}

/// TDV-01, TDV-12: what this device may do and what it shares. Waits for
/// `tailscale`: from a thread.
pub fn look() -> (Rights, Vec<Shared>) {
    let rights = tailscale(["status".as_ref(), "--json".as_ref(), "--peers=false".as_ref()]).map_or(Rights::default(), |t| core::read_rights(&t));
    let shares = if rights.share {
        tailscale(["drive".as_ref(), "list".as_ref()]).map_or(Vec::new(), |t| core::read_shares(&t))
    } else {
        Vec::new()
    };
    (rights, shares)
}

/// TDV-10: shares `folder`, and looks whether it is so.
pub fn share(name: &str, folder: &Path) -> Result<(), String> {
    tailscale(["drive".as_ref(), "share".as_ref(), name.as_ref(), folder.as_os_str()])?;
    let shared = tailscale(["drive".as_ref(), "list".as_ref()])?;
    if core::read_shares(&shared).iter().any(|s| s.name == name && s.path == folder) {
        Ok(())
    } else {
        Err("drive list".to_string())
    }
}

/// TDV-12: stops sharing `name`, and looks whether it is so.
pub fn unshare(name: &str) -> Result<(), String> {
    tailscale(["drive".as_ref(), "unshare".as_ref(), name.as_ref()])?;
    let shared = tailscale(["drive".as_ref(), "list".as_ref()])?;
    if core::read_shares(&shared).iter().any(|s| s.name == name) {
        Err("drive list".to_string())
    } else {
        Ok(())
    }
}

#[cfg(test)]
#[path = "taildrive_tests.rs"]
mod tests;
