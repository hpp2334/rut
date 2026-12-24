//! The word gate: the retired word named four acts (the driver staging
//! raw files, the loader following a `mod NAME;` to a file, the
//! compiler taking a staged package in, the editor's deps being
//! present) and each act got its own name — the compiler LOADS, the
//! loader core RESOLVES. `closure` is the language feature's word alone
//! under the compiler: only its own homes may spell it, never the
//! package-set sense. This file spells the retired word to refuse it,
//! so it skips itself; every other file under `crates/rut-compiler/src`
//! and `crates/rut-compiler/tests` carries no hit, on raw text
//! (comments, identifiers, strings — the vocabulary is the code's own,
//! everywhere).

use std::path::{Path, PathBuf};

/// The retired spellings, and the words that contain them. A raw
/// case-insensitive substring check over the root spelling covers all
/// of them — one hit is one drift. `mirror_inst` is the mirror lane's
/// word: a consumer asks the graph for a body and uses the fid it is
/// answered — no mirror is reserved anywhere. The link's vocabulary is
/// gone with the merge: the linker, the link path, the fn packing, the
/// scope-numbered ids, the block placement, the unit tables, the
/// spelling compare, the claim table. (`linked` is NOT retired: the
/// living word's own spellings — `symlinked` in the loader's edge
/// discovery, "stay linked" in the register capsules — contain it as a
/// substring, and the vocabulary the merge retired is covered by
/// `linker` and `link::`.)
const RETIRED: [&str; 21] = [
    "mount",
    "mounted",
    "mounts",
    "mounting",
    "mirror_inst",
    "linker",
    "link::",
    "pack_fid",
    "fid_scope",
    "scope_id",
    "scopeid",
    "boot_scope",
    "max_scope",
    "take_in",
    "use_block",
    "place_blocks",
    "new_module",
    "spelling_same",
    "claim_is_total",
    "for_unit",
    "type_blocks",
];

/// The files whose subject is the closure language feature — its
/// captures, lambdas, `MakeClosure` op and the body-home inventory row.
/// `closure` anywhere else under this crate names the retired
/// package-set word.
const CLOSURE_HOMES: [&str; 13] = [
    "src/dump.rs",
    "src/pkg/body/asyncfn/block.rs",
    "src/pkg/body/capture.rs",
    "src/pkg/body/closure.rs",
    "src/pkg/body/compile.rs",
    "src/pkg/body/fn_scope.rs",
    "src/pkg/body/fn_value.rs",
    "src/pkg/body/loop.rs",
    "src/pkg/body/mod.rs",
    "src/pkg/body/opt/def_use.rs",
    "src/pkg/build.rs",
    "src/pkg/sink.rs",
    "tests/body_home_gate.rs",
];

/// This crate's `src/` and `tests/` trees, path-sorted. The gate's own
/// file is left out — it is the one file whose subject is the word.
fn gate_files() -> Vec<PathBuf> {
    let base = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut stack: Vec<PathBuf> = ["src", "tests"].iter().map(|d| base.join(d)).collect();
    let mut out: Vec<PathBuf> = Vec::new();
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).expect("read a gate directory") {
            let path = entry.expect("gate directory entry").path();
            if path.is_dir() {
                stack.push(path);
            } else {
                out.push(path);
            }
        }
    }
    out.retain(|path| {
        path.extension().is_some_and(|e| e == "rs")
            && path.file_name().is_some_and(|n| n != "word_gate.rs")
    });
    out.sort();
    assert!(out.len() > 20, "the walk found the crate's files");
    out
}

#[test]
fn the_retired_word_names_nothing() {
    let mut failures = Vec::new();
    for file in gate_files() {
        let text = std::fs::read_to_string(&file).expect("read a source file");
        let lower = text.to_ascii_lowercase();
        for word in RETIRED {
            if let Some(at) = lower.find(word) {
                let line = text[..at].matches('\n').count() + 1;
                failures.push(format!("{}:{}: `{word}`", display(&file), line));
            }
        }
    }
    for file in gate_files() {
        let rel = display(&file);
        if CLOSURE_HOMES.contains(&rel.as_str()) {
            continue;
        }
        let text = std::fs::read_to_string(&file).expect("read a source file");
        let lower = text.to_ascii_lowercase();
        if let Some(at) = lower.find("closure") {
            let line = text[..at].matches('\n').count() + 1;
            failures.push(format!("{rel}:{line}: `closure`"));
        }
    }
    assert!(
        failures.is_empty(),
        "the retired word names nothing under rut-compiler (one word named four \
         acts; the load, the resolve and the staging each have their own now; \
         `closure` is the language feature's word alone):\n{}",
        failures.join("\n")
    );
}

/// The file's path relative to the crate root, `/`-separated.
fn display(file: &Path) -> String {
    let base = Path::new(env!("CARGO_MANIFEST_DIR"));
    file.strip_prefix(base)
        .unwrap_or(file)
        .to_string_lossy()
        .replace('\\', "/")
}
