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
    "crates/rut-ast/src/parser/item.rs",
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
