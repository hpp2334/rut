//! The parsed-once law's mechanical gate: the package model parses each
//! module file once, and `rut-compiler/src` never parses source at all.
//! The gate walks `src/` at test time, strips comments and blanks string
//! literals (the same scanner stance as `purity_gate.rs`), and asserts the
//! compiler source spells no parse entry and no retired input/loader row.

use std::path::{Path, PathBuf};

/// Tokens that must not appear in `rut-compiler/src`: the compiler borrows
/// parsed docs through `PackageInput`, it never parses or stages.
const FORBIDDEN: [&str; 8] = [
    "Doc::parse(",
    "parse_with_recover(",
    "StagedPkg",
    "ModuleSource",
    "stage_children(",
    "SpecLookup",
    "MidMiss",
    "parse_doc(",
];

/// Every `.rs` file under the crate's `src/`.
fn src_files() -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut out = Vec::new();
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
    out.sort();
    assert!(out.len() > 20, "the walk found the crate's modules");
    out
}

/// Strip line comments and block comments; blank string literals (their
/// content is data, not code — a parse token in a string is no parse).
fn strip(text: &str) -> String {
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
                    i += 1;
                }
            }
            out.push(' ');
            continue;
        }
        if bytes[i] == b'"' {
            out.push('"');
            i += 1;
            while i < n {
                if bytes[i] == b'\\' {
                    i += 2;
                    continue;
                }
                let c = text[i..].chars().next().unwrap();
                i += c.len_utf8();
                if c == '"' {
                    break;
                }
            }
            out.push('"');
            continue;
        }
        let c = text[i..].chars().next().unwrap();
        out.push(c);
        i += c.len_utf8();
    }
    out
}

#[test]
fn a_file_is_parsed_once_in_the_package_model_never_in_the_compiler() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut hits = Vec::new();
    for path in src_files() {
        let rel = path
            .strip_prefix(&root)
            .expect("under src/")
            .to_string_lossy()
            .replace('\\', "/");
        let text = strip(&std::fs::read_to_string(&path).expect("read source"));
        for token in FORBIDDEN {
            if text.contains(token) {
                hits.push(format!("{rel}: `{token}`"));
            }
        }
    }
    assert!(
        hits.is_empty(),
        "the compiler parses/stages nothing — the package model owns every parse:\n{}",
        hits.join("\n")
    );
}
