//! The test-home law's mechanical gate: no test code under `src/` in
//! any rut-* crate. The gate walks every `crates/rut-*/src/**/*.rs`,
//! strips `//` line comments and nested `/* */` block comments (string
//! literals KEPT — a hit inside a string is a real hit, the purity
//! stance), and asserts the remaining text spells neither `#[test]` nor
//! `#[cfg(test)]`. It also asserts no path under any `src/` is a
//! `tests/` directory or a `tests.rs` file. The sanctioned
//! test-adjacent spelling is `#[cfg(feature = "test-internal")]` (the
//! facade declaration and the in-module doors), which the gate allows.

use std::path::{Path, PathBuf};

/// The forbidden tokens: no test attribute and no cfg(test) gate may
/// appear in prod text of any rut-* crate.
const FORBIDDEN: [&str; 2] = ["#[test]", "#[cfg(test)]"];

/// Every `.rs` file under every `crates/rut-*/src/`, plus any layout
/// violations found while walking (`tests/` dirs, `tests.rs` files).
fn src_files() -> (Vec<PathBuf>, Vec<String>) {
    let crates_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("crates");
    let mut crates: Vec<PathBuf> = std::fs::read_dir(&crates_root)
        .expect("read crates dir")
        .filter_map(|entry| {
            let path = entry.expect("crates dir entry").path();
            let name = path.file_name()?.to_str()?;
            (path.is_dir() && name.starts_with("rut-")).then_some(path)
        })
        .collect();
    crates.sort();
    assert!(
        crates.len() > 5,
        "the walk found the rut-* crates: {crates:?}"
    );

    let mut files = Vec::new();
    let mut layout_hits = Vec::new();
    for crate_dir in crates {
        let src = crate_dir.join("src");
        if !src.is_dir() {
            continue;
        }
        let mut stack = vec![src];
        while let Some(dir) = stack.pop() {
            if dir.file_name().is_some_and(|name| name == "tests") {
                layout_hits.push(format!("{}: tests/ directory under src", dir.display()));
            }
            for entry in std::fs::read_dir(&dir).expect("read src dir") {
                let entry = entry.expect("src dir entry");
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    if path.file_name().is_some_and(|name| name == "tests.rs") {
                        layout_hits.push(format!("{}: tests.rs file under src", path.display()));
                    }
                    files.push(path);
                }
            }
        }
    }
    files.sort();
    (files, layout_hits)
}

/// Strip line comments and block comments — everything left is prod
/// text. String literal content is kept (a forbidden token inside a
/// string would be a real hit).
fn strip(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let bytes = text.as_bytes();
    let mut i = 0;
    let n = bytes.len();
    while i < n {
        // line comment
        if bytes[i] == b'/' && i + 1 < n && bytes[i + 1] == b'/' {
            while i < n && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        // block comment (nested, like rustc)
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
        // string literal — its content is data, not code; keep it
        // (a forbidden token inside a string would be a real hit)
        if bytes[i] == b'"' {
            out.push('"');
            i += 1;
            while i < n {
                if bytes[i] == b'\\' {
                    out.push(bytes[i] as char);
                    if i + 1 < n {
                        out.push(bytes[i + 1] as char);
                    }
                    i += 2;
                    continue;
                }
                let c = text[i..].chars().next().unwrap();
                out.push(c);
                i += c.len_utf8();
                if c == '"' {
                    break;
                }
            }
            continue;
        }
        let c = text[i..].chars().next().unwrap();
        out.push(c);
        i += c.len_utf8();
    }
    out
}

#[test]
fn the_test_home_law_holds() {
    let (files, mut hits) = src_files();
    assert!(
        files.len() > 200,
        "the walk found the workspace's src files: {}",
        files.len()
    );
    for file in &files {
        let text = std::fs::read_to_string(file).expect("read src file");
        let stripped = strip(&text);
        for token in FORBIDDEN {
            if stripped.contains(token) {
                hits.push(format!("{}: {token}", file.display()));
            }
        }
    }
    assert!(
        hits.is_empty(),
        "the test-home gate found forbidden test code under src/:\n{}",
        hits.join("\n")
    );
}
