//! The parsed-once law's mechanical gate: a file is parsed ONCE, when
//! its package is compiled (`Compiler::compile` or the `host_rows`
//! demand query). In `rut-compiler/src` the only parse entries are the
//! compile's one-shot parse (`Doc::parse` in `session/files.rs` — ONE
//! parse per module file of a staged package per compile/query, into
//! the package's own table) and the loader's edge discovery
//! (`parse_with_recover` in `mods/edges.rs` — the `mod NAME;` walk that
//! runs before any compile exists, a different lane). Every other lane
//! reads the parsed map.
//! The gate walks `src/` at test time,
//! strips comments and blanks string literals (the same scanner stance
//! as `purity_gate.rs`), and asserts each parse token appears only
//! where it is allowed, and that the staged row vocabulary stays in
//! its own homes — a lane that never holds a staged package cannot
//! copy its texts.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Each parse token and the files allowed to spell it (crate-relative,
/// `/`-separated). A new lane that needs a tree READS the loaded
/// module-file map; adding a row here is a law change, not a fix.
const ALLOWED: [(&str, &[&str]); 2] = [
    ("Doc::parse(", &["session/files.rs"]),
    ("parse_with_recover(", &["mods/edges.rs"]),
];

/// The staged row vocabulary's homes (crate-relative): [`StagedPkg`]
/// (the compile's input) and [`ModuleSource`] (its rows) are spelled
/// only where they are defined, consumed, or re-exported — no lane
/// outside the compile's package load holds a staged package, so no
/// lane can copy its texts.
const ONLY_IN: [(&str, &[&str]); 2] = [
    (
        "StagedPkg",
        &["session/load.rs", "session/mod.rs", "lib.rs"],
    ),
    (
        "ModuleSource",
        &[
            "mods/mod.rs",
            "mods/edges.rs",
            "session/files.rs",
            "session/load.rs",
            "lib.rs",
        ],
    ),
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
fn a_file_is_parsed_once_when_its_package_compiles() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut hits: BTreeMap<&str, Vec<String>> = ALLOWED
        .iter()
        .chain(ONLY_IN.iter())
        .map(|(t, _)| (*t, Vec::new()))
        .collect();
    for path in src_files() {
        let rel = path
            .strip_prefix(&root)
            .expect("under src/")
            .to_string_lossy()
            .replace('\\', "/");
        let text = strip(&std::fs::read_to_string(&path).expect("read source"));
        for (token, _) in ALLOWED.iter().chain(ONLY_IN.iter()) {
            if text.contains(token) {
                hits.get_mut(token)
                    .expect("a listed token")
                    .push(rel.clone());
            }
        }
    }
    for (token, allowed) in ALLOWED.iter().chain(ONLY_IN.iter()) {
        let mut found = hits[token].clone();
        found.sort();
        let mut want: Vec<&str> = allowed.to_vec();
        want.sort();
        assert_eq!(
            found, want,
            "`{token}` is spelled outside its home — a lane that needs a tree reads the loaded map"
        );
    }
}
