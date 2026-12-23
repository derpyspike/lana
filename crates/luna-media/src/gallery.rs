//! The gallery (GAL): which files it shows, what it reads of each one, and
//! the arithmetic of its rows. Nothing here draws.

use crate::i18n::{MONTHS_EN, MONTHS_ES};
use crate::{av, decode, exif, Cancel};
use chrono::{Datelike as _, NaiveDateTime};
use luna_core::i18n::Lang;
use luna_core::Entry;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};

/// GAL-03: a folder tree with more photos than this shows the first ones
/// found, and says so.
pub const LIMIT: usize = 50_000;
/// GAL-05: the shape of what could not be measured.
pub const ASPECT: f32 = 1.5;

/// GAL-02: photos and videos; not the drawings of GIMP, which nothing here
/// can paint.
pub fn is_shown(mime: &str) -> bool {
    (mime.starts_with("image/") && mime != "image/x-xcf") || mime.starts_with("video/")
}

/// What the gallery needs to know of a file.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Facts {
    /// Width over height, as it is seen.
    pub aspect: Option<f32>,
    pub taken: NaiveDateTime,
    /// GAL-04: the file does not say when it was taken; this is its own date.
    pub guessed: bool,
}

/// The date of a file, in local time.
pub fn file_date(mtime: i64) -> NaiveDateTime {
    chrono::DateTime::from_timestamp(mtime, 0)
        .unwrap_or_default()
        .with_timezone(&chrono::Local)
        .naive_local()
}

impl Facts {
    /// Before anything is read, or when nothing can be.
    pub fn unread(mtime: i64) -> Facts {
        Facts {
            aspect: None,
            taken: file_date(mtime),
            guessed: true,
        }
    }
}

/// GAL-04, GAL-05: the shape and the date of a photo, from its header.
pub fn photo_facts(path: &Path, mtime: i64) -> Facts {
    let aspect = decode::header(path)
        .map(|h| h.shown())
        .filter(|(w, h)| *w > 0 && *h > 0)
        .map(|(w, h)| w as f32 / h as f32);
    let taken = exif::taken(path);
    Facts {
        aspect,
        guessed: taken.is_none(),
        taken: taken.unwrap_or_else(|| file_date(mtime)),
    }
}

/// The same of a video, from what ffprobe said of it. The date is of the
/// container, in universal time; cameras with no clock write 1904 or 1970.
pub fn video_facts(probe: Option<&av::Probe>, mtime: i64) -> Facts {
    let mut facts = Facts::unread(mtime);
    let Some(probe) = probe else { return facts };
    facts.aspect = probe
        .videos()
        .first()
        .filter(|s| s.width > 0 && s.height > 0)
        .map(|s| s.width as f32 / s.height as f32);
    if let Ok(at) = chrono::DateTime::parse_from_rfc3339(probe.tag("creation_time")) {
        let at = at.with_timezone(&chrono::Local).naive_local();
        if at.year() > 1970 {
            (facts.taken, facts.guessed) = (at, false);
        }
    }
    facts
}

/// What [`walk`] found.
#[derive(Debug, Default)]
pub struct Found {
    pub entries: Vec<Entry>,
    /// GAL-02: how many files were neither photo nor video.
    pub others: usize,
    /// The folders gone into, the nearest first.
    pub folders: Vec<PathBuf>,
    /// Folders that could not be read.
    pub unread: usize,
    /// GAL-03: there are more than [`LIMIT`].
    pub more: bool,
}

/// GAL-03: the photos below `root`, the nearest first. Links to folders are
/// not followed (no loops); hidden ones only with `hidden`; those of `skip`
/// (the kernel's) never. `None` when it was called off.
pub fn walk(root: &Path, hidden: bool, skip: &[PathBuf], mime: &dyn Fn(&Entry) -> String, cancel: &Cancel, tell: &mut dyn FnMut(usize)) -> Option<Found> {
    let mut found = Found::default();
    let mut queue = VecDeque::from([root.to_owned()]);
    'walk: while let Some(dir) = queue.pop_front() {
        let Ok(items) = std::fs::read_dir(&dir) else {
            found.unread += 1;
            continue;
        };
        for item in items.flatten() {
            if cancel.cancelled() {
                return None;
            }
            let path = item.path();
            if item.file_type().is_ok_and(|t| t.is_dir()) {
                let name = item.file_name();
                if (hidden || !name.to_string_lossy().starts_with('.')) && !skip.iter().any(|s| path.starts_with(s)) {
                    queue.push_back(path);
                }
                continue;
            }
            let e = Entry::read(&path);
            if e.is_dir || (e.hidden && !hidden) {
                continue;
            }
            if !is_shown(&mime(&e)) {
                found.others += 1;
            } else if found.entries.len() == LIMIT {
                found.more = true;
                break 'walk;
            } else {
                found.entries.push(e);
                if found.entries.len() % 200 == 0 {
                    tell(found.entries.len());
                }
            }
        }
        found.folders.push(dir);
    }
    Some(found)
}

/// GAL-04: «marzo de 2024»; in English «March 2024».
pub fn month(at: NaiveDateTime, lang: Lang) -> String {
    let m = at.month0() as usize;
    if lang == Lang::Es {
        let name = MONTHS_ES[m];
        format!("{}{} de {}", name[..1].to_uppercase(), &name[1..], at.year())
    } else {
        format!("{} {}", MONTHS_EN[m], at.year())
    }
}

/// A row of photos: those from `start` to `end`, all `height` tall.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Row {
    pub start: usize,
    pub end: usize,
    pub height: f32,
}

/// GAL-05: a very wide or very tall picture gets a cell of this shape at
/// most, and is drawn whole inside it.
pub fn cell_aspect(aspect: f32) -> f32 {
    if aspect.is_finite() {
        aspect.clamp(0.4, 4.0)
    } else {
        ASPECT
    }
}

/// GAL-05: rows as wide as the view, of about `target` height. Each takes
/// photos while that brings it nearer; the last one is not stretched.
/// `first` is the index of the first photo of `aspects`.
pub fn rows(first: usize, aspects: &[f32], width: f32, target: f32, gap: f32) -> Vec<Row> {
    let mut out = Vec::new();
    let (mut start, mut sum) = (0, 0.0_f32);
    // The height at which `n` photos whose shapes add up to `sum` fill it.
    let height = |sum: f32, n: usize| ((width - gap * n.saturating_sub(1) as f32) / sum).max(1.0);
    for (i, a) in aspects.iter().map(|a| cell_aspect(*a)).enumerate() {
        let n = i - start;
        if n > 0 {
            let (without, with) = (height(sum, n), height(sum + a, n + 1));
            // Full already, or further from the target with it than without.
            if with < target && (without - target).abs() <= (target - with).abs() {
                out.push(Row {
                    start: first + start,
                    end: first + i,
                    height: without,
                });
                (start, sum) = (i, 0.0);
            }
        }
        sum += a;
    }
    if start < aspects.len() {
        out.push(Row {
            start: first + start,
            end: first + aspects.len(),
            height: height(sum, aspects.len() - start).min(target),
        });
    }
    out
}

/// Where each photo of a row starts and how wide it is.
pub fn cells(row: &Row, aspects: &[f32], gap: f32) -> Vec<(f32, f32)> {
    let mut x = 0.0;
    aspects[row.start..row.end]
        .iter()
        .map(|a| {
            let w = cell_aspect(*a) * row.height;
            let at = x;
            x += w + gap;
            (at, w)
        })
        .collect()
}

/// GAL-07: the photo `by` rows below `at` (above, if negative) whose middle
/// is nearest to its own.
pub fn beside(rows: &[Row], aspects: &[f32], gap: f32, at: usize, by: i64) -> Option<usize> {
    let row = rows.iter().position(|r| (r.start..r.end).contains(&at))?;
    let to = (row as i64 + by).clamp(0, rows.len() as i64 - 1) as usize;
    if to == row {
        return Some(at);
    }
    let middle = |r: &Row, k: usize| {
        let (x, w) = cells(r, aspects, gap)[k];
        x + w / 2.0
    };
    let x = middle(&rows[row], at - rows[row].start);
    let r = &rows[to];
    (r.start..r.end).min_by(|a, b| (middle(r, a - r.start) - x).abs().total_cmp(&(middle(r, b - r.start) - x).abs()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{exif_bytes, jpeg_with_exif, png_bytes, TempDir};
    use ::exif::Tag;

    fn ascii(tag: Tag, s: &str) -> ::exif::Field {
        ::exif::Field {
            tag,
            ifd_num: ::exif::In::PRIMARY,
            value: ::exif::Value::Ascii(vec![s.as_bytes().to_vec()]),
        }
    }

    #[test]
    fn gal_05_rows_fill_the_width_and_keep_the_order() {
        let shapes: Vec<f32> = (0..200).map(|i| [1.5, 0.75, 1.0, 1.78, 0.56, 9.0][i % 6]).collect();
        for width in [150.0, 700.0, 1900.0] {
            let rows = rows(10, &shapes, width, 180.0, 4.0);
            assert_eq!(rows[0].start, 10);
            assert_eq!(rows.last().unwrap().end, 210);
            let mut padded = vec![1.0; 10];
            padded.extend(&shapes);
            for (k, r) in rows.iter().enumerate() {
                assert!(r.start < r.end);
                if k > 0 {
                    assert_eq!(rows[k - 1].end, r.start, "none left out");
                }
                let (x, w) = *cells(r, &padded, 4.0).last().unwrap();
                if k + 1 < rows.len() {
                    assert!((x + w - width).abs() < 0.1, "row {k} is {} of {width}", x + w);
                    assert!(r.height < 330.0, "{}", r.height);
                } else {
                    assert!(x + w <= width + 0.1 && r.height <= 180.0);
                }
            }
        }
        assert!(rows(0, &[], 500.0, 180.0, 4.0).is_empty());
        // One alone is not blown up to the width.
        assert_eq!(rows(0, &[1.0], 900.0, 180.0, 4.0)[0].height, 180.0);
    }

    #[test]
    fn gal_07_up_and_down_to_the_nearest() {
        let shapes = [1.0, 1.0, 1.0, 2.0, 1.0, 1.0];
        let rows = [(0, 3), (3, 5), (5, 6)].map(|(start, end)| Row { start, end, height: 100.0 });
        let go = |at, by| beside(&rows, &shapes, 0.0, at, by).unwrap();
        assert_eq!((go(0, 1), go(1, 1), go(2, 1)), (3, 3, 4));
        assert_eq!((go(4, -1), go(4, 1), go(5, 1), go(0, -1)), (2, 5, 5, 0));
        assert_eq!(go(0, 99), 5);
    }

    #[test]
    fn gal_04_the_date_is_the_photos_or_says_it_is_not() {
        let dir = TempDir::new("gallery-facts");
        let shot = dir.join("a.jpg");
        std::fs::write(
            &shot,
            jpeg_with_exif(30, 20, exif_bytes(&[ascii(Tag::DateTimeOriginal, "2024:03:03 14:05:09")])),
        )
        .unwrap();
        let f = photo_facts(&shot, 0);
        assert_eq!((f.taken.to_string().as_str(), f.guessed), ("2024-03-03 14:05:09", false));
        assert!((f.aspect.unwrap() - 1.5).abs() < 0.01);
        assert_eq!(month(f.taken, Lang::Es), "Marzo de 2024");
        assert_eq!(month(f.taken, Lang::En), "March 2024");
        let plain = dir.join("b.png");
        std::fs::write(&plain, png_bytes(4, 8)).unwrap();
        let f = photo_facts(&plain, 1_700_000_000);
        assert_eq!((f.aspect, f.guessed, f.taken), (Some(0.5), true, file_date(1_700_000_000)));
        let broken = dir.join("c.jpg");
        std::fs::write(&broken, b"no").unwrap();
        assert_eq!(photo_facts(&broken, 5), Facts::unread(5));
    }

    #[test]
    fn gal_04_a_videos_date_and_shape() {
        let probe = |date: &str| {
            av::parse_ffprobe(&format!(
                "[STREAM]\ncodec_name=h264\ncodec_type=video\nwidth=1920\nheight=1080\n[/STREAM]\n[FORMAT]\nformat_name=mov\nduration=3\nTAG:creation_time={date}\n[/FORMAT]\n"
            ))
        };
        let f = video_facts(probe("2024-03-15T12:00:00.000000Z").as_ref(), 7);
        assert_eq!((f.taken.date().to_string().as_str(), f.guessed), ("2024-03-15", false));
        assert!((f.aspect.unwrap() - 16.0 / 9.0).abs() < 0.01);
        for none in ["1904-01-01T00:00:00.000000Z", "1970-01-01T00:00:00.000000Z", "ayer"] {
            assert!(video_facts(probe(none).as_ref(), 7).guessed, "{none}");
        }
        assert_eq!(video_facts(None, 7), Facts::unread(7));
    }

    #[test]
    fn gal_03_the_walk() {
        let dir = TempDir::new("gallery-walk");
        for d in ["viaje/dia 1", ".oculta", "saltada"] {
            std::fs::create_dir_all(dir.join(d)).unwrap();
        }
        for f in [
            "a.png",
            "nota.txt",
            "viaje/b.png",
            "viaje/dia 1/c.png",
            ".oculta/d.png",
            ".e.png",
            "saltada/f.png",
        ] {
            std::fs::write(dir.join(f), png_bytes(2, 2)).unwrap();
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(dir.join("viaje"), dir.join("enlace")).unwrap();
        let mime = |e: &Entry| {
            if e.display_name().ends_with("png") {
                "image/png".to_string()
            } else {
                "text/plain".into()
            }
        };
        let skip = [dir.join("saltada")];
        let go = |hidden| {
            let f = walk(&dir.join("."), hidden, &[], &mime, &Cancel::new(), &mut |_| {}).unwrap();
            f.entries.len()
        };
        assert_eq!((go(false), go(true)), (4, 6));
        let root = dir.join("viaje").parent().unwrap().to_owned();
        let f = walk(&root, false, &skip, &mime, &Cancel::new(), &mut |_| {}).unwrap();
        let mut names: Vec<String> = f.entries.iter().map(Entry::display_name).collect();
        names.sort();
        assert_eq!(names, ["a.png", "b.png", "c.png"]);
        assert_eq!((f.others, f.folders.len(), f.unread, f.more), (1, 3, 0, false));
        let off = Cancel::new();
        off.cancel();
        assert!(walk(&root, false, &[], &mime, &off, &mut |_| {}).is_none());
    }
}
