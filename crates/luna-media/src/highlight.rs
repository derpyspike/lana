//! Code in colour: what each piece of a code file or of a Markdown code
//! block is (a comment, a string, a keyword…), by the grammars `bat` knows
//! (syntect's, Sublime Text's format, with two-face's ~200 languages). Only
//! what the piece is comes out of here: the window paints it in its
//! theme's colours, so code follows the theme (and Noctalia).

use std::collections::HashMap;
use std::path::Path;
use std::sync::OnceLock;
use syntect::parsing::{ParseState, Scope, ScopeStack, SyntaxReference, SyntaxSet};

/// What a piece of code is, as far as its colour goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Role {
    Plain,
    Comment,
    String,
    /// `\n` inside a string and the like.
    Escape,
    Number,
    /// `true`, `None`, a character, a constant of the language.
    Constant,
    Keyword,
    Operator,
    Function,
    Type,
    /// HTML and XML tags, a Markdown heading.
    Tag,
    Attribute,
    /// What the grammar finds wrong.
    Invalid,
}

/// A run of text and what it is.
pub type Piece = (Role, String);

/// Code longer than this is coloured up to here and plain after it: the
/// grammars' regular expressions are slow on very big files.
const MAX_BYTES: usize = 256 * 1024;
const MAX_LINES: usize = 5000;
/// A line longer than this (minified code) ends the colouring.
const MAX_LINE: usize = 4000;

fn syntaxes() -> &'static SyntaxSet {
    static SET: OnceLock<SyntaxSet> = OnceLock::new();
    SET.get_or_init(two_face::syntax::extra_newlines)
}

/// The grammar for the word after a Markdown fence (`rust`, `py`,
/// `Nix`…): by a language's name or one of its extensions.
fn by_token(token: &str) -> Option<&'static SyntaxReference> {
    let token = token.trim();
    if token.is_empty() {
        return None;
    }
    let set = syntaxes();
    set.find_syntax_by_token(token)
        .or_else(|| set.syntaxes().iter().find(|s| s.name.eq_ignore_ascii_case(token)))
        .filter(|s| s.name != "Plain Text")
}

/// The grammar for a file: by its extension, its whole name (`Makefile`,
/// `Dockerfile`), then by its first line (`#!/bin/sh`).
fn by_file(path: &Path, text: &str) -> Option<&'static SyntaxReference> {
    let set = syntaxes();
    let name = path.file_name()?.to_string_lossy();
    let ext = path.extension().map(|e| e.to_string_lossy().into_owned());
    ext.as_deref()
        .and_then(|e| set.find_syntax_by_extension(e))
        .or_else(|| set.find_syntax_by_extension(&name))
        .or_else(|| set.find_syntax_by_first_line(text.lines().next().unwrap_or("")))
        .filter(|s| s.name != "Plain Text")
}

/// The role of the innermost scope that has one; the grammars name their
/// scopes by TextMate's conventions.
fn role_of(stack: &ScopeStack, cache: &mut HashMap<Scope, Option<Role>>) -> Role {
    for scope in stack.as_slice().iter().rev() {
        let role = *cache.entry(*scope).or_insert_with(|| role_of_name(&scope.build_string()));
        if let Some(role) = role {
            return role;
        }
    }
    Role::Plain
}

fn role_of_name(name: &str) -> Option<Role> {
    // The most particular first: `constant.character.escape` before
    // `constant`, `keyword.operator` before `keyword`.
    const BY_PREFIX: &[(&str, Role)] = &[
        ("invalid", Role::Invalid),
        ("comment", Role::Comment),
        ("punctuation.definition.comment", Role::Comment),
        ("constant.character.escape", Role::Escape),
        ("string.regexp", Role::Escape),
        ("string", Role::String),
        ("punctuation.definition.string", Role::String),
        ("constant.numeric", Role::Number),
        ("constant", Role::Constant),
        ("support.constant", Role::Constant),
        ("keyword.operator", Role::Operator),
        ("keyword", Role::Keyword),
        ("storage.type", Role::Keyword),
        ("storage.modifier", Role::Keyword),
        ("storage", Role::Keyword),
        ("entity.name.function", Role::Function),
        ("support.function", Role::Function),
        ("variable.function", Role::Function),
        ("meta.function-call.identifier", Role::Function),
        ("entity.name.type", Role::Type),
        ("entity.name.class", Role::Type),
        ("entity.name.struct", Role::Type),
        ("entity.name.enum", Role::Type),
        ("entity.name.trait", Role::Type),
        ("entity.other.inherited-class", Role::Type),
        ("support.type", Role::Type),
        ("support.class", Role::Type),
        ("entity.name.tag", Role::Tag),
        ("markup.heading", Role::Tag),
        ("entity.other.attribute-name", Role::Attribute),
        ("variable.language", Role::Constant),
        ("markup.inserted", Role::String),
        ("markup.deleted", Role::Invalid),
        ("markup.raw", Role::String),
        ("entity.name.section", Role::Tag),
        ("meta.mapping.key", Role::Attribute),
    ];
    BY_PREFIX
        .iter()
        .find(|(prefix, _)| name == *prefix || name.strip_prefix(prefix).is_some_and(|rest| rest.starts_with('.')))
        .map(|(_, role)| *role)
}

/// The pieces of `text` by `syntax`; consecutive ones of the same role are
/// one. What follows the limits is one plain piece.
fn colour(text: &str, syntax: &SyntaxReference) -> Vec<Piece> {
    let set = syntaxes();
    let mut state = ParseState::new(syntax);
    let mut stack = ScopeStack::new();
    let mut cache = HashMap::new();
    let mut out: Vec<Piece> = Vec::new();
    let push = |out: &mut Vec<Piece>, role: Role, s: &str| {
        if s.is_empty() {
            return;
        }
        match out.last_mut() {
            Some((r, t)) if *r == role => t.push_str(s),
            _ => out.push((role, s.to_string())),
        }
    };
    let mut done = 0;
    for (n, line) in syntect::util::LinesWithEndings::from(text).enumerate() {
        if n >= MAX_LINES || done + line.len() > MAX_BYTES || line.len() > MAX_LINE {
            break;
        }
        let Ok(ops) = state.parse_line(line, set) else { break };
        let mut last = 0;
        let mut broken = false;
        for (at, op) in ops {
            let at = at.min(line.len());
            if at > last {
                push(&mut out, role_of(&stack, &mut cache), &line[last..at]);
                last = at;
            }
            if stack.apply(&op).is_err() {
                broken = true;
                break;
            }
        }
        if broken {
            break;
        }
        push(&mut out, role_of(&stack, &mut cache), &line[last..]);
        done += line.len();
    }
    push(&mut out, Role::Plain, &text[done..]);
    out
}

/// A Markdown code block in colour, by the word after its fence; `None`
/// when no grammar knows it.
pub fn code_block(text: &str, lang: &str) -> Option<Vec<Piece>> {
    by_token(lang).map(|s| colour(text, s))
}

/// A code file in colour (`text` is what the preview read of it); `None`
/// when it is no language a grammar knows (plain text, a log…).
pub fn file(path: &Path, text: &str) -> Option<Vec<Piece>> {
    by_file(path, text).map(|s| colour(text, s))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roles(pieces: &[Piece], role: Role) -> Vec<&str> {
        pieces.iter().filter(|(r, _)| *r == role).map(|(_, t)| t.trim()).collect()
    }

    #[test]
    fn prv_60_code_in_colour() {
        let rust = "// hola\nfn main() {\n    let n = 42;\n    println!(\"a\\n\");\n}\n";
        let p = code_block(rust, "rust").unwrap();
        // Nothing is lost or moved.
        assert_eq!(p.iter().map(|(_, t)| t.as_str()).collect::<String>(), rust);
        assert!(roles(&p, Role::Comment).iter().any(|t| t.contains("hola")), "{p:?}");
        assert!(roles(&p, Role::Keyword).contains(&"fn"), "{p:?}");
        assert!(roles(&p, Role::Number).contains(&"42"), "{p:?}");
        assert!(roles(&p, Role::Escape).contains(&"\\n"), "{p:?}");
        assert!(roles(&p, Role::Function).contains(&"main"), "{p:?}");
        // Names of languages and extensions, in any case; what is unknown, none.
        for lang in ["py", "Python", "nix", "toml", "sh", "ts", "Dockerfile"] {
            assert!(code_block("x = 1\n", lang).is_some(), "{lang}");
        }
        assert!(code_block("x", "").is_none());
        assert!(code_block("x", "no-such-language").is_none());
        assert!(code_block("x", "text").is_none());
    }

    #[test]
    fn prv_60_files_by_name_and_first_line() {
        assert!(file(Path::new("/x/flake.nix"), "{ }\n").is_some());
        assert!(file(Path::new("/x/Makefile"), "all:\n\techo\n").is_some());
        assert!(file(Path::new("/x/arranca"), "#!/bin/sh\necho hola\n").is_some());
        assert!(file(Path::new("/x/notas.txt"), "hola\n").is_none());
        assert!(file(Path::new("/x/sin-nada"), "hola\n").is_none());
    }

    #[test]
    fn prv_60_big_code_is_coloured_only_at_the_start() {
        let line = format!("let a = \"{}\";\n", "x".repeat(MAX_LINE));
        let text = format!("let n = 1;\n{line}let m = 2;\n");
        let p = file(Path::new("/x/a.js"), &text).unwrap();
        assert_eq!(p.iter().map(|(_, t)| t.as_str()).collect::<String>(), text);
        // From the long line on, one plain piece.
        let (role, last) = p.last().unwrap();
        assert!(*role == Role::Plain && last.ends_with(&text[11..]), "{role:?} {}", last.len());
    }
}
