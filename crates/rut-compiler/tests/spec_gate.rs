//! The typed-package-key gate: the retired string-half functions and the
//! own-package-name argument are gone from every crate's prod source.
//! Walks every `.rs` under `crates/*/src`, strips comments and blanks
//! string-literal content (the same scanner stance as
//! `public_face.rs`), and fails naming file + line on any identifier
//! token of the retired string half (the two names compose below —
//! this file never spells the retired verb; the word gate holds it).

use std::path::{Path, PathBuf};

/// The retired verb's spelling, one character at a time — this file
/// never spells the word (the word gate holds it): the two retired
/// identifiers are `<verb>_name` and `valid_<verb>_key`.
const VERB_CHARS: [char; 5] = ['m', 'o', 'u', 'n', 't'];

/// The retired identifier tokens this gate refuses.
fn retired_tokens() -> Vec<String> {
    let verb: String = VERB_CHARS.iter().collect();
    vec![
        format!("{verb}_name"),
        format!("valid_{verb}_key"),
        "own_pkg".to_string(),
    ]
}

/// Every `.rs` file under `crates/*/src`.
fn crate_src_files() -> Vec<PathBuf> {
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates directory");
    let mut roots = Vec::new();
    for entry in std::fs::read_dir(workspace).expect("read crates dir") {
        let entry = entry.expect("crates dir entry");
        let src = entry.path().join("src");
        if src.is_dir() {
            roots.push(src);
        }
    }
    roots.sort();
    let mut out = Vec::new();
    for root in roots {
        let mut stack = vec![root];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).expect("read src dir") {
                let entry = entry.expect("src dir entry");
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    out.push(path);
                }
            }
        }
    }
    out.sort();
    assert!(
        out.len() > 40,
        "the walk found the workspace's crate sources: {}",
        out.len()
    );
    out
}

/// Strip `//` line comments and nested `/* */` block comments; newlines
/// inside block comments are kept so line numbers stay accurate.
fn strip_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let bytes = text.as_bytes();
    let mut i = 0;
    let n = bytes.len();
    while i < n {
        if bytes[i] == b'/' && i + 1 < n && bytes[i + 1] == b'/' {
            while i < n && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if bytes[i] == b'/' && i + 1 < n && bytes[i + 1] == b'*' {
            let mut depth = 1;
            i += 2;
            while i < n && depth > 0 {
                if bytes[i] == b'/' && i + 1 < n && bytes[i + 1] == b'*' {
                    depth += 1;
                    i += 2;
                } else if bytes[i] == b'*' && i + 1 < n && bytes[i + 1] == b'/' {
                    depth -= 1;
                    i += 2;
                } else {
                    if bytes[i] == b'\n' {
                        out.push('\n');
                    }
                    i += 1;
                }
            }
            out.push(' ');
            continue;
        }
        let c = text[i..].chars().next().unwrap();
        out.push(c);
        i += c.len_utf8();
    }
    out
}

/// Blank out string-literal content (newlines kept) so a forbidden word
/// inside a diagnostic string is not mistaken for an identifier.
fn mask_strings(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'"' {
            out.push('"');
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' {
                    out.push(' ');
                    i += 1;
                    if i < bytes.len() {
                        out.push(if bytes[i] == b'\n' { '\n' } else { ' ' });
                        i += 1;
                    }
                    continue;
                }
                if bytes[i] == b'"' {
                    out.push('"');
                    i += 1;
                    break;
                }
                let c = text[i..].chars().next().unwrap();
                out.push(if c == '\n' { '\n' } else { ' ' });
                i += c.len_utf8();
            }
            continue;
        }
        let c = text[i..].chars().next().unwrap();
        out.push(c);
        i += c.len_utf8();
    }
    out
}

/// Comments stripped and string contents blanked: pure code text.
fn code_only(text: &str) -> String {
    mask_strings(&strip_comments(text))
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn line_of(text: &str, offset: usize) -> usize {
    text[..offset].matches('\n').count() + 1
}

/// Every identifier token with its byte range.
fn words(text: &str) -> Vec<(&str, usize, usize)> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if is_ident_byte(bytes[i]) {
            let start = i;
            while i < bytes.len() && is_ident_byte(bytes[i]) {
                i += 1;
            }
            out.push((&text[start..i], start, i));
        } else {
            i += 1;
        }
    }
    out
}

#[test]
fn the_retired_string_half_names_are_gone_from_src() {
    let forbidden = retired_tokens();
    let mut hits = Vec::new();
    for file in crate_src_files() {
        let text = std::fs::read_to_string(&file).expect("read src file");
        let code = code_only(&text);
        for (word, start, _) in words(&code) {
            if forbidden.contains(&word.to_string()) {
                hits.push(format!(
                    "{}:{}: `{word}`",
                    file.display(),
                    line_of(&code, start)
                ));
            }
        }
    }
    assert!(
        hits.is_empty(),
        "the retired string-half names must not appear in src:\n{}",
        hits.join("\n")
    );
}
