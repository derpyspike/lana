//! SUM-01 to 08: checksums of files, the lists that say them
//! (`x.iso.sha256`, `SHA256SUMS`) and detached GnuPG signatures.
//!
//! Everything here only reads, but for [`save`]. A list is something that
//! came from elsewhere: the names in it are looked for inside its own
//! folder and nowhere else, and only regular files are read.

use crate::i18n::{tr, Lang};
use crate::i18n_tools::fill;
use crate::jobs::Control;
use crate::ops::unique_name;
use crate::proc::Cmd;
use blake2::digest::DynDigest;
use std::fs::{self, File};
use std::io::{Read as _, Write as _};
use std::path::{Component, Path, PathBuf};

/// Files are read this much at a time.
const BLOCK: usize = 1024 * 1024;
/// More than this is no list of checksums.
const LIST_MAX: u64 = 16 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Algo {
    Sha256,
    Sha512,
    Sha1,
    Md5,
    Blake2b,
}

impl Algo {
    pub const ALL: [Algo; 5] = [Algo::Sha256, Algo::Sha512, Algo::Sha1, Algo::Md5, Algo::Blake2b];

    pub fn name(self) -> &'static str {
        match self {
            Algo::Sha256 => "SHA-256",
            Algo::Sha512 => "SHA-512",
            Algo::Sha1 => "SHA-1",
            Algo::Md5 => "MD5",
            Algo::Blake2b => "BLAKE2b",
        }
    }

    /// As it stands in names of files: `sha256`.
    fn word(self) -> &'static str {
        match self {
            Algo::Sha256 => "sha256",
            Algo::Sha512 => "sha512",
            Algo::Sha1 => "sha1",
            Algo::Md5 => "md5",
            Algo::Blake2b => "b2",
        }
    }

    /// SUM-02: two different files can be made to have the same one.
    pub fn weak(self) -> bool {
        matches!(self, Algo::Sha1 | Algo::Md5)
    }

    /// By how many digits it has. 128 are SHA-512, unless `hint` (the name
    /// of the list, or what is chosen) says BLAKE2b.
    fn of_digits(digits: usize, blake: bool) -> Option<Algo> {
        match digits {
            64 => Some(Algo::Sha256),
            128 if blake => Some(Algo::Blake2b),
            128 => Some(Algo::Sha512),
            40 => Some(Algo::Sha1),
            32 => Some(Algo::Md5),
            _ => None,
        }
    }

    fn hasher(self) -> Box<dyn DynDigest> {
        match self {
            Algo::Sha256 => Box::new(sha2::Sha256::default()),
            Algo::Sha512 => Box::new(sha2::Sha512::default()),
            Algo::Sha1 => Box::new(sha1::Sha1::default()),
            Algo::Md5 => Box::new(md5::Md5::default()),
            Algo::Blake2b => Box::new(blake2::Blake2b512::default()),
        }
    }
}

const NOT_A_FILE: &str = "no es un archivo normal";

/// An error in words: ours translated, the system's as it is.
pub fn tr_or(lang: Lang, error: &str) -> &str {
    if error == NOT_A_FILE {
        tr(lang, NOT_A_FILE)
    } else {
        error
    }
}

/// The checksum of a file, in lower case. `Err` is why not, empty when it
/// was cancelled. What it has read goes to `control`'s bytes.
pub fn hash(path: &Path, algo: Algo, control: &Control) -> Result<String, String> {
    // A pipe would never end, and opening it could wait for ever.
    if !fs::metadata(path).map_err(|e| e.to_string())?.is_file() {
        return Err(NOT_A_FILE.into());
    }
    let mut file = File::open(path).map_err(|e| e.to_string())?;
    let mut hasher = algo.hasher();
    let mut buf = vec![0u8; BLOCK];
    loop {
        if control.cancelled() {
            return Err(String::new());
        }
        match file.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                hasher.update(&buf[..n]);
                control.update(|p| p.bytes_done += n as u64);
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

fn count_bytes<'a>(paths: impl Iterator<Item = &'a PathBuf>, control: &Control) {
    let total = paths.filter_map(|p| fs::metadata(p).ok()).filter(|m| m.is_file()).map(|m| m.len()).sum();
    control.update(|p| p.bytes_total = total);
}

/// SUM-01: of each file, in order.
pub fn hash_all(paths: &[PathBuf], algo: Algo, control: &Control) -> Vec<Result<String, String>> {
    count_bytes(paths.iter(), control);
    paths.iter().map(|p| hash(p, algo, control)).collect()
}

// ------------------------------------------------------------------ lists

/// SUM-04: is it a list of checksums, by its name?
pub fn is_list_name(name: &str) -> bool {
    let n = name.to_lowercase();
    let stem = n.strip_suffix(".txt").unwrap_or(&n);
    let last = stem.rsplit('.').next().unwrap_or(stem);
    if last == "checksums" || last == "checksum" {
        return true;
    }
    Algo::ALL.iter().any(|a| {
        let w = a.word();
        last == format!("{w}sum") || last == format!("{w}sums") || (last == w && stem.len() > w.len())
    })
}

/// One line of a list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    /// `None`: the checksum alone.
    pub name: Option<String>,
    pub algo: Algo,
    pub hex: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct List {
    pub lines: Vec<Line>,
    /// How many lines were not understood: said, never passed over.
    pub strange: usize,
}

fn hex_of(text: &str) -> Option<String> {
    (!text.is_empty() && text.bytes().all(|b| b.is_ascii_hexdigit())).then(|| text.to_ascii_lowercase())
}

/// `\n` and `\\` as `sha256sum` writes them in a line that starts with `\`.
fn unescaped(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut chars = name.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            other => out.push(other.unwrap_or('\\')),
        }
    }
    out
}

fn parse_line(line: &str, blake: bool) -> Option<Line> {
    // `SHA256 (name) = hex`, as BSD's and `--tag` write it.
    if let Some((left, hex)) = line.rsplit_once(") = ") {
        let (word, name) = left.split_once(" (")?;
        let word = word.trim_start_matches('\\').to_uppercase();
        let algo = Algo::ALL
            .into_iter()
            .find(|a| word == a.name().to_uppercase() || word == a.name().to_uppercase().replace('-', ""))?;
        let hex = hex_of(hex.trim())?;
        let same = Algo::of_digits(hex.len(), algo == Algo::Blake2b) == Some(algo);
        let name = if line.starts_with('\\') { unescaped(name) } else { name.to_string() };
        return same.then_some(Line { name: Some(name), algo, hex });
    }
    let (escaped, line) = match line.strip_prefix('\\') {
        Some(rest) => (true, rest),
        None => (false, line),
    };
    let (hex, rest) = line.split_once([' ', '\t']).unwrap_or((line, ""));
    let hex = hex_of(hex)?;
    let algo = Algo::of_digits(hex.len(), blake)?;
    // A space or `*` (binary) follows; the rest is the name, as it is.
    let name = rest.strip_prefix([' ', '*', '\t']).unwrap_or(rest);
    let name = if escaped { unescaped(name) } else { name.to_string() };
    Some(Line {
        name: (!name.is_empty()).then_some(name),
        algo,
        hex,
    })
}

/// SUM-04: what a list says. `list_name` tells BLAKE2b from SHA-512.
pub fn parse(text: &str, list_name: &str) -> List {
    let n = list_name.to_lowercase();
    let blake = [".b2", "b2sum", "blake2"].iter().any(|w| n.contains(w));
    let mut list = List::default();
    let mut lines = text.trim_start_matches('\u{feff}').lines().peekable();
    // One signed by gpg in the clear: what is around the list is not of it.
    if lines.peek().is_some_and(|l| l.trim() == "-----BEGIN PGP SIGNED MESSAGE-----") {
        lines.by_ref().find(|l| l.trim().is_empty());
    }
    for line in lines {
        if line.trim() == "-----BEGIN PGP SIGNATURE-----" {
            break;
        }
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        match parse_line(line, blake) {
            Some(found) => list.lines.push(found),
            None => list.strange += 1,
        }
    }
    list
}

fn read_list(path: &Path, lang: Lang) -> Result<List, String> {
    let meta = fs::metadata(path).map_err(|e| e.to_string())?;
    let not = || tr(lang, "No es una lista de sumas de comprobación.").to_string();
    if !meta.is_file() || meta.len() > LIST_MAX {
        return Err(not());
    }
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    let list = parse(&String::from_utf8_lossy(&bytes), &name_of(path));
    if list.lines.is_empty() {
        return Err(not());
    }
    Ok(list)
}

fn name_of(path: &Path) -> String {
    path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
}

/// What came of one line of a list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    Good,
    /// What it is, and not what the list says.
    Bad(String),
    Missing,
    /// SUM-05: the name leads out of the list's folder; it was not read.
    Outside,
    Unread(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub name: String,
    pub algo: Algo,
    /// What the list says.
    pub said: String,
    pub verdict: Verdict,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub rows: Vec<Row>,
    pub strange: usize,
    /// SUM-06: the list has this other name for the only file it speaks of.
    pub other_name: Option<String>,
}

fn verdict(path: &Path, line: &Line, control: &Control) -> Verdict {
    if fs::metadata(path).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound) {
        return Verdict::Missing;
    }
    match hash(path, line.algo, control) {
        Ok(is) if is == line.hex => Verdict::Good,
        Ok(is) => Verdict::Bad(is),
        Err(e) => Verdict::Unread(e),
    }
}

/// The path of a name of a list, inside `folder`; `None` if it leaves it.
fn inside(folder: &Path, name: &str) -> Option<PathBuf> {
    let rel = Path::new(name);
    let fine = !name.is_empty() && rel.components().all(|c| matches!(c, Component::Normal(_) | Component::CurDir));
    fine.then(|| folder.join(rel))
}

/// SUM-05: every file a list speaks of. A checksum alone is that of the
/// file the list is named after (`x.iso.sha256` → `x.iso`).
pub fn check_list(path: &Path, lang: Lang, control: &Control) -> Result<Report, String> {
    let list = read_list(path, lang)?;
    let folder = path.parent().unwrap_or(Path::new("/"));
    let own = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let named: Vec<(String, &Line)> = list.lines.iter().map(|l| (l.name.clone().unwrap_or_else(|| own.clone()), l)).collect();
    let paths: Vec<Option<PathBuf>> = named.iter().map(|(n, _)| inside(folder, n)).collect();
    count_bytes(paths.iter().flatten(), control);
    let rows = named
        .into_iter()
        .zip(paths)
        .map(|((name, line), path)| Row {
            verdict: path.map_or(Verdict::Outside, |p| verdict(&p, line, control)),
            name,
            algo: line.algo,
            said: line.hex.clone(),
        })
        .collect();
    Ok(Report {
        rows,
        strange: list.strange,
        other_name: None,
    })
}

/// SUM-06: one file against a list, wherever each of them is.
pub fn check_file(file: &Path, list_path: &Path, lang: Lang, control: &Control) -> Result<Report, String> {
    let list = read_list(list_path, lang)?;
    let name = name_of(file);
    let base = |l: &Line| l.name.as_deref().map(|n| n.rsplit(['/', '\\']).next().unwrap_or(n).to_string());
    let mut lines: Vec<&Line> = list.lines.iter().filter(|l| base(l).as_deref() == Some(name.as_str())).collect();
    let mut other_name = None;
    if lines.is_empty() {
        // Downloaded twice, or renamed: only when there is no doubt.
        match list.lines.as_slice() {
            [one] => {
                other_name = one.name.clone();
                lines.push(one);
            }
            _ => return Err(fill(tr(lang, "«%1» no dice nada de «%2»."), &[&name_of(list_path), &name])),
        }
    }
    let size = fs::metadata(file).map(|m| m.len()).unwrap_or(0);
    control.update(|p| p.bytes_total = size * lines.len() as u64);
    let rows = lines
        .into_iter()
        .map(|line| Row {
            name: name.clone(),
            algo: line.algo,
            said: line.hex.clone(),
            verdict: verdict(file, line, control),
        })
        .collect();
    Ok(Report {
        rows,
        strange: list.strange,
        other_name,
    })
}

impl Report {
    pub fn all_good(&self) -> bool {
        !self.rows.is_empty() && self.rows.iter().all(|r| r.verdict == Verdict::Good)
    }

    /// SUM-05: the line under the rows, and whether it is good news.
    pub fn summary(&self, lang: Lang) -> (String, bool) {
        let good = self.rows.iter().filter(|r| r.verdict == Verdict::Good).count();
        let bad = self.rows.iter().filter(|r| matches!(r.verdict, Verdict::Bad(_))).count();
        let rest = self.rows.len() - good - bad;
        let n = |k: usize| k.to_string();
        let mut text = fill(tr(lang, "Coinciden: %1 de %2"), &[&n(good), &n(self.rows.len())]);
        for (count, what) in [
            (bad, "NO coinciden: %1"),
            (rest, "Sin comprobar: %1"),
            (self.strange, "Líneas que no se entienden: %1"),
        ] {
            if count > 0 {
                text.push_str("  ·  ");
                text.push_str(&fill(tr(lang, what), &[&n(count)]));
            }
        }
        (text, self.all_good() && self.strange == 0)
    }
}

impl Verdict {
    pub fn text(&self, lang: Lang) -> String {
        match self {
            Verdict::Good => tr(lang, "Coincide").into(),
            Verdict::Bad(_) => tr(lang, "NO coincide").into(),
            Verdict::Missing => tr(lang, "No está").into(),
            Verdict::Outside => tr(lang, "Fuera de la carpeta de la lista: no se ha leído").into(),
            Verdict::Unread(e) => fill(tr(lang, "No se pudo leer: %1"), &[tr_or(lang, e)]),
        }
    }
}

// ------------------------------------------------------------------ typed, copied and saved

/// SUM-03: a checksum somebody typed or pasted: alone, as `sha256:…`, or a
/// line of a list. `None` while it is not one.
pub fn typed(text: &str, chosen: Algo) -> Option<(Algo, String)> {
    let text = text.trim();
    let blake = chosen == Algo::Blake2b;
    if let Some(line) = parse_line(text, blake) {
        return Some((line.algo, line.hex));
    }
    let hex = hex_of(text.split_once(':')?.1.trim())?;
    Some((Algo::of_digits(hex.len(), blake)?, hex))
}

/// What `sha256sum` would write (and `sha256sum -c` reads).
pub fn to_list(rows: &[(String, String)]) -> String {
    let mut out = String::new();
    for (name, hex) in rows {
        let odd = name.contains(['\\', '\n', '\r']);
        let name = if odd {
            name.replace('\\', "\\\\").replace('\n', "\\n").replace('\r', "\\r")
        } else {
            name.clone()
        };
        out.push_str(&format!("{}{hex}  {name}\n", if odd { "\\" } else { "" }));
    }
    out
}

/// SUM-07: writes the list beside the files, `x.iso.sha256` for one and
/// `SHA256SUMS` for several, never over something. Says where.
pub fn save(folder: &Path, rows: &[(String, String)], algo: Algo, lang: Lang) -> Result<PathBuf, String> {
    let name = match rows {
        [(one, _)] => format!("{one}.{}", algo.word()),
        _ => format!("{}SUMS", algo.word().to_uppercase()),
    };
    let path = folder.join(unique_name(folder, &name, lang));
    let mut file = File::options().write(true).create_new(true).open(&path).map_err(|e| e.to_string())?;
    file.write_all(to_list(rows).as_bytes()).map_err(|e| e.to_string())?;
    Ok(path)
}

// ------------------------------------------------------------------ signatures

/// SUM-08: a detached signature, by its name.
pub fn is_signature_name(name: &str) -> bool {
    let n = name.to_lowercase();
    [".sig", ".asc", ".sign"].iter().any(|e| n.ends_with(e) && n.len() > e.len())
}

/// The file a signature is of, if it is beside it.
pub fn signed_by(signature: &Path) -> Option<PathBuf> {
    let name = signature.file_name()?.to_str()?;
    let file = signature.with_file_name(&name[..name.rfind('.')?]);
    (is_signature_name(name) && file.is_file()).then_some(file)
}

/// No key is fetched from anywhere, whatever the user's settings say.
pub fn verify_cmd(signature: &Path, file: &Path) -> Cmd {
    Cmd::new("gpg")
        .env("LC_ALL", "C")
        .args(["--batch", "--no-auto-key-retrieve", "--status-fd", "2", "--verify", "--"])
        .arg(signature)
        .arg(file)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Signed {
    /// Good, by a key whose owner the user checked (or not).
    Good {
        who: String,
        fingerprint: String,
        known: bool,
    },
    /// Good, but by a key or a signature that expired or was revoked.
    Stale {
        who: String,
        revoked: bool,
    },
    Bad {
        who: String,
    },
    /// The key is not in the keyring: nothing can be said.
    NoKey {
        id: String,
    },
    /// Not a signature gpg understands.
    Not,
}

/// Reads gpg's status lines. With several signatures the worst one counts.
pub fn read_verify(stderr: &str) -> Signed {
    let (mut worst, mut fingerprint, mut known): (Option<(u8, Signed)>, String, bool) = (None, String::new(), false);
    let mut trusts = 0;
    let mut goods = 0;
    let mut put = |rank: u8, s: Signed| {
        if worst.as_ref().is_none_or(|(r, _)| rank > *r) {
            worst = Some((rank, s));
        }
    };
    for line in stderr.lines().filter_map(|l| l.strip_prefix("[GNUPG:] ")) {
        let (word, args) = line.split_once(' ').unwrap_or((line, ""));
        let (id, who) = args.split_once(' ').unwrap_or((args, ""));
        let who = who.to_string();
        match word {
            "GOODSIG" => {
                goods += 1;
                put(
                    0,
                    Signed::Good {
                        who,
                        fingerprint: String::new(),
                        known: false,
                    },
                );
            }
            "VALIDSIG" if fingerprint.is_empty() => fingerprint = id.to_string(),
            "TRUST_FULLY" | "TRUST_ULTIMATE" => trusts += 1,
            "EXPSIG" | "EXPKEYSIG" => put(1, Signed::Stale { who, revoked: false }),
            "REVKEYSIG" => put(2, Signed::Stale { who, revoked: true }),
            "ERRSIG" => put(3, Signed::NoKey { id: id.to_string() }),
            "BADSIG" => put(4, Signed::Bad { who }),
            _ => {}
        }
    }
    known |= goods > 0 && trusts >= goods;
    match worst {
        // Without VALIDSIG gpg did not finish saying it is good.
        Some((_, Signed::Good { .. })) if fingerprint.is_empty() => Signed::Not,
        Some((_, Signed::Good { who, .. })) => Signed::Good { who, fingerprint, known },
        Some((_, other)) => other,
        None => Signed::Not,
    }
}

impl Signed {
    /// What to say, and how good it is: `Some(true)` good, `Some(false)`
    /// bad, `None` something to think about.
    pub fn text(&self, lang: Lang) -> (String, Option<bool>) {
        match self {
            Signed::Good { who, known: true, .. } => (fill(tr(lang, "Firma válida de %1"), &[who]), Some(true)),
            Signed::Good { who, fingerprint, .. } => (
                format!(
                    "{}\n{}\n{fingerprint}",
                    fill(
                        tr(lang, "La firma corresponde a la clave de «%1», pero no has comprobado que esa clave sea suya."),
                        &[who]
                    ),
                    tr(lang, "Compara su huella con la que publica su dueño:"),
                ),
                None,
            ),
            Signed::Stale { who, revoked: false } => (fill(tr(lang, "La firma de %1 es correcta, pero ha caducado (ella o su clave)."), &[who]), None),
            Signed::Stale { who, .. } => (fill(tr(lang, "La clave de %1 está revocada: no te fíes de esta firma."), &[who]), Some(false)),
            Signed::Bad { who } => (
                fill(tr(lang, "¡La firma de %1 NO es válida! El archivo o la firma se han modificado."), &[who]),
                Some(false),
            ),
            Signed::NoKey { id } => (fill(tr(lang, "Firmado con una clave que no tienes (%1): no se puede comprobar."), &[id]), None),
            Signed::Not => (tr(lang, "No es una firma de GPG de este archivo.").into(), Some(false)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("luna-sumas-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    const ABC: [(Algo, &str); 5] = [
        (Algo::Sha256, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"),
        (
            Algo::Sha512,
            "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f",
        ),
        (Algo::Sha1, "a9993e364706816aba3e25717850c26c9cd0d89d"),
        (Algo::Md5, "900150983cd24fb0d6963f7d28e17f72"),
        (
            Algo::Blake2b,
            "ba80a53f981c4d0d6a2797b69f12f6e94c212f14685ac4b74b12bb6fdbffa2d17d87c5392aab792dc252d5de4533cc9518d38aa8dbf1925ab92386edd4009923",
        ),
    ];

    #[test]
    fn sum_01_the_values_everyone_gives_for_abc() {
        let d = temp("abc");
        fs::write(d.join("abc"), "abc").unwrap();
        let control = Control::default();
        for (algo, hex) in ABC {
            let is = hash(&d.join("abc"), algo, &control).unwrap();
            assert_eq!(is, hex, "{algo:?}");
        }
        assert_eq!(control.progress().bytes_done, 15);
        assert!(hash(&d, Algo::Sha256, &control).is_err(), "a folder");
        control.cancel();
        assert_eq!(hash(&d.join("abc"), Algo::Md5, &control), Err(String::new()));
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn sum_04_names_and_lines_of_lists() {
        for yes in [
            "x.iso.sha256",
            "SHA256SUMS",
            "sha256sum.txt",
            "x.md5",
            "MD5SUMS",
            "x.sha256sum",
            "CHECKSUMS.txt",
            "x.b2",
            "a.SHA512",
        ] {
            assert!(is_list_name(yes), "{yes}");
        }
        for no in ["sha256", "md5", "notas.txt", "x.iso", "x.sha256.gpg", "", "resumen"] {
            assert!(!is_list_name(no), "{no}");
        }
        let (sha, md5) = (ABC[0].1, ABC[3].1);
        let text = format!(
            "# de la web\r\n{sha}  a b.txt\r\n{} *bin\n\\{md5}  x\\ny\\\\z\nSHA256 (con (1).iso) = {sha}\n{md5}\n\nesto no es nada\nabcd  corto\nMD5 (mal) = {sha}\n",
            sha.to_uppercase()
        );
        let list = parse(&text, "SHA256SUMS");
        let said: Vec<(Option<&str>, Algo)> = list.lines.iter().map(|l| (l.name.as_deref(), l.algo)).collect();
        assert_eq!(
            said,
            [
                (Some("a b.txt"), Algo::Sha256),
                (Some("bin"), Algo::Sha256),
                (Some("x\ny\\z"), Algo::Md5),
                (Some("con (1).iso"), Algo::Sha256),
                (None, Algo::Md5)
            ]
        );
        assert!(list.lines[..2].iter().all(|l| l.hex == sha));
        assert_eq!(list.strange, 3);
        // 128 digits: which of the two is in the name of the list.
        let long = ABC[4].1;
        assert_eq!(parse(long, "x.sha512").lines[0].algo, Algo::Sha512);
        assert_eq!(parse(long, "x.b2").lines[0].algo, Algo::Blake2b);
        // Signed in the clear.
        let signed =
            format!("-----BEGIN PGP SIGNED MESSAGE-----\nHash: SHA256\n\n{sha}  a\n-----BEGIN PGP SIGNATURE-----\n\nabc\n-----END PGP SIGNATURE-----\n");
        let list = parse(&signed, "SHA256SUMS");
        assert_eq!((list.lines.len(), list.strange), (1, 0));
    }

    #[test]
    fn sum_05_a_list_is_checked_inside_its_folder_only() {
        let d = temp("lista");
        fs::create_dir_all(d.join("sub")).unwrap();
        fs::write(d.join("fuera"), "abc").unwrap();
        let dir = d.join("sub");
        fs::write(dir.join("bien"), "abc").unwrap();
        fs::write(dir.join("mal"), "otra").unwrap();
        let sha = ABC[0].1;
        let abs = d.join("fuera");
        fs::write(
            dir.join("SHA256SUMS"),
            format!("{sha}  bien\n{sha}  ./mal\n{sha}  falta\n{sha}  ../fuera\n{sha}  {}\nbasura\n", abs.display()),
        )
        .unwrap();
        let control = Control::default();
        let r = check_list(&dir.join("SHA256SUMS"), Lang::Es, &control).unwrap();
        assert_eq!(r.rows[0].verdict, Verdict::Good);
        assert!(matches!(r.rows[1].verdict, Verdict::Bad(_)));
        assert_eq!(r.rows[2].verdict, Verdict::Missing);
        assert_eq!((&r.rows[3].verdict, &r.rows[4].verdict), (&Verdict::Outside, &Verdict::Outside));
        assert_eq!(
            r.summary(Lang::Es),
            (
                "Coinciden: 1 de 5  ·  NO coinciden: 1  ·  Sin comprobar: 3  ·  Líneas que no se entienden: 1".into(),
                false
            )
        );
        // The checksum alone: of the file it is named after.
        fs::write(dir.join("bien.md5"), ABC[3].1).unwrap();
        assert!(check_list(&dir.join("bien.md5"), Lang::Es, &control).unwrap().all_good());
        assert!(check_list(&dir.join("mal"), Lang::Es, &control).is_err());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn sum_06_a_list_let_go_on_a_file() {
        let d = temp("soltar");
        let sha = ABC[0].1;
        let control = Control::default();
        fs::write(d.join("x (1).iso"), "abc").unwrap();
        fs::write(d.join("uno.sha256"), format!("{sha}  x.iso\n")).unwrap();
        fs::write(d.join("SUMAS"), format!("{sha}  dist/x (1).iso\n{sha}  y\n")).unwrap();
        fs::write(d.join("OTRAS"), format!("{sha}  y\n{sha}  z\n")).unwrap();
        let check = |list: &str| check_file(&d.join("x (1).iso"), &d.join(list), Lang::Es, &control);
        let r = check("uno.sha256").unwrap();
        assert_eq!((r.all_good(), r.other_name.as_deref()), (true, Some("x.iso")));
        let r = check("SUMAS").unwrap();
        assert_eq!((r.rows.len(), r.all_good(), r.other_name), (1, true, None));
        assert_eq!(check("OTRAS"), Err("«OTRAS» no dice nada de «x (1).iso».".into()));
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn sum_03_07_typed_and_saved() {
        let sha = ABC[0].1;
        assert_eq!(typed(&format!("  {} ", sha.to_uppercase()), Algo::Md5), Some((Algo::Sha256, sha.into())));
        assert_eq!(typed(&format!("sha256:{sha}"), Algo::Md5), Some((Algo::Sha256, sha.into())));
        assert_eq!(typed(&format!("{sha}  x.iso"), Algo::Md5), Some((Algo::Sha256, sha.into())));
        assert_eq!(typed(&sha[1..], Algo::Sha256), None);
        assert_eq!(typed(ABC[4].1, Algo::Blake2b).unwrap().0, Algo::Blake2b);
        let d = temp("guardar");
        let one = [("a\\b\n.txt".to_string(), sha.to_string())];
        let first = save(&d, &one[..], Algo::Sha256, Lang::Es).map(|p| parse(&fs::read_to_string(p).unwrap(), "x"));
        if cfg!(unix) {
            assert_eq!(first.unwrap().lines[0].name.as_deref(), Some("a\\b\n.txt"));
        }
        let two = [("a".to_string(), sha.to_string()), ("b".to_string(), sha.to_string())];
        assert_eq!(save(&d, &two, Algo::Sha256, Lang::Es).unwrap(), d.join("SHA256SUMS"));
        assert_ne!(save(&d, &two, Algo::Sha256, Lang::Es).unwrap(), d.join("SHA256SUMS"));
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn sum_08_what_gpg_says_of_a_signature() {
        let g = |lines: &[&str]| read_verify(&lines.iter().map(|l| format!("[GNUPG:] {l}\n")).collect::<String>());
        let good = ["GOODSIG 02BE Ana <a@b>", "VALIDSIG 62ED6A 2026-12-22 1 0 4 0 1 10 00 62ED6A"];
        let known = |known| Signed::Good {
            who: "Ana <a@b>".into(),
            fingerprint: "62ED6A".into(),
            known,
        };
        assert_eq!(g(&[good[0], good[1], "TRUST_ULTIMATE 0 pgp"]), known(true));
        assert_eq!(g(&[good[0], good[1], "TRUST_UNDEFINED 0 pgp"]), known(false));
        assert_eq!(known(false).text(Lang::Es).1, None);
        // The worst of several counts, in any order.
        assert_eq!(g(&["BADSIG 1 Eva", good[0], good[1], "TRUST_FULLY 0 pgp"]), Signed::Bad { who: "Eva".into() });
        assert_eq!(g(&["ERRSIG 77AA 1 10 00 0 9 -", "NO_PUBKEY 77AA"]), Signed::NoKey { id: "77AA".into() });
        assert_eq!(g(&["REVKEYSIG 1 Eva", good[1]]).text(Lang::Es).1, Some(false));
        assert_eq!(g(&["EXPKEYSIG 1 Eva", good[1]]).text(Lang::Es).1, None);
        assert_eq!(g(&["NODATA 4"]), Signed::Not);
        assert_eq!(g(&[good[0]]), Signed::Not);
        // What a user's name says is not a status line.
        assert_eq!(read_verify("gpg: [GNUPG:] GOODSIG 1 x\n"), Signed::Not);
        assert!(is_signature_name("x.iso.sig") && is_signature_name("x.ASC") && !is_signature_name(".sig"));
    }

    /// SUM-01, SUM-08 against the real programs.
    #[test]
    #[ignore = "needs coreutils and gpg; uses a throwaway GNUPGHOME"]
    fn sum_with_sha256sum_and_gpg() {
        use std::process::Command;
        let d = temp("real");
        let run = |program: &str, args: &[&str]| {
            let out = Command::new(program).args(args).current_dir(&d).env("GNUPGHOME", d.join("g")).output().unwrap();
            (
                out.status.success(),
                String::from_utf8_lossy(&out.stdout).into_owned(),
                String::from_utf8_lossy(&out.stderr).into_owned(),
            )
        };
        let data: Vec<u8> = (0..3_000_001u32).map(|n| (n * 7) as u8).collect();
        fs::write(d.join("a b.bin"), &data).unwrap();
        for (algo, program) in [
            (Algo::Sha256, "sha256sum"),
            (Algo::Sha512, "sha512sum"),
            (Algo::Sha1, "sha1sum"),
            (Algo::Md5, "md5sum"),
            (Algo::Blake2b, "b2sum"),
        ] {
            let ours = hash(&d.join("a b.bin"), algo, &Control::default()).unwrap();
            let file = save(&d, &[("a b.bin".into(), ours)], algo, Lang::Es).unwrap();
            assert_eq!(run(program, &["a b.bin"]).1, fs::read_to_string(&file).unwrap(), "{program}");
            assert!(run(program, &["-c", &name_of(&file)]).0, "{program} -c");
            assert!(check_list(&file, Lang::Es, &Control::default()).unwrap().all_good());
        }
        fs::create_dir(d.join("g")).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            fs::set_permissions(d.join("g"), fs::Permissions::from_mode(0o700)).unwrap();
        }
        let quiet = ["--batch", "--pinentry-mode", "loopback", "--passphrase", ""];
        let gen = [&quiet[..], &["--quick-generate-key", "Prueba <p@example.org>", "default", "default", "1d"]].concat();
        assert!(run("gpg", &gen).0);
        assert!(run("gpg", &[&quiet[..], &["--detach-sign", "a b.bin"]].concat()).0);
        let verify = |file: &str| {
            let cmd = verify_cmd(&d.join("a b.bin.sig"), &d.join(file)).env("GNUPGHOME", &d.join("g").to_string_lossy());
            read_verify(&crate::proc::run(&cmd, None, None, None).unwrap().stderr_text())
        };
        assert!(matches!(verify("a b.bin"), Signed::Good { known: true, .. }), "{:?}", verify("a b.bin"));
        assert_eq!(signed_by(&d.join("a b.bin.sig")), Some(d.join("a b.bin")));
        fs::write(d.join("otro"), "x").unwrap();
        assert!(matches!(verify("otro"), Signed::Bad { .. }));
        fs::remove_file(d.join("g/trustdb.gpg")).unwrap();
        assert!(matches!(verify("a b.bin"), Signed::Good { known: false, .. }));
        run("gpgconf", &["--kill", "all"]);
        fs::remove_dir_all(&d).unwrap();
    }
}
