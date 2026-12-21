//! Tailscale's Taildrop: files sent to a device of the tailnet, and the
//! ones sent here taken out of Tailscale's inbox. All through the
//! `tailscale` command, as the user runs it; only texts are made here, the
//! window runs them.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// A device files can be sent to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub name: String,
    pub address: String,
    pub online: bool,
}

/// The devices of `tailscale file cp --targets`: one a line, «address
/// TAB name», and «TAB offline; last seen …» for those not on line. The
/// ones on line first, each group by name.
pub fn read_targets(text: &str) -> Vec<Device> {
    let mut out: Vec<Device> = text
        .lines()
        .filter_map(|line| {
            let mut parts = line.split('\t');
            let address = parts.next()?.trim();
            let name = parts.next()?.trim();
            if address.is_empty() || name.is_empty() {
                return None;
            }
            let online = !parts.any(|p| p.trim_start().starts_with("offline"));
            Some(Device {
                name: name.to_string(),
                address: address.to_string(),
                online,
            })
        })
        .collect();
    out.sort_by(|a, b| b.online.cmp(&a.online).then_with(|| a.name.cmp(&b.name)));
    out
}

/// `tailscale file cp` of `files` to `device`. The device by its address:
/// two machines may share a name.
pub fn send(files: &[PathBuf], device: &Device) -> Vec<OsString> {
    let mut argv: Vec<OsString> = ["tailscale", "file", "cp"].map(OsString::from).to_vec();
    argv.extend(files.iter().map(|f| f.as_os_str().to_owned()));
    argv.push(format!("{}:", device.address).into());
    argv
}

/// Taildrop's own folder in Downloads.
pub fn inbox_folder(downloads: &Path) -> PathBuf {
    downloads.join("Taildrop")
}

/// `tailscale file get` that waits for files and keeps taking them into
/// `folder`, a number added to a name already there.
pub fn receive(folder: &Path) -> Vec<OsString> {
    let mut argv: Vec<OsString> = ["tailscale", "file", "get", "--wait", "--loop", "--conflict=rename"]
        .map(OsString::from)
        .to_vec();
    argv.push(folder.as_os_str().to_owned());
    argv
}

/// What `tailscale` said on failing, in one line: its last line that says
/// anything.
pub fn reason(stderr: &str) -> String {
    stderr.lines().rev().map(str::trim).find(|l| !l.is_empty()).unwrap_or("").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As Tailscale 1.106 prints it.
    const TARGETS: &str = "100.101.30.120\tapplejack\n\
        100.111.30.47\taquana\toffline; last seen 4033h15m0s ago\n\
        100.72.66.8\tarticuno\n\
        \n\
        100.76.6.46\tbidoof\n";

    #[test]
    fn taildrop_s_devices() {
        let d = read_targets(TARGETS);
        let names: Vec<(&str, bool)> = d.iter().map(|d| (d.name.as_str(), d.online)).collect();
        assert_eq!(names, [("applejack", true), ("articuno", true), ("bidoof", true), ("aquana", false)]);
        assert_eq!(d[0].address, "100.101.30.120");
        assert!(read_targets("").is_empty());
        assert!(read_targets("not a device\n").is_empty());
    }

    #[test]
    fn taildrop_s_commands() {
        let d = &read_targets(TARGETS)[1];
        let files = [PathBuf::from("/x/a b.pdf"), PathBuf::from("/x/c")];
        assert_eq!(
            send(&files, d),
            ["tailscale", "file", "cp", "/x/a b.pdf", "/x/c", "100.72.66.8:"].map(OsString::from)
        );
        let inbox = inbox_folder(Path::new("/home/j/Downloads"));
        assert_eq!(inbox, Path::new("/home/j/Downloads/Taildrop"));
        assert_eq!(
            receive(&inbox),
            [
                "tailscale",
                "file",
                "get",
                "--wait",
                "--loop",
                "--conflict=rename",
                "/home/j/Downloads/Taildrop"
            ]
            .map(OsString::from)
        );
        assert_eq!(reason("\nprogress\nfailed: device offline\n\n"), "failed: device offline");
    }
}
