//! The one-spelling law's mechanical gate: a name another package
//! declares — a `use`d fn, const, type, interface, enum, member row,
//! generic fn or dep module — is FOREIGN, one word, everywhere:
//! identifiers, file names, strings and prose. The retired spelling
//! (`extern`) names nothing under the workspace's crate sources or
//! the book. Two homes speak of the WORD itself and stay: Rust's ABI
//! keyword (`extern "C"`, `extern "rust-preserve-none"` — the token is
//! always followed by a string literal) and the lexer-history pins
//! that keep the word an ordinary rut identifier ([`WORD_PINS`]).
//! `external` is a different word and never a hit.
//!
//! The walk reads every `.rs`/`.md` under `crates/rut-*/{src,tests,
//! benches}` AND `pkgs/*/host/{src,tests}` (with each package crate's
//! own top-level `.rs`/`.md` files), each engine crate's own
//! top-level `.rs`/`.md` files, and `docs/src/` — the root-finding
//! stance of `one_way_gate.rs` (`CARGO_MANIFEST_DIR/../..`); build
//! output (`pkg/`, `target/`) sits outside those trees and is never
//! read. This file spells the word to refuse it, so it skips itself.

use std::path::{Path, PathBuf};

/// The files whose SUBJECT is the word itself: the lexer-history
/// pins. `extern` was a reserved keyword once and is an ordinary rut
/// identifier now; these files test and document that fact.
/// Workspace-relative, `/`-separated.
const WORD_PINS: [&str; 4] = [
    "crates/rut-ast/src/parser/head.rs",
    "crates/rut-ast/tests/corpus.rs",
    "crates/rut-ast/tests/surface.rs",
    "docs/src/reference/lexical-structure.md",
];

/// The workspace root: this crate sits two levels down.
fn workspace_root() -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    std::fs::canonicalize(&root).expect("workspace root")
}

/// Every `.rs`/`.md` file under `crates/rut-*/{src,tests,benches}` and
/// `pkgs/*/host/{src,tests}`, the crates' own top-level `.rs`/`.md`
/// files, and `docs/src/`, path-sorted. This gate's own file is left
/// out.
fn spellable_files(root: &Path) -> Vec<PathBuf> {
    let mut crates: Vec<PathBuf> = std::fs::read_dir(root.join("crates"))
        .expect("read crates dir")
        .map(|entry| entry.expect("crates dir entry").path())
        .filter(|path| {
            path.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("rut-"))
        })
        .collect();
    // the package crates: every `pkgs/<name>/host`
    let pkgs = root.join("pkgs");
    if pkgs.is_dir() {
        for entry in std::fs::read_dir(&pkgs).expect("read pkgs dir") {
            let host = entry.expect("pkgs dir entry").path().join("host");
            if host.join("Cargo.toml").is_file() {
                crates.push(host);
            }
        }
    }
    crates.sort();
    let mut stack: Vec<PathBuf> = crates
        .iter()
        .flat_map(|path| ["src", "tests", "benches"].map(|dir| path.join(dir)))
        .filter(|path| path.is_dir())
        .collect();
    let mut out: Vec<PathBuf> = crates
        .iter()
        .flat_map(|path| std::fs::read_dir(path).expect("read a crate dir"))
        .map(|entry| entry.expect("crate dir entry").path())
        .filter(|path| path.is_file())
        .collect();
    stack.push(root.join("docs").join("src"));
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).expect("read a source dir") {
            let path = entry.expect("source dir entry").path();
            if path.is_dir() {
                stack.push(path);
            } else {
                out.push(path);
            }
        }
    }
    out.retain(|path| {
        path.extension().is_some_and(|e| e == "rs" || e == "md")
            && path
                .file_name()
                .is_some_and(|n| n != "one_spelling_gate.rs")
    });
    out.sort();
    out
}

/// Byte offsets of the retired spelling in `text`: every
/// case-insensitive occurrence that does not open `external` — a
/// different word, blanked (same byte length, so offsets stay true)
/// before the search.
fn retired_offsets(text: &str) -> Vec<usize> {
    let masked = text.to_ascii_lowercase().replace("external", "        ");
    masked.match_indices("extern").map(|(at, _)| at).collect()
}

#[test]
fn the_retired_spelling_names_nothing() {
    let root = workspace_root();
    for pin in WORD_PINS {
        assert!(
            root.join(pin).is_file(),
            "the pin file `{pin}` moved — a pin on the WORD keeps its path current"
        );
    }
    let files = spellable_files(&root);
    assert!(
        files.len() > 600,
        "the walk found the crate sources and the book: {}",
        files.len()
    );
    let mut failures = Vec::new();
    for file in &files {
        let text = std::fs::read_to_string(file).expect("read a source file");
        let rel = file
            .strip_prefix(&root)
            .expect("file under the workspace root")
            .to_string_lossy()
            .replace('\\', "/");
        let pinned = WORD_PINS.contains(&rel.as_str());
        for at in retired_offsets(&text) {
            // Rust's ABI keyword: the token opens a string literal
            let rest = text[at + "extern".len()..].trim_start();
            let abi = rest.starts_with('"');
            let rust_crate = rest.starts_with("crate");
            let rust_type = text[at..].starts_with("Extern");
            if pinned || abi || rust_crate || rust_type {
                continue;
            }
            failures.push(format!(
                "{rel}:{}: the retired spelling",
                text[..at].matches('\n').count() + 1
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "the retired spelling names nothing (the one-spelling law — the concept is `foreign`):\n{}",
        failures.join("\n")
    );
}

/// The provider kind `rust` has ONE kind/parser home: `ProviderKind` in
/// `rut-abi::provider`. Every other source file uses `ProviderKind::Rust`,
/// never its own `"rust"` kind literal or alias parser.
fn production_rs(root: &Path) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    for entry in std::fs::read_dir(root.join("crates")).expect("read crates dir") {
        let dir = entry.expect("crates dir entry").path();
        if dir
            .file_name()
            .is_some_and(|n| n.to_string_lossy().starts_with("rut-"))
        {
            roots.push(dir.join("src"));
        }
        let fixtures = dir.join("tests/data/provider-fixtures");
        if fixtures.is_dir() {
            for fixture in std::fs::read_dir(&fixtures).expect("read provider-fixtures") {
                let provider_src = fixture.expect("fixture entry").path().join("provider/src");
                if provider_src.is_dir() {
                    roots.push(provider_src);
                }
            }
        }
    }
    let pkgs = root.join("pkgs");
    if pkgs.is_dir() {
        for entry in std::fs::read_dir(&pkgs).expect("read pkgs dir") {
            let host_src = entry.expect("pkgs entry").path().join("host/src");
            if host_src.is_dir() {
                roots.push(host_src);
            }
        }
    }
    let examples = root.join("examples");
    if examples.is_dir() {
        for entry in std::fs::read_dir(&examples).expect("read examples dir") {
            let src = entry.expect("examples entry").path().join("src");
            if src.is_dir() {
                roots.push(src);
            }
        }
    }
    let integrations = root.join("integrations");
    if integrations.is_dir() {
        collect_src_dirs(&integrations, &mut roots);
    }
    let mut out = Vec::new();
    for dir in roots {
        stack_rs(&dir, &mut out);
    }
    out.sort();
    out
}

fn collect_src_dirs(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        if path.file_name().is_some_and(|n| n == "src") {
            out.push(path);
        } else if !matches!(
            path.file_name().and_then(|n| n.to_str()),
            Some("node_modules" | "target" | "pkg" | "dist-smoke" | "book" | ".git")
        ) {
            collect_src_dirs(&path, out);
        }
    }
}

fn stack_rs(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            stack_rs(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// The end byte offset (exclusive) of a raw string whose `r` sits at `at`
/// (`r"..."`, `r#"..."#`, ...), or `None` when `at` does not open one.
fn raw_string_end(bytes: &[u8], at: usize) -> Option<usize> {
    let mut j = at + 1;
    let mut hashes = 0usize;
    while j < bytes.len() && bytes[j] == b'#' {
        hashes += 1;
        j += 1;
    }
    if j >= bytes.len() || bytes[j] != b'"' {
        return None;
    }
    j += 1;
    while j < bytes.len() {
        if bytes[j] == b'"' {
            let mut k = j + 1;
            let mut matched = 0usize;
            while matched < hashes && k < bytes.len() && bytes[k] == b'#' {
                matched += 1;
                k += 1;
            }
            if matched == hashes {
                return Some(k);
            }
        }
        j += 1;
    }
    Some(bytes.len())
}

/// Strip `//` line comments and nested `/* */` block comments, keeping
/// string literals, raw strings, char literals and newlines (line numbers
/// stay true). Char/lifetime quoting and raw strings never desync the scan.
fn strip_rs_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let bytes = text.as_bytes();
    let mut i = 0;
    let mut depth = 0usize;
    while i < bytes.len() {
        if depth > 0 {
            if bytes[i] == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
                depth += 1;
                i += 2;
            } else if bytes[i] == b'*' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
                depth -= 1;
                i += 2;
            } else {
                if bytes[i] == b'\n' {
                    out.push('\n');
                }
                i += 1;
            }
            continue;
        }
        if bytes[i] == b'/' && i + 1 < bytes.len() {
            if bytes[i + 1] == b'/' {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
                continue;
            }
            if bytes[i + 1] == b'*' {
                depth = 1;
                i += 2;
                continue;
            }
        }
        // Raw strings: `r"..."` / `r#"..."#`, and byte raw strings `br"..."`
        // / `br#"..."#`. Only an identifier boundary opens the prefix.
        let boundary = i == 0 || !is_ident_byte(bytes[i - 1]);
        let raw_at = if boundary && bytes[i] == b'r' {
            Some(i)
        } else if boundary && bytes[i] == b'b' && i + 1 < bytes.len() && bytes[i + 1] == b'r' {
            Some(i + 1)
        } else {
            None
        };
        if let Some(r) = raw_at {
            if let Some(end) = raw_string_end(bytes, r) {
                out.push_str(&text[i..end]);
                i = end;
                continue;
            }
        }
        // Char literal `'x'` / `'\n'` / `'\u{..}'` — a lifetime `'a` has no
        // immediate closing quote and falls through to ordinary copying.
        if bytes[i] == b'\'' {
            let mut j = i + 1;
            let mut end = None;
            if j < bytes.len() && bytes[j] == b'\\' {
                j += 1;
                if j < bytes.len() {
                    let c = text[j..].chars().next().expect("char boundary");
                    j += c.len_utf8();
                    if j < bytes.len() && bytes[j] == b'\'' {
                        end = Some(j + 1);
                    }
                }
            } else if j < bytes.len() {
                let c = text[j..].chars().next().expect("char boundary");
                j += c.len_utf8();
                if j < bytes.len() && bytes[j] == b'\'' {
                    end = Some(j + 1);
                }
            }
            if let Some(end) = end {
                out.push_str(&text[i..end]);
                i = end;
                continue;
            }
        }
        if bytes[i] == b'"' {
            out.push('"');
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' {
                    out.push('\\');
                    i += 1;
                    if i < bytes.len() {
                        let c = text[i..].chars().next().expect("char boundary");
                        out.push(c);
                        i += c.len_utf8();
                    }
                    continue;
                }
                let c = text[i..].chars().next().expect("char boundary");
                out.push(c);
                i += c.len_utf8();
                if c == '"' {
                    break;
                }
            }
            continue;
        }
        let c = text[i..].chars().next().expect("char boundary");
        out.push(c);
        i += c.len_utf8();
    }
    out
}

#[test]
fn the_rust_provider_kind_has_one_parser_home() {
    const KIND_HOME: &str = "crates/rut-abi/src/provider_abi/provider.rs";
    let root = workspace_root();
    let files = production_rs(&root);
    assert!(
        files.len() > 300,
        "the walk found the production Rust sources: {}",
        files.len()
    );
    let mut failures = Vec::new();
    for file in &files {
        let text = std::fs::read_to_string(file).expect("read a production Rust source");
        let rel = file
            .strip_prefix(&root)
            .expect("file under the workspace root")
            .to_string_lossy()
            .replace('\\', "/");
        let code = strip_rs_comments(&text);
        for (needle, allow_home) in [
            ("\"rust\"", true),
            ("\"rs\"", false),
            ("\"in-process\"", false),
        ] {
            let mut from = 0;
            while let Some(off) = code[from..].find(needle) {
                let at = from + off;
                if !(allow_home && rel == KIND_HOME) {
                    let line = code[..at].matches('\n').count() + 1;
                    failures.push(format!(
                        "{rel}:{line}: provider kind literal {needle} outside the one kind home `{KIND_HOME}`"
                    ));
                }
                from = at + needle.len();
            }
        }
        let mut from = 0;
        while let Some(off) = code[from..].find("enum ProviderKind") {
            let at = from + off;
            if rel != KIND_HOME {
                let line = code[..at].matches('\n').count() + 1;
                failures.push(format!(
                    "{rel}:{line}: second ProviderKind enum outside `{KIND_HOME}`"
                ));
            }
            from = at + "enum ProviderKind".len();
        }
    }
    assert!(
        failures.is_empty(),
        "kind:\"rust\" has ONE parser/kind home in `rut-abi::provider`:\n{}",
        failures.join("\n")
    );
}
