//! The verb-per-mechanism law's mechanical gate: `ensure_*` is
//! `or_insert` — a door spelled `ensure` only makes a row STAND (the
//! first write wins) — and nothing that computes, mints or compiles is
//! spelled `ensure`. The gate walks `crates/rut-compiler/src`, strips
//! comments and blanks string literals, and asserts the set of
//! `ensure`-prefixed identifier tokens equals the or_insert doors
//! exactly: no stray door, no stale row.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// The exact `ensure*` identifier set the law allows — each one an
/// `entry(..).or_insert(..)` / `or_insert_with(..)` door.
const EXPECTED_ENSURE_NAMES: [&str; 1] = [
    "ensure_local_inst_row", // Ctx — `inst_data.entry(..).or_insert(..)`
];

/// Every distinct identifier token with the prefix `ensure`.
fn ensure_names(code: &str) -> BTreeSet<String> {
    let bytes = code.as_bytes();
    let mut out = BTreeSet::new();
    let mut i = 0;
    while i < bytes.len() {
        if !is_ident_byte(bytes[i]) {
            i += 1;
            continue;
        }
        let start = i;
        while i < bytes.len() && is_ident_byte(bytes[i]) {
            i += 1;
        }
        let word = &code[start..i];
        if word.starts_with("ensure") {
            out.insert(word.to_string());
        }
    }
    out
}

#[test]
fn ensure_is_or_insert_and_nothing_else_is_ensure() {
    let expected: BTreeSet<String> = EXPECTED_ENSURE_NAMES
        .iter()
        .map(|name| (*name).to_string())
        .collect();
    let mut seen: BTreeSet<(String, String)> = BTreeSet::new();
    for file in src_files() {
        let text = std::fs::read_to_string(&file).expect("read src file");
        for name in ensure_names(&code_only(&text)) {
            seen.insert((name, file.display().to_string()));
        }
    }
    let actual: BTreeSet<String> = seen.iter().map(|(name, _)| name.clone()).collect();
    let stray: Vec<String> = seen
        .iter()
        .filter(|(name, _)| !expected.contains(name))
        .map(|(name, file)| format!("{file}: {name}"))
        .collect();
    let stale: Vec<&String> = expected.difference(&actual).collect();
    assert!(
        stray.is_empty() && stale.is_empty(),
        "the verb-per-mechanism law: `ensure_*` is `or_insert`, nothing else is `ensure` —\n\
         stray doors (name them for their mechanism: `mint_*`, `compile*`, ..):\n{}\n\
         allowed names no longer in src (drop the row):\n{:?}",
        stray.join("\n"),
        stale
    );
}

fn src_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src")
}

fn collect_rs(dir: &Path, out: &mut Vec<PathBuf>) {
    assert!(dir.is_dir(), "directory exists: {}", dir.display());
    for entry in std::fs::read_dir(dir).expect("read src dir") {
        let entry = entry.expect("src dir entry");
        let path = entry.path();
        if path.is_dir() {
            collect_rs(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// All `.rs` files under the crate's `src/`.
fn src_files() -> Vec<PathBuf> {
    let mut out = Vec::new();
    collect_rs(&src_root(), &mut out);
    out.sort();
    assert!(
        out.len() > 20,
        "the walk found the crate's modules: {}",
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

/// Blank out string-literal content (newlines kept) so an `ensure` word
/// inside a diagnostic string is not mistaken for an identifier door.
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
