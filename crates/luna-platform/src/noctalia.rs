//! Noctalia, the desktop shell for niri and other Wayland compositors.
//!
//! Its colours reach Lana through a template, as they reach any program
//! Noctalia themes: Lana puts its template (`theme::NOCTALIA_TEMPLATE`) in
//! its own settings folder and a `[theme.templates.user.lana]` entry in
//! `~/.config/noctalia/lana.toml`; from then on Noctalia writes Lana's
//! colours (`theme::noctalia_colors_file`) on every change of its own, and
//! Lana watches that file. Only done when the «Noctalia» theme is chosen,
//! and only where Noctalia's settings folder already is.

use std::path::{Path, PathBuf};

/// The three files of the setup.
#[derive(Clone, Debug, PartialEq)]
pub struct Files {
    /// Lana's template: `<config>/lana/noctalia-template.toml`.
    pub template: PathBuf,
    /// The entry that tells Noctalia about it: `<config>/noctalia/lana.toml`.
    pub entry: PathBuf,
    /// Where Noctalia writes the colours.
    pub colors: PathBuf,
}

impl Files {
    /// Under the settings folder `config` (`~/.config`), with Noctalia
    /// writing to `colors`.
    pub fn under(config: &Path, colors: PathBuf) -> Files {
        Files {
            template: config.join("lana").join("noctalia-template.toml"),
            entry: config.join("noctalia").join("lana.toml"),
            colors,
        }
    }

    /// The user's.
    pub fn of_user() -> Option<Files> {
        Some(Files::under(&dirs::config_dir()?, luna_core::theme::noctalia_colors_file(&crate::home()?)))
    }
}

/// A TOML basic string.
fn quoted(path: &Path) -> String {
    let text = path.to_string_lossy();
    let mut out = String::from("\"");
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            c if (c as u32) < 0x20 || c == '\u{7f}' => out.push_str(&format!("\\u{:04X}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The text of `lana.toml`. The output is named by `$XDG_STATE_HOME`, which
/// Noctalia expands as Lana does (`~/.local/state` when it is not set).
pub fn entry_text(template: &Path) -> String {
    format!(
        "# Lana's «Noctalia» theme: Noctalia writes Lana's colours on every change of its own.\n\
         # Lana wrote this file; remove it, and Lana's template beside its settings, to stop.\n\
         [theme.templates.user.lana]\n\
         input_path = {}\n\
         output_path = \"$XDG_STATE_HOME/lana/noctalia/colors.toml\"\n",
        quoted(template)
    )
}

/// Writes `text` to `path` unless it already holds it: through a file
/// beside it and a rename, so Noctalia never reads half of it. Says
/// whether it wrote.
fn write_if_other(path: &Path, text: &str) -> Result<bool, String> {
    if std::fs::read_to_string(path).is_ok_and(|now| now == text) {
        return Ok(false);
    }
    let folder = path.parent().ok_or("no folder")?;
    std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    let part = folder.join(format!(".{}.part", path.file_name().unwrap_or_default().to_string_lossy()));
    std::fs::write(&part, text).map_err(|e| format!("{}: {e}", part.display()))?;
    std::fs::rename(&part, path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(true)
}

/// Puts the template and the entry in place, and the colours' folder, so
/// that it can be watched before Noctalia first writes. Nothing when
/// Noctalia's settings folder is not there. Says whether anything changed,
/// that is, whether Noctalia should be asked to write the colours now.
pub fn set_up(files: &Files, template: &str) -> Result<bool, String> {
    let Some(noctalia) = files.entry.parent() else { return Ok(false) };
    if !noctalia.is_dir() {
        return Ok(false);
    }
    let mut changed = write_if_other(&files.template, template)?;
    changed |= write_if_other(&files.entry, &entry_text(&files.template))?;
    if let Some(folder) = files.colors.parent() {
        std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    }
    Ok(changed || !files.colors.exists())
}

/// Noctalia's settings, where its font is: `config.toml`, then the one its
/// Settings window writes (`$XDG_STATE_HOME/noctalia/settings.toml`), which
/// wins.
pub fn font_files() -> Option<[PathBuf; 2]> {
    let home = crate::home()?;
    let state = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home.join(".local/state"));
    Some([dirs::config_dir()?.join("noctalia/config.toml"), state.join("noctalia/settings.toml")])
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Scratch {
            let dir = std::env::temp_dir().join(format!("lana-noctalia-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Scratch(dir)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_entry_names_the_template_and_where_to_write() {
        let text = entry_text(Path::new("/home/x/.config/lana/noctalia-template.toml"));
        assert!(text.contains("[theme.templates.user.lana]\n"), "{text}");
        assert!(text.contains("input_path = \"/home/x/.config/lana/noctalia-template.toml\"\n"));
        assert!(text.contains("output_path = \"$XDG_STATE_HOME/lana/noctalia/colors.toml\"\n"));
        // Quotes and backslashes in a path stay a valid TOML string.
        let odd = entry_text(Path::new("/a \"b\"\\c"));
        assert!(odd.contains(r#"input_path = "/a \"b\"\\c""#), "{odd}");
    }

    #[test]
    fn set_up_only_where_noctalia_is_and_only_once() {
        let s = Scratch::new("setup");
        let files = Files::under(&s.0.join("config"), s.0.join("state/lana/noctalia/colors.toml"));
        // No Noctalia: nothing written anywhere.
        assert_eq!(set_up(&files, "T"), Ok(false));
        assert!(!s.0.join("config").exists());

        std::fs::create_dir_all(s.0.join("config/noctalia")).unwrap();
        assert_eq!(set_up(&files, "T"), Ok(true));
        assert_eq!(std::fs::read_to_string(&files.template).unwrap(), "T");
        assert_eq!(std::fs::read_to_string(&files.entry).unwrap(), entry_text(&files.template));
        assert!(s.0.join("state/lana/noctalia").is_dir(), "the folder to watch");
        // Nothing new, but the colours are not written yet: ask again.
        assert_eq!(set_up(&files, "T"), Ok(true));
        std::fs::write(&files.colors, "x").unwrap();
        assert_eq!(set_up(&files, "T"), Ok(false));
        // A newer template is written over the old one.
        assert_eq!(set_up(&files, "T2"), Ok(true));
        assert_eq!(std::fs::read_to_string(&files.template).unwrap(), "T2");
        let left: Vec<_> = std::fs::read_dir(s.0.join("config/noctalia"))
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect();
        assert_eq!(left, vec![std::ffi::OsString::from("lana.toml")], "no .part left behind");
    }
}
