//! USE-01 to 06: what takes up the space below a folder, and the rectangles
//! to draw it in.
//!
//! It stays on the disk it started on, as `du -x`: what hangs from another
//! one (or from another btrfs subvolume) is told, not entered. What cannot
//! be read is told too: a total that leaves things out has to say so.

use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// USE-02: of each folder the biggest files are kept by name; the others
/// are one node. A home can have millions.
const FILES_KEPT: usize = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    Folder,
    File,
    /// So many smaller files together.
    Rest,
    /// Another disk is mounted here.
    Other,
    /// A folder that could not be read.
    Unread,
}

#[derive(Clone, Debug)]
pub struct Node {
    pub name: OsString,
    parent: usize,
    /// The biggest first (see [`Usage::sort`]).
    pub children: Vec<usize>,
    pub what: What,
    /// Bytes taken on the disk, and bytes the files say they have.
    pub disk: u64,
    pub bytes: u64,
    pub files: u64,
}

impl Node {
    pub fn size(&self, apparent: bool) -> u64 {
        if apparent {
            self.bytes
        } else {
            self.disk
        }
    }
}

/// The tree. The folder asked about is node 0; a parent always comes
/// before its children.
#[derive(Clone, Debug)]
pub struct Usage {
    pub root: PathBuf,
    pub nodes: Vec<Node>,
    pub unread: u64,
    pub others: u64,
}

/// How far it has got; `cancel` stops it.
#[derive(Default)]
pub struct Watch {
    pub cancel: AtomicBool,
    pub files: AtomicU64,
    pub disk: AtomicU64,
}

/// Disk, bytes, device, and which file it is when it has several names.
#[cfg(unix)]
fn facts(m: &fs::Metadata) -> (u64, u64, u64, Option<u64>) {
    use std::os::unix::fs::MetadataExt;
    (m.blocks() * 512, m.len(), m.dev(), (m.nlink() > 1 && !m.is_dir()).then(|| m.ino()))
}

#[cfg(not(unix))]
fn facts(m: &fs::Metadata) -> (u64, u64, u64, Option<u64>) {
    (m.len(), m.len(), 0, None)
}

/// USE-01. `None` if it was stopped or `root` cannot be looked at. Links are
/// not followed; a file with several names counts once. Give it a thread.
pub fn measure(root: &Path, watch: &Watch) -> Option<Usage> {
    let (_, _, disk_of, _) = facts(&fs::metadata(root).ok()?);
    let node = |name: OsString, parent, what, disk, bytes, files| Node {
        name,
        parent,
        children: Vec::new(),
        what,
        disk,
        bytes,
        files,
    };
    let mut u = Usage {
        root: root.to_owned(),
        nodes: vec![node(root.as_os_str().to_owned(), 0, What::Folder, 0, 0, 0)],
        unread: 0,
        others: 0,
    };
    let mut seen: HashSet<u64> = HashSet::new();
    let mut todo = vec![(0usize, root.to_owned())];
    while let Some((at, dir)) = todo.pop() {
        let Ok(items) = fs::read_dir(&dir) else {
            u.nodes[at].what = What::Unread;
            u.unread += 1;
            continue;
        };
        let mut files: Vec<(OsString, u64, u64)> = Vec::new();
        for item in items.flatten() {
            if watch.cancel.load(Ordering::Relaxed) {
                return None;
            }
            let Ok(meta) = item.metadata() else { continue };
            let (disk, bytes, dev, several) = facts(&meta);
            if !meta.is_dir() {
                if several.is_some_and(|ino| !seen.insert(ino)) {
                    continue;
                }
                watch.files.fetch_add(1, Ordering::Relaxed);
                watch.disk.fetch_add(disk, Ordering::Relaxed);
                files.push((item.file_name(), disk, bytes));
                continue;
            }
            let i = u.nodes.len();
            if dev == disk_of {
                // A folder's own blocks are its; its length says nothing.
                u.nodes.push(node(item.file_name(), at, What::Folder, disk, 0, 0));
                todo.push((i, item.path()));
            } else {
                u.nodes.push(node(item.file_name(), at, What::Other, 0, 0, 0));
                u.others += 1;
            }
        }
        let rank = |f: &(OsString, u64, u64)| (f.1.max(f.2), f.2);
        files.sort_unstable_by(|a, b| rank(b).cmp(&rank(a)).then_with(|| a.0.cmp(&b.0)));
        let rest = files.split_off(files.len().min(FILES_KEPT));
        for (name, disk, bytes) in files {
            u.nodes.push(node(name, at, What::File, disk, bytes, 1));
        }
        if !rest.is_empty() {
            let (disk, bytes) = rest.iter().fold((0, 0), |s, f| (s.0 + f.1, s.1 + f.2));
            u.nodes.push(node(OsString::new(), at, What::Rest, disk, bytes, rest.len() as u64));
        }
    }
    // Children come after their parent: from the end, each is complete.
    for i in (1..u.nodes.len()).rev() {
        let (parent, disk, bytes, files) = (u.nodes[i].parent, u.nodes[i].disk, u.nodes[i].bytes, u.nodes[i].files);
        let p = &mut u.nodes[parent];
        p.disk += disk;
        p.bytes += bytes;
        p.files += files;
        p.children.push(i);
    }
    u.sort(false);
    Some(u)
}

impl Usage {
    /// Every folder's children, the biggest first by this size.
    pub fn sort(&mut self, apparent: bool) {
        for at in 0..self.nodes.len() {
            self.sort_one(at, apparent);
        }
    }

    fn sort_one(&mut self, at: usize, apparent: bool) {
        let mut v = std::mem::take(&mut self.nodes[at].children);
        v.sort_by(|a, b| {
            let (a, b) = (&self.nodes[*a], &self.nodes[*b]);
            b.size(apparent).cmp(&a.size(apparent)).then_with(|| a.name.cmp(&b.name))
        });
        self.nodes[at].children = v;
    }

    /// From the root to `at`, both included.
    pub fn trail(&self, at: usize) -> Vec<usize> {
        let mut v = vec![at];
        while let Some(&i) = v.last().filter(|i| **i != 0) {
            v.push(self.nodes[i].parent);
        }
        v.reverse();
        v
    }

    /// Where it is; for [`What::Rest`], its folder.
    pub fn path(&self, at: usize) -> PathBuf {
        let mut path = self.root.clone();
        path.extend(self.trail(at)[1..].iter().map(|i| &self.nodes[*i].name).filter(|n| !n.is_empty()));
        path
    }

    /// USE-06: it went to the trash.
    pub fn remove(&mut self, at: usize, apparent: bool) {
        if at == 0 {
            return;
        }
        let gone = self.nodes[at].clone();
        self.nodes[gone.parent].children.retain(|c| *c != at);
        for i in self.trail(gone.parent) {
            let n = &mut self.nodes[i];
            n.disk = n.disk.saturating_sub(gone.disk);
            n.bytes = n.bytes.saturating_sub(gone.bytes);
            n.files = n.files.saturating_sub(gone.files);
            self.sort_one(i, apparent);
        }
    }
}

/// USE-04: the kinds that have a colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    Media,
    Packed,
    Document,
    Other,
}

pub fn family(name: &OsStr) -> Family {
    let mime = crate::kind::mime_of_name(name);
    let has = |words: &[&str]| words.iter().any(|w| mime.contains(w));
    if ["image/", "video/", "audio/"].iter().any(|p| mime.starts_with(p)) {
        Family::Media
    } else if crate::archive::is_archive_mime(mime)
        || has(&[
            "cd-image",
            "iso9660",
            "efi.iso",
            "raw-disk-image",
            "efi.img",
            "qemu-disk",
            "virtualbox",
            "x-rpm",
            "debian.binary",
        ])
    {
        Family::Packed
    } else if has(&["pdf", "epub", "opendocument", "officedocument", "msword", "ms-excel", "ms-powerpoint"]) || mime == "text/plain" || mime == "text/markdown"
    {
        Family::Document
    } else {
        Family::Other
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// USE-03: a rectangle for each size, its area in proportion, as square as
/// can be («squarified treemap», Bruls, Huizing and van Wijk). `sizes` come
/// biggest first and are above zero.
pub fn treemap(sizes: &[f64], mut room: Area) -> Vec<Area> {
    let mut out = Vec::with_capacity(sizes.len());
    let mut left: f64 = sizes.iter().sum();
    let mut i = 0;
    while i < sizes.len() && left > 0.0 && room.w > 0.0 && room.h > 0.0 {
        let scale = f64::from(room.w) * f64::from(room.h) / left;
        let side = f64::from(room.w.min(room.h));
        // The worst proportions of a row of these along the short side.
        let worst = |sum: f64, big: f64, small: f64| {
            let (s, side) = (sum * scale, side * side);
            (side * big * scale / (s * s)).max(s * s / (side * small * scale))
        };
        let (mut end, mut sum) = (i + 1, sizes[i]);
        while end < sizes.len() && worst(sum + sizes[end], sizes[i], sizes[end]) <= worst(sum, sizes[i], sizes[end - 1]) {
            sum += sizes[end];
            end += 1;
        }
        let part = (sum / left) as f32;
        let mut before = 0.0;
        for size in &sizes[i..end] {
            let (from, len) = ((before / sum) as f32, (size / sum) as f32);
            out.push(if room.w >= room.h {
                Area {
                    x: room.x,
                    y: room.y + from * room.h,
                    w: part * room.w,
                    h: len * room.h,
                }
            } else {
                Area {
                    x: room.x + from * room.w,
                    y: room.y,
                    w: len * room.w,
                    h: part * room.h,
                }
            });
            before += size;
        }
        if room.w >= room.h {
            (room.x, room.w) = (room.x + part * room.w, room.w * (1.0 - part));
        } else {
            (room.y, room.h) = (room.y + part * room.h, room.h * (1.0 - part));
        }
        left -= sum;
        i = end;
    }
    out.resize(sizes.len(), Area { w: 0.0, h: 0.0, ..room });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("luna-uso-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn child(u: &Usage, at: usize, name: &str) -> usize {
        *u.nodes[at]
            .children
            .iter()
            .find(|c| u.nodes[**c].name == name)
            .unwrap_or_else(|| panic!("{name}"))
    }

    #[test]
    fn use_01_02_06_the_tree_adds_up() {
        let d = temp("arbol");
        fs::create_dir_all(d.join("a/b")).unwrap();
        fs::write(d.join("a/b/grande"), vec![1u8; 300_000]).unwrap();
        fs::write(d.join("a/uno"), vec![1u8; 5000]).unwrap();
        for i in 0..FILES_KEPT + 7 {
            fs::write(d.join(format!("p{i:03}")), vec![1u8; 10 + i]).unwrap();
        }
        #[cfg(unix)]
        {
            fs::hard_link(d.join("a/uno"), d.join("a/b/otro nombre")).unwrap();
            std::os::unix::fs::symlink("/", d.join("a/raiz")).unwrap();
        }
        let watch = Watch::default();
        let mut u = measure(&d, &watch).unwrap();
        let small: u64 = (0..FILES_KEPT + 7).map(|i| 10 + i as u64).sum();
        let links = u64::from(cfg!(unix));
        assert_eq!(u.nodes[0].files, (FILES_KEPT + 7 + 2) as u64 + links);
        assert_eq!(u.nodes[0].bytes, 305_000 + small + links, "the link to «/» is one byte long");
        assert_eq!(watch.files.load(Ordering::Relaxed), u.nodes[0].files);
        let rest = u.nodes.iter().find(|n| n.what == What::Rest).unwrap();
        assert_eq!((rest.files, rest.bytes), (7, (10..17).sum::<u64>()));
        let a = child(&u, 0, "a");
        assert_eq!(u.nodes[0].children[0], a);
        let big = child(&u, child(&u, a, "b"), "grande");
        assert_eq!(u.path(big), d.join("a/b/grande"));
        assert_eq!(u.trail(big).len(), 4);
        // Every folder is the sum of what it has.
        for n in &u.nodes {
            let sum: u64 = n.children.iter().map(|c| u.nodes[*c].bytes).sum();
            assert!(n.children.is_empty() || n.bytes == sum);
        }
        u.remove(big, false);
        assert_eq!(u.nodes[0].bytes, 5000 + small + links);
        watch.cancel.store(true, Ordering::Relaxed);
        assert!(measure(&d, &watch).is_none());
        fs::remove_dir_all(&d).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn use_01_a_folder_that_cannot_be_read_is_told() {
        use std::os::unix::fs::PermissionsExt as _;
        let d = temp("cerrada");
        fs::create_dir(d.join("no")).unwrap();
        fs::set_permissions(d.join("no"), fs::Permissions::from_mode(0o0)).unwrap();
        // Root reads everything.
        if fs::read_dir(d.join("no")).is_err() {
            let u = measure(&d, &Watch::default()).unwrap();
            assert_eq!((u.unread, u.nodes[child(&u, 0, "no")].what), (1, What::Unread));
        }
        fs::set_permissions(d.join("no"), fs::Permissions::from_mode(0o700)).unwrap();
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn use_03_the_areas_are_in_proportion_and_do_not_overlap() {
        let room = Area {
            x: 10.0,
            y: 20.0,
            w: 600.0,
            h: 400.0,
        };
        // The example of the paper, and a long tail.
        let tail: Vec<f64> = (1..200).rev().map(|n| f64::from(n * n)).collect();
        for sizes in [vec![6.0, 6.0, 4.0, 3.0, 2.0, 2.0, 1.0], tail, vec![5.0]] {
            let areas = treemap(&sizes, room);
            let total: f64 = sizes.iter().sum();
            for (size, a) in sizes.iter().zip(&areas) {
                let want = size / total * 240_000.0;
                assert!((f64::from(a.w * a.h) - want).abs() < want * 0.01 + 0.5, "{size}: {a:?}");
                assert!(a.x >= 9.9 && a.y >= 19.9 && a.x + a.w <= 610.1 && a.y + a.h <= 420.1);
            }
            for (i, a) in areas.iter().enumerate() {
                for b in &areas[i + 1..] {
                    let over = (a.x + a.w).min(b.x + b.w) - a.x.max(b.x);
                    let under = (a.y + a.h).min(b.y + b.h) - a.y.max(b.y);
                    assert!(over < 0.1 || under < 0.1, "{a:?} {b:?}");
                }
            }
        }
        assert!(treemap(&[], room).is_empty());
    }

    #[test]
    fn use_04_families() {
        for (name, is) in [
            ("a.JPG", Family::Media),
            ("a.mkv", Family::Media),
            ("a.zip", Family::Packed),
            ("a.pdf", Family::Document),
            ("a.rs", Family::Other),
            ("nada", Family::Other),
        ] {
            assert_eq!(family(OsStr::new(name)), is, "{name}");
        }
    }

    #[cfg(unix)]
    #[test]
    #[ignore = "runs the real du on this repository"]
    fn use_01_the_same_as_du() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let u = measure(root, &Watch::default()).unwrap();
        let out = std::process::Command::new("du").args(["-sx", "-B1"]).arg(root).output().unwrap();
        let du: u64 = String::from_utf8_lossy(&out.stdout).split_whitespace().next().unwrap().parse().unwrap();
        // du also counts the blocks of the folder asked about.
        assert_eq!(u.nodes[0].disk + facts(&fs::metadata(root).unwrap()).0, du);
    }
}
