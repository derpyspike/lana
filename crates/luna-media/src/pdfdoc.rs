//! PRV-80 to 84: a whole PDF in the preview, page after page: the size of
//! every page (`pdfinfo`), one page drawn at a given width (`pdftoppm`),
//! and its words with where they are (`pdftotext -bbox`) to find text in
//! it. Only poppler's programs read the file; nothing here writes.

use crate::i18n::tr;
use crate::pdf::{self, failed, PdfError};
use crate::run::{run, Cmd};
use crate::{decode, Cancel, Image};
use luna_core::i18n::Lang;
use std::path::Path;
use std::time::Duration;

/// PRV-80: the pages laid out; past this many the rest are not shown.
pub const MAX_PAGES: u32 = 5000;
/// PRV-80: the room between two pages, and around them, in points.
pub const GAP: f32 = 12.0;
/// PRV-83: no more hits than this are kept.
pub const MAX_HITS: usize = 5000;
const TIME: Duration = Duration::from_secs(60);

/// The command that says the size of every page, from 1 to `last`.
pub fn sizes_command(path: &Path, last: u32) -> Cmd {
    Cmd::new("pdfinfo").arg("-f").arg("1").arg("-l").arg(last.to_string()).path(path)
}

/// What [`sizes_command`] printed: (width, height) of each page in points,
/// as it is seen (turned when its page says so).
pub fn parse_sizes(text: &str) -> Vec<(f32, f32)> {
    let mut sizes: Vec<(f32, f32)> = Vec::new();
    for line in text.lines() {
        // «Page   12 size:  612 x 792 pts (letter)», «Page   12 rot:   90»
        let Some(rest) = line.strip_prefix("Page") else { continue };
        let mut parts = rest.split_whitespace();
        let (Some(n), Some(key)) = (parts.next().and_then(|n| n.parse::<usize>().ok()), parts.next()) else {
            continue;
        };
        if n == 0 || n > sizes.len() + 1 {
            continue;
        }
        match key {
            "size:" => {
                let w = parts.next().and_then(|p| p.parse::<f32>().ok());
                let h = parts.nth(1).and_then(|p| p.parse::<f32>().ok());
                if let Some((w, h)) = w.zip(h).filter(|(w, h)| *w > 0.0 && *h > 0.0) {
                    if n == sizes.len() + 1 {
                        sizes.push((w, h));
                    }
                }
            }
            "rot:" if n == sizes.len() => {
                if matches!(parts.next(), Some("90" | "270")) {
                    let s = &mut sizes[n - 1];
                    *s = (s.1, s.0);
                }
            }
            _ => {}
        }
    }
    sizes
}

/// PRV-80: the size of every page, up to [`MAX_PAGES`].
pub fn sizes(path: &Path, cancel: &Cancel) -> Result<Vec<(f32, f32)>, PdfError> {
    let pages = pdf::info(path, 1, cancel)?.pages.min(MAX_PAGES);
    let out = run(&sizes_command(path, pages), TIME, cancel, 16 * 1024 * 1024).map_err(|e| failed(e, "pdfinfo"))?;
    let sizes = parse_sizes(&String::from_utf8_lossy(&out.stdout));
    if sizes.is_empty() {
        Err(PdfError::Unreadable)
    } else {
        Ok(sizes)
    }
}

/// The resolution at which a page `width` points wide comes out `pixels`
/// wide.
pub fn dpi_for(width: f32, pixels: u32) -> f64 {
    (72.0 * f64::from(pixels) / f64::from(width.max(1.0))).clamp(2.0, 1200.0)
}

/// PRV-80, PRV-82: page `page` (from 1), `pixels` wide.
pub fn render_at(path: &Path, page: u32, width: f32, pixels: u32, cancel: &Cancel) -> Result<Image, PdfError> {
    let cmd = pdf::render_command(path, page, dpi_for(width, pixels));
    let out = run(&cmd, TIME, cancel, 512 * 1024 * 1024).map_err(|e| failed(e, "pdftoppm"))?;
    decode::load_bytes(&out.stdout, u32::MAX, u32::MAX)
        .map(|l| l.image)
        .map_err(|_| PdfError::Unreadable)
}

/// A word and its box on the page, in points from the top left corner.
#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub text: String,
    pub rect: [f32; 4],
}

/// The words of one page, and the size the boxes are measured against.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PageWords {
    pub width: f32,
    pub height: f32,
    pub words: Vec<Word>,
}

/// The command that prints every word with its box, as XHTML.
pub fn words_command(path: &Path) -> Cmd {
    Cmd::new("pdftotext").arg("-bbox").arg("-enc").arg("UTF-8").path(path).arg("-")
}

fn attr(tag: &str, name: &str) -> Option<f32> {
    let at = tag.find(&format!(" {name}=\""))? + name.len() + 3;
    let rest = &tag[at..];
    rest[..rest.find('"')?].parse().ok()
}

fn unescape(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

/// What [`words_command`] printed, page by page.
pub fn parse_words(html: &str) -> Vec<PageWords> {
    let mut pages: Vec<PageWords> = Vec::new();
    let mut rest = html;
    while let Some(at) = rest.find('<') {
        rest = &rest[at..];
        let Some(end) = rest.find('>') else { break };
        let tag = &rest[..=end];
        rest = &rest[end + 1..];
        if tag.starts_with("<page ") {
            pages.push(PageWords {
                width: attr(tag, "width").unwrap_or(0.0),
                height: attr(tag, "height").unwrap_or(0.0),
                words: Vec::new(),
            });
        } else if tag.starts_with("<word ") {
            let Some(close) = rest.find("</word>") else { break };
            let text = unescape(&rest[..close]);
            rest = &rest[close + 7..];
            let rect = [attr(tag, "xMin"), attr(tag, "yMin"), attr(tag, "xMax"), attr(tag, "yMax")];
            if let (Some(page), [Some(x0), Some(y0), Some(x1), Some(y1)]) = (pages.last_mut(), rect) {
                page.words.push(Word { text, rect: [x0, y0, x1, y1] });
            }
        }
    }
    pages
}

/// PRV-83: the words of the whole document; up to 64 MB of them.
pub fn words(path: &Path, cancel: &Cancel) -> Result<Vec<PageWords>, PdfError> {
    let out = run(&words_command(path), TIME, cancel, 64 * 1024 * 1024).map_err(|e| failed(e, "pdftotext"))?;
    Ok(parse_words(&String::from_utf8_lossy(&out.stdout)))
}

/// PRV-83: one place the text was found: its page (from 1) and the boxes
/// of the words it covers.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub page: u32,
    pub boxes: Vec<[f32; 4]>,
}

/// PRV-83: every place `query` is, in order, without regard to case; the
/// words of a page are read joined by single spaces, so a query may run
/// over several. At most [`MAX_HITS`].
pub fn find(pages: &[PageWords], query: &str) -> Vec<Hit> {
    let needle: Vec<char> = query.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase().chars().collect();
    let mut hits = Vec::new();
    if needle.is_empty() {
        return hits;
    }
    for (n, page) in pages.iter().enumerate() {
        // The page's text, and which word each of its characters is from
        // (`None` for the spaces between).
        let (mut text, mut owner): (Vec<char>, Vec<Option<usize>>) = (Vec::new(), Vec::new());
        for (i, w) in page.words.iter().enumerate() {
            if i > 0 {
                text.push(' ');
                owner.push(None);
            }
            for ch in w.text.to_lowercase().chars() {
                text.push(ch);
                owner.push(Some(i));
            }
        }
        let mut at = 0;
        while at + needle.len() <= text.len() {
            if text[at..at + needle.len()] == needle[..] {
                let mut words: Vec<usize> = owner[at..at + needle.len()].iter().flatten().copied().collect();
                words.dedup();
                hits.push(Hit {
                    page: n as u32 + 1,
                    boxes: words.iter().map(|&i| page.words[i].rect).collect(),
                });
                if hits.len() >= MAX_HITS {
                    return hits;
                }
                at += needle.len();
            } else {
                at += 1;
            }
        }
    }
    hits
}

/// PRV-80: where each page starts, from the top, when each is `width`
/// wide, with [`GAP`] around them; and the height of them all.
pub fn layout(sizes: &[(f32, f32)], width: f32) -> (Vec<f32>, f32) {
    let mut tops = Vec::with_capacity(sizes.len());
    let mut y = GAP;
    for &(w, h) in sizes {
        tops.push(y);
        y += width * h / w.max(1.0) + GAP;
    }
    (tops, y)
}

/// PRV-81: the page (from 1) at the height `y` of the layout: the last
/// one starting above it.
pub fn page_at(tops: &[f32], y: f32) -> u32 {
    tops.partition_point(|&t| t <= y).max(1) as u32
}

/// PRV-83: «3 de 12», or that there is nothing.
pub fn hits_text(at: usize, count: usize, lang: Lang) -> String {
    if count == 0 {
        tr(lang, "Sin resultados").to_string()
    } else {
        tr(lang, "%1 de %2").replace("%1", &(at + 1).to_string()).replace("%2", &count.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const INFO: &str = "Pages:           3
Page    1 size:  612 x 792 pts (letter)
Page    1 rot:   0
Page    2 size:  595.276 x 841.89 pts (A4)
Page    2 rot:   90
Page    3 size:  612 x 792 pts (letter)
Page    3 rot:   0
";

    #[test]
    fn prv_80_the_size_of_every_page() {
        assert_eq!(parse_sizes(INFO), [(612.0, 792.0), (841.89, 595.276), (612.0, 792.0)]);
        assert_eq!(parse_sizes(""), []);
        let c = sizes_command(Path::new("/d/a b.pdf"), 118);
        assert_eq!(
            (c.program.as_str(), c.args_lossy()),
            ("pdfinfo", ["-f", "1", "-l", "118", "/d/a b.pdf"].map(String::from).to_vec())
        );
        // 612 points drawn 1224 pixels wide: 144 dpi.
        assert!((dpi_for(612.0, 1224) - 144.0).abs() < 1e-9);
    }

    #[test]
    fn prv_80_81_pages_one_under_another() {
        let (tops, total) = layout(&[(100.0, 200.0), (200.0, 100.0)], 300.0);
        assert_eq!(tops, [12.0, 12.0 + 600.0 + 12.0]);
        assert_eq!(total, 12.0 + 600.0 + 12.0 + 150.0 + 12.0);
        assert_eq!(page_at(&tops, 0.0), 1);
        assert_eq!(page_at(&tops, 500.0), 1);
        assert_eq!(page_at(&tops, 700.0), 2);
        assert_eq!(page_at(&tops, 9999.0), 2);
    }

    const BBOX: &str = r#"<!DOCTYPE html><html><head><title>t</title></head><body><doc>
  <page width="612.000000" height="792.000000">
    <word xMin="10.0" yMin="20.0" xMax="50.0" yMax="30.0">Long</word>
    <word xMin="55.0" yMin="20.0" xMax="95.0" yMax="30.0">Range,</word>
    <word xMin="10.0" yMin="40.0" xMax="40.0" yMax="50.0">R&amp;D</word>
  </page>
  <page width="612.000000" height="792.000000">
    <word xMin="1.0" yMin="2.0" xMax="3.0" yMax="4.0">long</word>
    <word xMin="5.0" yMin="2.0" xMax="9.0" yMax="4.0">range</word>
  </page>
</doc></body></html>"#;

    #[test]
    fn prv_83_words_and_their_boxes() {
        let pages = parse_words(BBOX);
        assert_eq!(pages.len(), 2);
        assert_eq!(pages[0].width, 612.0);
        assert_eq!(
            pages[0].words[2],
            Word {
                text: "R&D".into(),
                rect: [10.0, 40.0, 40.0, 50.0]
            }
        );
        let c = words_command(Path::new("/d/a.pdf"));
        assert_eq!(c.args_lossy(), ["-bbox", "-enc", "UTF-8", "/d/a.pdf", "-"]);
    }

    #[test]
    fn prv_83_found_without_regard_to_case_and_across_words() {
        let pages = parse_words(BBOX);
        // Over two words, on both pages, in order.
        let hits = find(&pages, "  LONG   range ");
        assert_eq!(hits.len(), 2);
        assert_eq!(
            hits[0],
            Hit {
                page: 1,
                boxes: vec![[10.0, 20.0, 50.0, 30.0], [55.0, 20.0, 95.0, 30.0]]
            }
        );
        assert_eq!(hits[1].page, 2);
        // Part of a word, and a word with an escaped character.
        assert_eq!(find(&pages, "ang").len(), 2);
        assert_eq!(find(&pages, "r&d")[0].boxes, [[10.0, 40.0, 40.0, 50.0]]);
        assert!(find(&pages, "").is_empty());
        assert!(find(&pages, "nada").is_empty());
        assert_eq!(hits_text(0, 2, Lang::Es), "1 de 2");
        assert_eq!(hits_text(0, 0, Lang::En), "No results");
    }
}
