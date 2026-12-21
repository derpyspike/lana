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
    /// For one off line: how long ago it was last seen, in hours.
    pub seen_hours: Option<u64>,
}

/// «4033h15m0s» (Go's way of writing a duration) in whole hours.
fn hours(text: &str) -> Option<u64> {
    let mut total = 0f64;
    let mut number = String::new();
    let mut any = false;
    for ch in text.chars() {
        if ch.is_ascii_digit() || ch == '.' {
            number.push(ch);
            continue;
        }
        let n: f64 = number.parse().ok()?;
        number.clear();
        total += match ch {
            'h' => n,
            'm' => n / 60.0,
            's' => n / 3600.0,
            _ => return None,
        };
        any = true;
    }
    (any && number.is_empty()).then_some(total as u64)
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
            let status = parts.map(str::trim).find(|p| p.starts_with("offline"));
            let seen_hours = status
                .and_then(|s| s.split("last seen ").nth(1))
                .and_then(|s| hours(s.trim_end_matches(" ago").trim()));
            Some(Device {
                name: name.to_string(),
                address: address.to_string(),
                online: status.is_none(),
                seen_hours,
            })
        })
        .collect();
    out.sort_by(|a, b| b.online.cmp(&a.online).then_with(|| a.name.cmp(&b.name)));
    out
}

/// The devices `text` finds, as places in `devices`: every word of it in
/// the name or the address, case aside; those whose name begins with the
/// first word go first. With `online_only`, the others are left out.
pub fn matching(devices: &[Device], text: &str, online_only: bool) -> Vec<usize> {
    let words: Vec<String> = text.split_whitespace().map(str::to_lowercase).collect();
    let mut found: Vec<(bool, usize)> = devices
        .iter()
        .enumerate()
        .filter(|(_, d)| d.online || !online_only)
        .filter(|(_, d)| {
            let (name, address) = (d.name.to_lowercase(), d.address.to_lowercase());
            words.iter().all(|w| name.contains(w.as_str()) || address.contains(w.as_str()))
        })
        .map(|(i, d)| {
            let starts = words.first().is_some_and(|w| d.name.to_lowercase().starts_with(w.as_str()));
            (!starts, i)
        })
        .collect();
    found.sort();
    found.into_iter().map(|(_, i)| i).collect()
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

/// Where what is sent here goes: Taildrop in the user's Downloads (in the
/// home's «Downloads» where the system names none, as the sidebar does).
pub fn inbox() -> Option<PathBuf> {
    let downloads = dirs::download_dir().or_else(|| dirs::home_dir().map(|h| h.join("Downloads")))?;
    Some(inbox_folder(&downloads))
}

/// `tailscale file get` that waits until something has come and takes it
/// into `folder`, a number added to a name already there. Without
/// `--loop`: it ends after each time, so the window sees what came by
/// the folder (Tailscale does not say), and one left running by a window
/// that died takes one lot and ends too.
pub fn receive(folder: &Path) -> Vec<OsString> {
    let mut argv: Vec<OsString> = ["tailscale", "file", "get", "--wait", "--conflict=rename"].map(OsString::from).to_vec();
    argv.push(folder.as_os_str().to_owned());
    argv
}

/// The names in `folder` now (none if it cannot be read).
pub fn names_in(folder: &Path) -> std::collections::BTreeSet<OsString> {
    std::fs::read_dir(folder)
        .map(|d| d.flatten().map(|e| e.file_name()).collect())
        .unwrap_or_default()
}

/// What is in `after` and was not in `before`, by name.
pub fn arrived(before: &std::collections::BTreeSet<OsString>, after: &std::collections::BTreeSet<OsString>) -> Vec<OsString> {
    after.difference(before).cloned().collect()
}

/// What `tailscale` said on failing, in one line: its last line that says
/// anything.
pub fn reason(stderr: &str) -> String {
    stderr.lines().rev().map(str::trim).find(|l| !l.is_empty()).unwrap_or("").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn taildrop_s_inbox() {
        let argv = receive(Path::new("/home/j/Downloads/Taildrop"));
        assert_eq!(argv, ["tailscale", "file", "get", "--wait", "--conflict=rename", "/home/j/Downloads/Taildrop"]);
        let set = |names: &[&str]| names.iter().map(OsString::from).collect::<std::collections::BTreeSet<_>>();
        let came = arrived(&set(&["a.txt", "b.txt"]), &set(&["a.txt", "b.txt", "foto.jpg", "a (1).txt"]));
        assert_eq!(came, ["a (1).txt", "foto.jpg"]);
        assert!(arrived(&set(&["a.txt"]), &set(&[])).is_empty());
        assert!(names_in(Path::new("/no/such/folder")).is_empty());
    }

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
        assert_eq!((d[0].seen_hours, d[3].seen_hours), (None, Some(4033)));
        assert_eq!(hours("1h30m0s"), Some(1));
        assert_eq!(hours("59m59.5s"), Some(0));
        assert_eq!(hours("26h0m0s"), Some(26));
        assert_eq!(hours("soon"), None);
        assert_eq!(hours("5"), None);
        assert!(read_targets("").is_empty());
        assert!(read_targets("not a device\n").is_empty());
    }

    #[test]
    fn taildrop_s_search() {
        let d = read_targets(TARGETS); // applejack articuno bidoof aquana(off)
        let names = |found: Vec<usize>| found.into_iter().map(|i| d[i].name.clone()).collect::<Vec<_>>();
        assert_eq!(names(matching(&d, "", true)), ["applejack", "articuno", "bidoof"]);
        assert_eq!(names(matching(&d, "", false)), ["applejack", "articuno", "bidoof", "aquana"]);
        // In the name, those beginning with it first; the address counts too.
        assert_eq!(names(matching(&d, "ck", true)), ["applejack"]);
        assert_eq!(names(matching(&d, "a", false)), ["applejack", "articuno", "aquana"], "bidoof has no «a»");
        assert_eq!(names(matching(&d, "100.72", true)), ["articuno"]);
        assert_eq!(names(matching(&d, "AQU", true)), Vec::<String>::new());
        assert_eq!(names(matching(&d, "AQU", false)), ["aquana"]);
        // Every word must be there.
        assert_eq!(names(matching(&d, "a 101", false)), ["applejack"]);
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
        // `receive` itself: in `taildrop_s_inbox`.
        assert_eq!(reason("\nprogress\nfailed: device offline\n\n"), "failed: device offline");
    }
}
