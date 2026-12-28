//! The no-test-only-prod law's mechanical gate: production source in
//! every rut-* crate carries no test-only material, and tests are
//! ordinary external consumers of the crate's public API. The gate
//! walks every `crates/rut-*/src/**/*.rs` AND every `pkgs/*/host`
//! crate's `src/**/*.rs`, strips `//` line comments and nested `/* */`
//! block comments (string literals KEPT — a hit inside a string is a
//! real hit, the purity stance), and asserts the remaining text spells
//! none of `#[test]`, `#[cfg(test)]`, `test-internal`, or
//! `pub mod testing`. It also asserts no path under any `src/` is a
//! `tests/` directory, a `tests.rs` file, or a `testing.rs` file.
//! Finally it walks every `crates/rut-*/Cargo.toml` and
//! `pkgs/*/host/Cargo.toml` with TOML `#` comments stripped, and
//! refuses any `test-internal` wiring or self dev-dependency
//! (`<crate-name> = { path = "." ... }`).

use std::path::{Path, PathBuf};

/// The forbidden tokens: no test attribute, cfg(test) gate, test-only
/// feature, or testing facade module may appear in prod text of any
/// rut-* crate.
const FORBIDDEN: [&str; 4] = [
    "#[test]",
    "#[cfg(test)]",
    "test-internal",
    "public mod testing",
];

/// Every `.rs` file under every `crates/rut-*/src/` and every
/// `pkgs/*/host/src/`, every one of those crates' `Cargo.toml`, plus
/// any layout violations found while walking (`tests/` dirs,
/// `tests.rs` files, `testing.rs` files).
fn workspace_files() -> (Vec<PathBuf>, Vec<PathBuf>, Vec<String>) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .to_path_buf();
    let crates_root = root.join("crates");
    let mut crates: Vec<PathBuf> = std::fs::read_dir(&crates_root)
        .expect("read crates dir")
        .filter_map(|entry| {
            let path = entry.expect("crates dir entry").path();
            let name = path.file_name()?.to_str()?;
            (path.is_dir() && name.starts_with("rut-")).then_some(path)
        })
        .collect();
    // the package crates: every `pkgs/<name>/host` (the package's one
    // door — same law, same walk)
    let pkgs_root = root.join("pkgs");
    if pkgs_root.is_dir() {
        for entry in std::fs::read_dir(&pkgs_root).expect("read pkgs dir") {
            let host = entry.expect("pkgs dir entry").path().join("host");
            if host.join("Cargo.toml").is_file() {
                crates.push(host);
            }
        }
    }
    // provider source crates: fixture seam + example-local provider crates
    let fixtures = root.join("crates/rut-testkit/tests/data/provider-fixtures");
    if fixtures.is_dir() {
        for entry in std::fs::read_dir(&fixtures).expect("read provider-fixtures") {
            let provider = entry.expect("fixture entry").path().join("provider");
            if provider.join("Cargo.toml").is_file() {
                crates.push(provider);
            }
        }
    }
    let examples = root.join("examples");
    if examples.is_dir() {
        for entry in std::fs::read_dir(&examples).expect("read examples") {
            let ex = entry.expect("example entry").path();
            if !ex.is_dir() {
                continue;
            }
            for sub in std::fs::read_dir(&ex).into_iter().flatten().flatten() {
                let provider = sub.path().join("provider");
                if provider.join("Cargo.toml").is_file() {
                    crates.push(provider);
                }
            }
        }
    }
    crates.sort();
    assert!(
        crates.len() > 5,
        "the walk found the rut-* crates: {crates:?}"
    );

    let mut files = Vec::new();
    let mut manifests = Vec::new();
    let mut layout_hits = Vec::new();
    for crate_dir in crates {
        manifests.push(crate_dir.join("Cargo.toml"));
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
                    if path.file_name().is_some_and(|name| name == "testing.rs") {
                        layout_hits.push(format!("{}: testing.rs file under src", path.display()));
                    }
                    files.push(path);
                }
            }
        }
    }
    files.sort();
    manifests.sort();
    (files, manifests, layout_hits)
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

/// Strip TOML `#` comments while keeping quoted strings intact, so a
/// comment mentioning a forbidden spelling is not a hit.
fn strip_toml(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\'' {
            out.push(c);
            i += 1;
            while i < chars.len() {
                out.push(chars[i]);
                if chars[i] == '\'' {
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }
        if c == '"' {
            out.push(c);
            i += 1;
            while i < chars.len() {
                let c = chars[i];
                out.push(c);
                if c == '\\' && i + 1 < chars.len() {
                    out.push(chars[i + 1]);
                    i += 2;
                    continue;
                }
                i += 1;
                if c == '"' {
                    break;
                }
            }
            continue;
        }
        if c == '#' {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        out.push(c);
        i += 1;
    }
    out
}

#[test]
fn the_test_home_law_holds() {
    let (files, manifests, mut hits) = workspace_files();
    assert!(
        files.len() > 200,
        "the walk found the workspace's src files: {}",
        files.len()
    );
    assert!(
        manifests.len() > 5,
        "the walk found the workspace's manifests: {}",
        manifests.len()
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
    for manifest in &manifests {
        let text = std::fs::read_to_string(manifest).expect("read crate manifest");
        let stripped = strip_toml(&text);
        if stripped.contains("test-internal") {
            hits.push(format!("{}: test-internal in manifest", manifest.display()));
        }
        // the crate's own name, read off the manifest (`pkgs/*/host`
        // sits in a dir named `host` — the dir names no crate)
        let crate_name = stripped
            .lines()
            .find_map(|line| {
                let (key, value) = line.split_once('=')?;
                (key.trim() == "name").then(|| value.trim().trim_matches('"').to_string())
            })
            .expect("every manifest names its crate");
        for (line_no, line) in stripped.lines().enumerate() {
            if let Some((key, value)) = line.split_once('=') {
                if key.trim() == crate_name && value.contains("path = \".\"") {
                    hits.push(format!(
                        "{}:{}: self dependency on {crate_name}",
                        manifest.display(),
                        line_no + 1
                    ));
                }
            }
        }
    }
    assert!(
        hits.is_empty(),
        "the no-test-only-prod gate found forbidden test wiring:\n{}",
        hits.join("\n")
    );
}
