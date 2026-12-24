//! PRV-80 to 84: a whole PDF in the preview, page after page: the size of
//! every page (`pdfinfo`), one page drawn at a given width (`pdftoppm`),
//! and its words with where they are (`pdftotext -bbox-layout`) to find,
//! select and copy text (PRV-85 to 87). Only poppler's programs read the file; nothing here writes.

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
    /// The line it is in, counted on its page.
    pub line: u32,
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
    Cmd::new("pdftotext").arg("-bbox-layout").arg("-enc").arg("UTF-8").path(path).arg("-")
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
    let mut line = 0;
    while let Some(at) = rest.find('<') {
        rest = &rest[at..];
        let Some(end) = rest.find('>') else { break };
        let tag = &rest[..=end];
        rest = &rest[end + 1..];
        if tag.starts_with("<page ") {
            line = 0;
            pages.push(PageWords {
                width: attr(tag, "width").unwrap_or(0.0),
                height: attr(tag, "height").unwrap_or(0.0),
                words: Vec::new(),
            });
        } else if tag.starts_with("<line ") {
            line += 1;
        } else if tag.starts_with("<word ") {
            let Some(close) = rest.find("</word>") else { break };
            let text = unescape(&rest[..close]);
            rest = &rest[close + 7..];
            let rect = [attr(tag, "xMin"), attr(tag, "yMin"), attr(tag, "xMax"), attr(tag, "yMax")];
            if let (Some(page), [Some(x0), Some(y0), Some(x1), Some(y1)]) = (pages.last_mut(), rect) {
                page.words.push(Word {
                    text,
                    line,
                    rect: [x0, y0, x1, y1],
                });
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

/// PRV-86: a word of the document: its page (from 1) and its place there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct At {
    pub page: u32,
    pub word: usize,
}

fn page_of(pages: &[PageWords], page: u32) -> Option<&PageWords> {
    pages.get((page as usize).checked_sub(1)?)
}

/// PRV-86: the word nearest to a point of a page; one of the same height
/// before one above or below.
pub fn nearest(pages: &[PageWords], page: u32, x: f32, y: f32) -> Option<At> {
    let away = |low: f32, high: f32, v: f32| (low - v).max(v - high).max(0.0);
    let far = |w: &Word| away(w.rect[0], w.rect[2], x) + 4.0 * away(w.rect[1], w.rect[3], y);
    let words = page_of(pages, page)?.words.iter().enumerate();
    let (word, _) = words.min_by(|(_, a), (_, b)| far(a).total_cmp(&far(b)))?;
    Some(At { page, word })
}

/// The word under a point, if there is one.
pub fn under(pages: &[PageWords], page: u32, x: f32, y: f32) -> Option<At> {
    let at = nearest(pages, page, x, y)?;
    let [x0, y0, x1, y1] = page_of(pages, page)?.words[at.word].rect;
    (x >= x0 - 1.0 && x <= x1 + 1.0 && y >= y0 - 1.0 && y <= y1 + 1.0).then_some(at)
}

/// PRV-86: the first and the last word of the line of `at`.
pub fn line_of(pages: &[PageWords], at: At) -> (At, At) {
    let Some(words) = page_of(pages, at.page).map(|p| &p.words).filter(|w| at.word < w.len()) else {
        return (at, at);
    };
    let same = |w: &Word| w.line == words[at.word].line;
    let first = words[..at.word].iter().rposition(|w| !same(w)).map_or(0, |i| i + 1);
    let last = words[at.word..].iter().position(|w| !same(w)).map_or(words.len(), |i| at.word + i) - 1;
    (At { word: first, ..at }, At { word: last, ..at })
}

/// PRV-86: the first and the last word of the document.
pub fn everything(pages: &[PageWords]) -> Option<(At, At)> {
    let page = |i: usize| i as u32 + 1;
    let first = pages.iter().position(|p| !p.words.is_empty())?;
    let last = pages.iter().rposition(|p| !p.words.is_empty())?;
    let word = pages[last].words.len() - 1;
    Some((At { page: page(first), word: 0 }, At { page: page(last), word }))
}

/// The words of page `page` from one end of the selection to the other,
/// whichever comes first.
fn selected(pages: &[PageWords], (a, b): (At, At), page: u32) -> &[Word] {
    let (from, to) = (a.min(b), a.max(b));
    let Some(words) = page_of(pages, page).map(|p| &p.words[..]) else {
        return &[];
    };
    if page < from.page || page > to.page {
        return &[];
    }
    let start = if page == from.page { from.word } else { 0 };
    let end = if page == to.page { to.word + 1 } else { words.len() };
    words.get(start..end.min(words.len())).unwrap_or_default()
}

/// PRV-86: what to mark on a page: one box for each line.
pub fn selected_boxes(pages: &[PageWords], ends: (At, At), page: u32) -> Vec<[f32; 4]> {
    let mut boxes: Vec<(u32, [f32; 4])> = Vec::new();
    for w in selected(pages, ends, page) {
        match boxes.last_mut() {
            Some((line, b)) if *line == w.line => {
                *b = [b[0].min(w.rect[0]), b[1].min(w.rect[1]), b[2].max(w.rect[2]), b[3].max(w.rect[3])];
            }
            _ => boxes.push((w.line, w.rect)),
        }
    }
    boxes.into_iter().map(|(_, b)| b).collect()
}

/// PRV-87: the text selected, its lines as they are in the document.
pub fn selected_text(pages: &[PageWords], ends: (At, At)) -> String {
    let mut text = String::new();
    for page in ends.0.page.min(ends.1.page)..=ends.0.page.max(ends.1.page) {
        let mut line = None;
        for w in selected(pages, ends, page) {
            if !text.is_empty() {
                text.push(if line == Some(w.line) { ' ' } else { '\n' });
            }
            text.push_str(&w.text);
            line = Some(w.line);
        }
    }
    text
}

/// PRV-85: 1 is the page as wide as the window.
pub const MIN_ZOOM: f32 = 0.25;
pub const MAX_ZOOM: f32 = 5.0;

/// PRV-85: closer or farther, stopping at the ends and exactly at 1.
pub fn zoomed(zoom: f32, by: f32) -> f32 {
    let new = (zoom * by).clamp(MIN_ZOOM, MAX_ZOOM);
    if (new - 1.0).abs() < 0.01 {
        1.0
    } else {
        new
    }
}

/// PRV-82: how many pixels wide a page is drawn: as wide as it is seen, but
/// no more than 24 million in all, nor than a texture may be.
pub fn pixels_for((w, h): (f32, f32), seen: f32, side: u32) -> u32 {
    let shape = (w / h.max(1.0)).max(0.001);
    let side = side as f32;
    let most = (24e6 * shape).sqrt().min(side).min(side * shape);
    seen.min(most).round().max(1.0) as u32
}

/// PRV-85: the height that was at `y` with the pages `old` wide, now that
/// they are `new` wide. The room between pages does not grow with them.
pub fn moved(sizes: &[(f32, f32)], old: f32, new: f32, y: f32) -> f32 {
    let (before, after) = (layout(sizes, old).0, layout(sizes, new).0);
    let i = page_at(&before, y) as usize - 1;
    match (before.get(i), after.get(i)) {
        (Some(b), Some(a)) => a + (y - b) * new / old.max(1.0),
        _ => y,
    }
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
    <flow><block xMin="10.0" yMin="20.0" xMax="95.0" yMax="50.0"><line xMin="10.0" yMin="20.0" xMax="95.0" yMax="30.0">
    <word xMin="10.0" yMin="20.0" xMax="50.0" yMax="30.0">Long</word>
    <word xMin="55.0" yMin="20.0" xMax="95.0" yMax="30.0">Range,</word></line><line xMin="10.0" yMin="40.0" xMax="40.0" yMax="50.0">
    <word xMin="10.0" yMin="40.0" xMax="40.0" yMax="50.0">R&amp;D</word></line></block></flow>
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
                line: 2,
                rect: [10.0, 40.0, 40.0, 50.0]
            }
        );
        let c = words_command(Path::new("/d/a.pdf"));
        assert_eq!(c.args_lossy(), ["-bbox-layout", "-enc", "UTF-8", "/d/a.pdf", "-"]);
    }

    #[test]
    fn prv_86_87_words_selected_and_copied() {
        let pages = parse_words(BBOX);
        let at = |page, word| At { page, word };
        // Beside a line it is its last word; in the gap, the nearest.
        assert_eq!(nearest(&pages, 1, 300.0, 25.0), Some(at(1, 1)));
        assert_eq!(nearest(&pages, 1, 11.0, 38.0), Some(at(1, 2)));
        assert_eq!(nearest(&pages, 9, 0.0, 0.0), None);
        assert_eq!(under(&pages, 1, 300.0, 25.0), None);
        assert_eq!(under(&pages, 1, 60.0, 25.0), Some(at(1, 1)));
        assert_eq!(line_of(&pages, at(1, 1)), (at(1, 0), at(1, 1)));
        assert_eq!(line_of(&pages, at(1, 2)), (at(1, 2), at(1, 2)));
        // Backwards and over two pages; each line its box.
        let ends = (at(2, 0), at(1, 1));
        assert_eq!(selected_text(&pages, ends), "Range,\nR&D\nlong");
        assert_eq!(selected_boxes(&pages, ends, 1), [[55.0, 20.0, 95.0, 30.0], [10.0, 40.0, 40.0, 50.0]]);
        assert_eq!(selected_boxes(&pages, ends, 3), Vec::<[f32; 4]>::new());
        let all = everything(&pages).unwrap();
        assert_eq!(selected_text(&pages, all), "Long Range,\nR&D\nlong range");
        assert_eq!(everything(&[PageWords::default()]), None);
    }

    #[test]
    fn prv_85_zoomed_about_a_point() {
        assert_eq!(zoomed(1.25, 0.8), 1.0);
        assert_eq!((zoomed(4.9, 2.0), zoomed(0.3, 0.1)), (MAX_ZOOM, MIN_ZOOM));
        // The middle of the second page stays its middle.
        let sizes = [(100.0, 200.0), (100.0, 100.0)];
        let y = moved(&sizes, 100.0, 300.0, 12.0 + 200.0 + 12.0 + 50.0);
        assert_eq!(y, 12.0 + 600.0 + 12.0 + 150.0);
        // Never more pixels than fit.
        assert_eq!(pixels_for((612.0, 792.0), 800.0, 16384), 800);
        let w = pixels_for((612.0, 792.0), 9000.0, 16384);
        assert!((4300..4310).contains(&w), "{w}");
        assert_eq!(pixels_for((100.0, 10000.0), 900.0, 8192), 82);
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
