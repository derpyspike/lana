//! «Abrir en el escritorio» (APP-30, APP-31): Hyprland's other workspaces,
//! read from what `hyprctl -j` answers, and the command that starts a
//! program on one of them without going there. The same on niri, from what
//! `niri msg --json` answers: niri cannot start a program elsewhere, so the
//! program is started here and its first window is sent away as it opens,
//! the focus staying here. Only texts are made here; the window runs them.

use crate::apps::Launch;
use std::ffi::OsString;
use std::time::Duration;

/// APP-30: the workspaces one can send a file to.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Workspaces {
    /// Number and how many windows, by number; not the current one, nor
    /// the special ones (id ≤ 0).
    pub others: Vec<(i64, i64)>,
    /// The lowest number nothing is on.
    pub new: i64,
}

/// The whole number that follows `"key":` at the top of the object `json`
/// begins with (nested objects and lists are skipped).
fn number(json: &str, key: &str) -> Option<i64> {
    let value = value(json, key)?;
    let end = value.find(|c: char| !(c.is_ascii_digit() || c == '-')).unwrap_or(value.len());
    value[..end].parse().ok()
}

/// The text that follows `"key":` there, if it is a text (no escapes kept).
fn text(json: &str, key: &str) -> Option<String> {
    let rest = value(json, key)?.strip_prefix('"')?;
    let (mut out, mut escaped) = (String::new(), false);
    for ch in rest.chars() {
        match ch {
            _ if escaped => {
                out.push(ch);
                escaped = false;
            }
            '\\' => escaped = true,
            '"' => return Some(out),
            _ => out.push(ch),
        }
    }
    None
}

/// Whether `true` follows `"key":` there.
fn flag(json: &str, key: &str) -> bool {
    value(json, key).is_some_and(|v| v.starts_with("true"))
}

/// What follows `"key":` at the top of the object `json` begins with, to
/// the end of `json`.
fn value<'a>(json: &'a str, key: &str) -> Option<&'a str> {
    let (mut depth, mut in_text, mut escaped) = (0i32, false, false);
    let bytes = json.as_bytes();
    let wanted = format!("\"{key}\"");
    let mut i = 0;
    while i < bytes.len() {
        let ch = bytes[i];
        if in_text {
            match ch {
                _ if escaped => escaped = false,
                b'\\' => escaped = true,
                b'"' => in_text = false,
                _ => {}
            }
        } else {
            match ch {
                b'"' if depth == 1 && json[i..].starts_with(&wanted) => {
                    let rest = json[i + wanted.len()..].trim_start();
                    if let Some(value) = rest.strip_prefix(':') {
                        return Some(value.trim_start());
                    }
                    in_text = true;
                }
                b'"' => in_text = true,
                b'{' | b'[' => depth += 1,
                b'}' | b']' => {
                    depth -= 1;
                    if depth == 0 {
                        return None;
                    }
                }
                _ => {}
            }
        }
        i += 1;
    }
    None
}

/// The objects of a JSON list, each as its own text.
fn objects(json: &str) -> Vec<&str> {
    let (mut depth, mut in_text, mut escaped, mut start) = (0i32, false, false, 0);
    let mut out = Vec::new();
    for (i, ch) in json.bytes().enumerate() {
        if in_text {
            match ch {
                _ if escaped => escaped = false,
                b'\\' => escaped = true,
                b'"' => in_text = false,
                _ => {}
            }
            continue;
        }
        match ch {
            b'"' => in_text = true,
            b'{' => {
                depth += 1;
                if depth == 1 {
                    start = i;
                }
            }
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    out.push(&json[start..=i]);
                }
            }
            _ => {}
        }
    }
    out
}

/// APP-30: from `hyprctl -j activeworkspace` and `hyprctl -j workspaces`.
pub fn read(active: &str, all: &str) -> Workspaces {
    let active = objects(active).first().and_then(|o| number(o, "id")).unwrap_or(0);
    let mut others: Vec<(i64, i64)> = objects(all)
        .into_iter()
        .filter_map(|o| Some((number(o, "id")?, number(o, "windows").unwrap_or(0))))
        .filter(|(id, _)| *id > 0)
        .collect();
    others.sort();
    others.dedup_by_key(|w| w.0);
    let mut new = 1;
    while new == active || others.iter().any(|w| w.0 == new) {
        new += 1;
    }
    others.retain(|w| w.0 != active);
    Workspaces { others, new }
}

/// APP-30 on niri: from `niri msg --json workspaces` and `niri msg --json
/// windows`. The workspaces of the screen that has the focus, by their
/// number there (`idx`, what niri's actions take); the new one is the empty
/// one niri always keeps at the end.
pub fn read_niri(workspaces: &str, windows: &str) -> Workspaces {
    let windows: Vec<i64> = objects(windows).into_iter().filter_map(|o| number(o, "workspace_id")).collect();
    let all: Vec<(i64, i64, Option<String>, bool)> = objects(workspaces)
        .into_iter()
        .filter_map(|o| Some((number(o, "id")?, number(o, "idx")?, text(o, "output"), flag(o, "is_focused"))))
        .collect();
    let Some(here) = all.iter().find(|w| w.3).cloned() else {
        return Workspaces { others: vec![], new: 1 };
    };
    let count = |id: i64| windows.iter().filter(|w| **w == id).count() as i64;
    let mut screen: Vec<(i64, i64)> = all.iter().filter(|w| w.2 == here.2).map(|w| (w.1, count(w.0))).collect();
    screen.sort();
    let new = match screen.last() {
        Some(&(idx, 0)) if idx != here.1 => idx,
        Some(&(idx, _)) => idx + 1,
        None => 1,
    };
    let others = screen.into_iter().filter(|w| w.0 != here.1 && w.0 != new).collect();
    Workspaces { others, new }
}

/// The ids of the windows in `niri msg --json windows`.
pub fn niri_window_ids(windows: &str) -> Vec<i64> {
    objects(windows).into_iter().filter_map(|o| number(o, "id")).collect()
}

/// The first window of `windows` that was not there `before`, and whether
/// it is the program's own: of process `child` or one it started (`parent`
/// gives a process's parent). Those of the program win over others.
pub fn niri_new_window(before: &[i64], windows: &str, child: u32, parent: impl Fn(u32) -> Option<u32>) -> Option<(i64, bool)> {
    let ours = |mut pid: u32| {
        for _ in 0..32 {
            if pid == child {
                return true;
            }
            match parent(pid) {
                Some(p) if p > 1 && p != pid => pid = p,
                _ => return false,
            }
        }
        false
    };
    let new: Vec<(i64, bool)> = objects(windows)
        .into_iter()
        .filter_map(|o| Some((number(o, "id")?, number(o, "pid"))))
        .filter(|(id, _)| !before.contains(id))
        .map(|(id, pid)| (id, pid.and_then(|p| u32::try_from(p).ok()).is_some_and(ours)))
        .collect();
    new.iter().find(|w| w.1).or(new.first()).copied()
}

/// APP-31 on niri: sends window `window` to workspace `idx`, the focus
/// staying where it is.
pub fn niri_move(window: i64, idx: i64) -> Vec<OsString> {
    [
        "niri",
        "msg",
        "action",
        "move-window-to-workspace",
        "--window-id",
        &window.to_string(),
        "--focus",
        "false",
        &idx.to_string(),
    ]
    .map(OsString::from)
    .to_vec()
}

/// A process's parent, from `/proc` (Linux; elsewhere none).
pub fn parent_pid(pid: u32) -> Option<u32> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // `pid (name) state ppid …`: the name may hold spaces and brackets.
    stat.rsplit_once(')')?.1.split_whitespace().nth(1)?.parse().ok()
}

/// `niri msg --json <what>`, or nothing; 1 s at most.
pub fn niri_json(what: &str) -> String {
    let cmd = luna_core::proc::Cmd::new("niri").args(["msg", "--json", what]);
    luna_core::proc::run(&cmd, None, Some(Duration::from_secs(1)), None)
        .map(|out| out.stdout_text())
        .unwrap_or_default()
}

/// APP-31 on niri: starts `launch` here and, as its window opens, sends it
/// to workspace `idx`, the focus staying here. A window of the program (or
/// of a process it started) is sent at once; another program's new window
/// only if none of the program's has come 1.5 s after it (a program that
/// hands the file to one of its own already open). 10 s at most. Without an
/// answer from niri before starting, it only starts: no window is touched.
pub fn niri_open_on(launch: &Launch, idx: i64) {
    let listing = niri_json("windows");
    let known = listing.trim_start().starts_with('[');
    let before = niri_window_ids(&listing);
    let Ok(child) = crate::apps::spawn_pid(launch) else { return };
    if !known {
        return;
    }
    let send = |window: i64| {
        let argv = niri_move(window, idx);
        let cmd = luna_core::proc::Cmd::new(&argv[0]).args(&argv[1..]);
        let _ = luna_core::proc::run(&cmd, None, Some(Duration::from_secs(1)), None);
    };
    let start = std::time::Instant::now();
    let mut stranger: Option<(i64, std::time::Instant)> = None;
    while start.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(100));
        match niri_new_window(&before, &niri_json("windows"), child, parent_pid) {
            Some((window, true)) => return send(window),
            Some((window, false)) => {
                let (window, seen) = *stranger.get_or_insert((window, std::time::Instant::now()));
                if seen.elapsed() >= Duration::from_millis(1500) {
                    return send(window);
                }
            }
            None => {}
        }
    }
}

/// APP-31: the program and its arguments as one line: every argument in
/// single quotes (`'` → `'\''`), the program as it is.
pub fn line(launch: &Launch) -> String {
    let mut words = Vec::new();
    for (i, arg) in launch.argv.iter().enumerate() {
        let arg = arg.to_string_lossy();
        words.push(if i == 0 {
            arg.into_owned()
        } else {
            format!("'{}'", arg.replace('\'', "'\\''"))
        });
    }
    words.join(" ")
}

/// APP-31: `hyprctl`'s arguments to start `launch` on `workspace` and stay
/// here: first the one of Hyprland 0.56+ (Lua), which answers `ok`, then
/// the one of before for when it does not.
pub fn commands(launch: &Launch, workspace: i64) -> (Vec<OsString>, Vec<OsString>) {
    let line = line(launch);
    let lua = line.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n");
    let first = format!("hl.dsp.exec_cmd(\"{lua}\", {{ workspace = \"{workspace} silent\" }})");
    let second = format!("[workspace {workspace} silent] {line}");
    (
        vec!["hyprctl".into(), "dispatch".into(), first.into()],
        vec!["hyprctl".into(), "dispatch".into(), "exec".into(), second.into()],
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    const ACTIVE: &str = r#"{
    "id": 2,
    "name": "2",
    "monitor": "eDP-1",
    "windows": 3,
    "lastwindowtitle": "a \"quoted\" { title"
}"#;

    const ALL: &str = r#"[{
    "id": 3,
    "name": "3",
    "windows": 1,
    "lastwindowtitle": "id\": 99"
},{
    "id": -98,
    "name": "special:scratch",
    "windows": 1
},{
    "id": 1,
    "name": "1",
    "windows": 4,
    "extra": { "id": 77 }
},{
    "id": 2,
    "name": "2",
    "windows": 3
}]"#;

    #[test]
    fn app_30_the_other_workspaces_and_the_new_one() {
        let w = read(ACTIVE, ALL);
        assert_eq!(w.others, [(1, 4), (3, 1)]);
        assert_eq!(w.new, 4);
        // Nothing answered (no Hyprland): only a new one, the first.
        assert_eq!(read("", ""), Workspaces { others: vec![], new: 1 });
        // A gap is the new one; the current one is not.
        let w = read(r#"{"id": 1}"#, r#"[{"id": 1, "windows": 2}, {"id": 3, "windows": 0}]"#);
        assert_eq!((w.others, w.new), (vec![(3, 0)], 2));
    }

    /// What niri 26.04 answers, cut short: two screens; on eDP-1 the
    /// focused workspace is 2, and 4 is the empty one at the end.
    const NIRI_WORKSPACES: &str = r#"[{"id":13,"idx":4,"name":null,"output":"eDP-1","is_urgent":false,"is_active":false,"is_focused":false,"active_window_id":null},
{"id":8,"idx":2,"name":null,"output":"eDP-1","is_active":true,"is_focused":true,"active_window_id":90},
{"id":3,"idx":1,"name":"web","output":"eDP-1","is_active":false,"is_focused":false,"active_window_id":9},
{"id":9,"idx":3,"name":null,"output":"eDP-1","is_active":false,"is_focused":false,"active_window_id":94},
{"id":20,"idx":1,"name":null,"output":"HDMI-A-1","is_active":true,"is_focused":false,"active_window_id":7}]"#;
    const NIRI_WINDOWS: &str = r#"[{"id":90,"title":"a \"b\" {","app_id":"kitty","pid":100,"workspace_id":8,"layout":{"pos_in_scrolling_layout":[1,1]}},
{"id":9,"title":"x","app_id":"firefox","pid":200,"workspace_id":3},
{"id":10,"title":"y","app_id":"firefox","pid":200,"workspace_id":3},
{"id":94,"title":"z","app_id":"kitty","pid":300,"workspace_id":9},
{"id":7,"title":"w","app_id":"mpv","pid":400,"workspace_id":20},
{"id":5,"title":"floating, nowhere","app_id":"x","pid":500,"workspace_id":null}]"#;

    #[test]
    fn app_30_niri_s_workspaces() {
        let w = read_niri(NIRI_WORKSPACES, NIRI_WINDOWS);
        assert_eq!(w.others, [(1, 2), (3, 1)], "this screen's, not the one we are on");
        assert_eq!(w.new, 4, "the empty one at the end");
        // No empty one at the end: the next number.
        let full = NIRI_WORKSPACES.replace(r#""id":13,"idx":4"#, r#""id":9,"idx":4"#);
        assert_eq!(read_niri(&full, NIRI_WINDOWS).new, 5);
        let only = r#"[{"id":1,"idx":1,"output":"eDP-1","is_focused":true}]"#;
        assert_eq!(read_niri(only, "[]"), Workspaces { others: vec![], new: 2 });
        assert_eq!(read_niri("", ""), Workspaces { others: vec![], new: 1 });
        assert_eq!(text(r#"{"output":"a\"b"}"#, "output").as_deref(), Some("a\"b"));
    }

    #[test]
    fn app_31_niri_finds_the_program_s_window() {
        let before = niri_window_ids(NIRI_WINDOWS);
        assert_eq!(before, [90, 9, 10, 94, 7, 5]);
        let opened = NIRI_WINDOWS.replace("[{", r#"[{"id":31,"pid":900,"workspace_id":8},{"id":30,"pid":700,"workspace_id":8},{"#);
        // 700 was started by 600, our child; 900 is another program's.
        let parent = |pid: u32| match pid {
            700 => Some(600),
            600 => Some(1),
            _ => None,
        };
        assert_eq!(niri_new_window(&before, &opened, 600, parent), Some((30, true)));
        // None of ours (a program that hands the file to one already open):
        // the first new window, said so.
        assert_eq!(niri_new_window(&before, &opened, 555, parent), Some((31, false)));
        assert_eq!(niri_new_window(&before, NIRI_WINDOWS, 600, parent), None);
        assert_eq!(
            niri_move(30, 4),
            [
                "niri",
                "msg",
                "action",
                "move-window-to-workspace",
                "--window-id",
                "30",
                "--focus",
                "false",
                "4"
            ]
            .map(OsString::from)
        );
        // This very process's parent, from /proc.
        if cfg!(target_os = "linux") {
            assert_eq!(parent_pid(std::process::id()), Some(std::os::unix::process::parent_id()));
        }
    }

    /// Against a real niri, never the user's: only with `LANA_NIRI_TEST=1`
    /// and `--ignored`, inside a niri started for it. `foot` is started
    /// here and must end on the new workspace, the focus staying here.
    #[test]
    #[ignore]
    fn app_31_niri_for_real() {
        if std::env::var_os("LANA_NIRI_TEST").is_none() {
            eprintln!("not without LANA_NIRI_TEST=1, inside a niri of its own");
            return;
        }
        let ws = read_niri(&niri_json("workspaces"), &niri_json("windows"));
        let focused = || {
            objects(&niri_json("workspaces"))
                .into_iter()
                .find(|o| flag(o, "is_focused"))
                .and_then(|o| number(o, "idx"))
        };
        let here = focused();
        let launch = Launch {
            argv: vec!["foot".into()],
            dir: std::env::temp_dir(),
        };
        niri_open_on(&launch, ws.new);
        std::thread::sleep(Duration::from_millis(500));
        let windows = niri_json("windows");
        let workspaces = niri_json("workspaces");
        let id_of_idx = objects(&workspaces)
            .into_iter()
            .find(|o| number(o, "idx") == Some(ws.new))
            .and_then(|o| number(o, "id"));
        let foot = objects(&windows).into_iter().find(|o| text(o, "app_id").as_deref() == Some("foot"));
        eprintln!(
            "new idx {} (id {id_of_idx:?}); foot: {foot:?}; focused idx {:?} (was {here:?})",
            ws.new,
            focused()
        );
        assert_eq!(foot.and_then(|o| number(o, "workspace_id")), id_of_idx, "foot is on the new workspace");
        assert_eq!(focused(), here, "the focus stayed");
    }

    #[test]
    fn app_31_the_commands() {
        let launch = Launch {
            argv: vec!["uwsm-app".into(), "--".into(), "editor.desktop".into(), "/tmp/it's \"%2\".txt".into()],
            dir: PathBuf::from("/"),
        };
        assert_eq!(line(&launch), r#"uwsm-app '--' 'editor.desktop' '/tmp/it'\''s "%2".txt'"#);
        let (first, second) = commands(&launch, 5);
        assert_eq!(first[..2], ["hyprctl", "dispatch"].map(OsString::from));
        assert_eq!(
            first[2].to_string_lossy(),
            r#"hl.dsp.exec_cmd("uwsm-app '--' 'editor.desktop' '/tmp/it'\\''s \"%2\".txt'", { workspace = "5 silent" })"#
        );
        assert_eq!(second[2], OsString::from("exec"));
        assert_eq!(
            second[3].to_string_lossy(),
            r#"[workspace 5 silent] uwsm-app '--' 'editor.desktop' '/tmp/it'\''s "%2".txt'"#
        );
    }
}
