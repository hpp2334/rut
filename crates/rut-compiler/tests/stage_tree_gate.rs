//! The stage-tree gate: the source tree IS the pipeline (the
//! stage-tree law). A directory is one stage or one state owner,
//! named for what it does today — a retired phase names nothing.
//! Walks this crate's `src` (the same scanner stance as
//! `capsule_gate.rs` — the gates carry their own copy) and fails
//! naming file + line when:
//!
//! - a retired directory (`src/check`, `src/lir`, `src/compile`)
//!   exists, or any `.rs` under `src` carries, in raw text, a
//!   retired spelling: the `crate::` paths, the retired `mod`
//!   declarations, the retired stage type or its driver
//!   (`UnitCompiler`, `compile_units`, `struct Unit {`), a path
//!   into a retired directory (nested segments included), or the
//!   retired modules' bare prose — `check`, `lir` or `compile`
//!   directly followed by the path separator;
//! - `pkg/` is not exactly the stage tree — the pipeline's stage
//!   files, the `state/`, `declare/` and `resolve/` owners, `body/`
//!   with its surface — and nothing else sits directly under
//!   `pkg/` (adding a stage file is a law change: it adds a row
//!   here);
//! - a file under `pkg/state/` imports a stage module or names a
//!   stage function (ST5), or a `use crate::pkg::body::` line names
//!   anything but the body records the law allows.

use std::path::{Path, PathBuf};

/// The retired top-level directories: no such `src/` child may
/// exist, and no `.rs` under `src` may spell into one.
const RETIRED: [&str; 3] = ["check", "lir", "compile"];

/// The stage tree directly under `src/pkg/`: the pipeline's files
/// and its five sub-directories. Adding a stage file is a law
/// change: it adds a row here. (`uses.rs` moved to its producer —
/// the graph's `graph/imports.rs` — with the records it carries; the
/// bind half of the old `imports.rs` is `bind.rs`, the roots'
/// admission predicates are `roots.rs`, and `scope.rs` is the
/// package's name world. `sink.rs` is the program's code — the
/// state half the emit handle `build.rs` borrows, L1's
/// `ProgramBuild`.)
const PKG_FILES: [&str; 11] = [
    "mod.rs",
    "pipeline.rs",
    "build.rs",
    "sink.rs",
    "generic_check.rs",
    "bind.rs",
    "roots.rs",
    "scope.rs",
    "exports.rs",
    "bodies.rs",
    "mono.rs",
];
const PKG_DIRS: [&str; 5] = ["state", "declare", "resolve", "body", "scope"];

/// `pkg/state/` — the checker's type tables, one owner per file. The
/// NAME world moved beside the pipeline: `scope.rs` and its child
/// modules (`pkg/scope/{names,decls,foreigns,labels}.rs`) own the
/// name-keyed tables and their doors (a private field is reachable
/// only from the defining module's descendants — the doors are child
/// modules of the struct's file, so the capsule stays sealed and one
/// file stays one concern). `state/` keeps the type-keyed side;
/// `composing.rs` is the shape-describing door (Law 6).
const STATE_FILES: [&str; 5] = [
    "mod.rs",
    "types.rs",
    "conformance.rs",
    "mono.rs",
    "composing.rs",
];

/// `pkg/declare/` — the declaration stage.
const DECLARE_FILES: [&str; 4] = ["mod.rs", "collect.rs", "members.rs", "gates.rs"];

/// `pkg/resolve/` — the resolution stage.
const RESOLVE_FILES: [&str; 4] = ["mod.rs", "ty.rs", "inst.rs", "bounds.rs"];

/// The path segments and records a state file may name on a
/// `use crate::pkg::body::` line (ST5): the path's own words plus
/// `AsyncMint`, `Capture`, `LambdaSig`.
const BODY_USE_WORDS: [&str; 8] = [
    "use",
    "crate",
    "pkg",
    "body",
    "asyncfn",
    "AsyncMint",
    "Capture",
    "LambdaSig",
];

/// The stage modules and stage functions a state file may not name:
/// the queue driver's stage type and every stage module path but
/// `crate::pkg::body` (whose records the law allows, on a `use`
/// line, by the word rule above).
const STATE_FORBIDDEN: [&str; 10] = [
    "FnCompiler",
    "crate::pkg::resolve",
    "crate::pkg::declare",
    "crate::pkg::mono",
    "crate::pkg::pipeline",
    "crate::pkg::imports",
    "crate::pkg::exports",
    "crate::pkg::bodies",
    "crate::pkg::uses",
    "crate::graph",
];

/// Every `.rs` file under `crates/rut-compiler/src`.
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
    assert!(
        out.len() > 20,
        "the walk found the crate's sources: {}",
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

/// Every byte offset where `needle` occurs in `text`.
fn offsets_of(text: &str, needle: &str) -> Vec<usize> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(at) = text[from..].find(needle) {
        let at = from + at;
        out.push(at);
        from = at + needle.len();
    }
    out
}

/// Every `(check|lir|compile)/[a-z_]+(/[a-z_]+)*\.rs` match — a path
/// into a retired directory, nested segments included — as
/// (byte offset, the matched text).
fn retired_path_hits(text: &str) -> Vec<(usize, String)> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    for name in RETIRED {
        for start in offsets_of(text, name) {
            let boundary = start == 0 || !is_ident_byte(bytes[start - 1]);
            let mut i = start + name.len();
            if !boundary || i >= bytes.len() || bytes[i] != b'/' {
                continue;
            }
            i += 1;
            let mut matched = name.to_string();
            loop {
                let seg = i;
                while i < bytes.len() && (bytes[i].is_ascii_lowercase() || bytes[i] == b'_') {
                    i += 1;
                }
                if i == seg {
                    break; // a segment needs at least one [a-z_] char
                }
                matched.push('/');
                matched.push_str(&text[seg..i]);
                if text[i..].starts_with(".rs") {
                    matched.push_str(".rs");
                    out.push((start, matched));
                    break;
                }
                if i < bytes.len() && bytes[i] == b'/' {
                    i += 1;
                    continue;
                }
                break;
            }
        }
    }
    out
}

/// Every `\b(check|lir|compile)::` match — the retired modules' bare
/// prose — as (byte offset, the matched text).
fn retired_prose_hits(text: &str) -> Vec<(usize, String)> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    for name in RETIRED {
        for start in offsets_of(text, name) {
            let end = start + name.len();
            let boundary = start == 0 || !is_ident_byte(bytes[start - 1]);
            if boundary && text[end..].starts_with("::") {
                out.push((start, format!("{name}::")));
            }
        }
    }
    out
}

/// The one `root().items(` spelling: the parse's own item list is
/// handed back as a slice through `PkgFiles::items` (the tree is the
/// index — Law 1), and the loader's edge discovery reads its own doc's
/// list before any package exists. No third file spells it.
const ROOT_ITEMS_FILES: [&str; 2] = ["session/files.rs", "mods/edges.rs"];

/// The retired spellings (the tree is the index; the shadow dies): no
/// `.rs` under `src` spells, as an identifier, a name the laws retired.
/// What is forbidden is the shadow, not the read — the item-list loops
/// stay; these names named the copies: the rebuilt declaration rows
/// (`DeclRow`/`DeclKind`/`decl_rows` and its memo arm, the per-file
/// `use_rows`), the index rebuilt in the compile (`index_uses`), the
/// pass named only for its refusals (`validate_uses` — `resolve_uses`
/// answers the index), the record named for the link that is a
/// compile's input (`LinkInputs`), the composed text shadows
/// (`export_text`, `leaf_text`), the dep tables that rode the
/// dependency's rows (`DepDecls`), and the walk's own collection memo
/// (`DepRows`).
const RETIRED_SPELLINGS: [&str; 73] = [
    "DeclRow",
    "DeclKind",
    "decl_rows",
    "decl_rows_of",
    "use_rows",
    "DepDecls",
    "DepRows",
    "index_uses",
    "validate_uses",
    "LinkInputs",
    "export_text",
    "leaf_text",
    concat!("check", "_clo", "sure"),
    concat!("Clo", "sure", "Error"),
    concat!("descriptor", "_clo", "sure"),
    concat!("collect", "_module_set"),
    "used_dep_heads",
    "require_clean_parse",
    "recompile_owner",
    "attach_seeds",
    "Seeds",
    "InstRequest",
    concat!("template", "_first_fid"),
    "spells_same",
    "mk_foreign_data_inst",
    "use_seed_rows",
    "claim_ty",
    "find_param_row",
    "mk_array",
    "mk_opt",
    "mk_map",
    "mk_tuple",
    "mk_fn_ty",
    "mk_iface_obj",
    "resolve_local_fn",
    concat!("template", "_end_fid"),
    concat!("template", "_stubs"),
    "same_template_row",
    // the file-is-the-module flip (L14): the grammar's retired nodes
    // and frames, the tree's edge doors, the ambient dep-name root,
    // and the use-spelled scope doors
    "UseNode",
    "ModDecl",
    "ModDecls",
    "resolve_use",
    "own_use_head",
    "resolve_uses",
    "UseIndex",
    "UseLeaf",
    "UseTarget",
    "UseSite",
    "walk_pub",
    "check_modules",
    "set_children",
    "add_child",
    "own_use_target",
    "own_uses",
    "used_pkg_head",
    "resolve_mod_head",
    "walk_mod_path",
    "head_ids",
    "reexport_site",
    "pub_uses_from",
    "own_pub_uses",
    "dep_head",
    "is_qualified",
    "binds_under",
    "set_use_rows",
    "mod_edges_of",
    "child_probes",
    "child_dir",
    "display_path",
    "index_mod_at",
    "pub_scope",
    "classify_pub",
    "PubFrame",
];

/// Retired prose phrases (not identifiers): no `.rs` under `src` may
/// spell them anywhere, comments included.
const RETIRED_PHRASES: [&str; 4] = [
    concat!("use ", "clo", "sure"),
    concat!("clo", "sure ", "check"),
    concat!("check", "_clo", "sure"),
    concat!("descriptor", "_clo", "sure"),
];

#[test]
fn the_retired_directories_name_nothing() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut failures = Vec::new();
    for name in RETIRED {
        let dir = src.join(name);
        assert!(
            !dir.is_dir(),
            "{} exists — a retired directory names nothing (the stage-tree law)",
            dir.display()
        );
    }
    for file in src_files() {
        let text = std::fs::read_to_string(&file).expect("read src file");
        let rel = file
            .strip_prefix(&src)
            .expect("src file under src")
            .to_string_lossy()
            .replace('\\', "/");
        for raw in [
            "crate::check",
            "crate::lir",
            "crate::compile",
            "UnitCompiler",
            "compile_units",
            "struct Unit {",
        ] {
            for at in offsets_of(&text, raw) {
                failures.push(format!(
                    "{}:{}: retired spelling `{raw}`",
                    file.display(),
                    line_of(&text, at)
                ));
            }
        }
        // `mod compile;` dies — except on `pkg/body/mod.rs`, where it
        // declares the body compiler's own `compile.rs` submodule
        // (`FnCompiler`'s home; the body-home law's inventory keeps
        // it). The retired `compile` is the top-level directory.
        if rel != "pkg/body/mod.rs" {
            for at in offsets_of(&text, "mod compile;") {
                failures.push(format!(
                    "{}:{}: retired spelling `mod compile;`",
                    file.display(),
                    line_of(&text, at)
                ));
            }
        }
        for (at, hit) in retired_path_hits(&text) {
            failures.push(format!(
                "{}:{}: path into a retired directory `{hit}`",
                file.display(),
                line_of(&text, at)
            ));
        }
        for (at, hit) in retired_prose_hits(&text) {
            failures.push(format!(
                "{}:{}: retired module prose `{hit}`",
                file.display(),
                line_of(&text, at)
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "a retired phase names nothing (ST1):\n{}",
        failures.join("\n")
    );
}

/// The entries directly under `dir` must be exactly `files` (files)
/// plus `dirs` (directories) — nothing missing, nothing extra.
fn exact_dir(dir: &Path, files: &[&str], dirs: &[&str], failures: &mut Vec<String>) {
    let mut seen: Vec<String> = std::fs::read_dir(dir)
        .expect("read stage-tree dir")
        .map(|e| {
            e.expect("stage-tree dir entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    seen.sort();
    for name in seen {
        let path = dir.join(&name);
        let is_dir = path.is_dir();
        let expected = if is_dir {
            dirs.contains(&name.as_str())
        } else {
            files.contains(&name.as_str())
        };
        if !expected {
            failures.push(format!(
                "{}: unexpected {} directly under {} — the stage tree is exactly the law's rows (adding a stage file is a law change: it adds a row here)",
                path.display(),
                if is_dir { "directory" } else { "file" },
                dir.display()
            ));
        }
    }
    for name in files.iter().chain(dirs.iter()) {
        if !dir.join(name).exists() {
            failures.push(format!(
                "{} is missing — the stage tree must carry it",
                dir.join(name).display()
            ));
        }
    }
}

#[test]
fn the_tree_is_the_pipeline() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let pkg = src.join("pkg");
    let mut failures = Vec::new();
    exact_dir(&pkg, &PKG_FILES, &PKG_DIRS, &mut failures);
    exact_dir(&pkg.join("state"), &STATE_FILES, &[], &mut failures);
    exact_dir(&pkg.join("declare"), &DECLARE_FILES, &[], &mut failures);
    exact_dir(&pkg.join("resolve"), &RESOLVE_FILES, &[], &mut failures);
    // `pkg/body/` — `body_home_gate.rs` owns its inventory.
    assert!(
        pkg.join("body").join("mod.rs").is_file(),
        "pkg/body/mod.rs — the body compiler's surface — is missing"
    );
    assert!(
        src.join("dump.rs").is_file(),
        "src/dump.rs — the linked program's IR pane — is missing"
    );
    assert!(
        failures.is_empty(),
        "the tree is the pipeline (ST4 — one package's compile is one tree):\n{}",
        failures.join("\n")
    );
}

/// The item list has one door: `root().items(` is spelled only in
/// `session/files.rs` (the `PkgFiles::items` door itself) and
/// `mods/edges.rs` (the loader's edge discovery, pre-package). Every
/// declaration read answers through the door.
#[test]
fn the_item_list_has_one_door() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut failures = Vec::new();
    for file in src_files() {
        let text = std::fs::read_to_string(&file).expect("read src file");
        let rel = file
            .strip_prefix(&src)
            .expect("src file under src")
            .to_string_lossy()
            .replace('\\', "/");
        for at in offsets_of(&text, "root().items(") {
            if !ROOT_ITEMS_FILES.contains(&rel.as_str()) {
                failures.push(format!(
                    "{}:{}: `root().items(` outside the one door — read the items through `PkgFiles::items`",
                    file.display(),
                    line_of(&text, at)
                ));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "the item list has one door (Law 1 — the tree is the index):\n{}",
        failures.join("\n")
    );
}

/// The retired spellings name nothing: every identifier token of pure
/// code text (comments stripped, strings blanked — the gate names the
/// shadow, not a prose mention) is checked against the list.
#[test]
fn the_retired_spellings_name_nothing() {
    let mut failures = Vec::new();
    for file in src_files() {
        let text = std::fs::read_to_string(&file).expect("read src file");
        let code = code_only(&text);
        for (word, at, _) in words(&code) {
            if RETIRED_SPELLINGS.contains(&word) {
                failures.push(format!(
                    "{}:{}: the retired spelling `{word}` — the tree is the index",
                    file.display(),
                    line_of(&code, at)
                ));
            }
        }
        for phrase in RETIRED_PHRASES {
            for at in offsets_of(&text, phrase) {
                failures.push(format!(
                    "{}:{}: the retired phrase `{phrase}` — the tree is the index",
                    file.display(),
                    line_of(&text, at)
                ));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "a retired spelling names nothing (Law 1 — the shadow dies, the read stays):\n{}",
        failures.join("\n")
    );
}

#[test]
fn the_state_names_no_stage() {
    let state = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src")
        .join("pkg")
        .join("state");
    let mut files: Vec<PathBuf> = std::fs::read_dir(&state)
        .expect("read state dir")
        .map(|e| e.expect("state dir entry").path())
        .filter(|p| p.extension().is_some_and(|e| e == "rs"))
        .collect();
    files.sort();
    assert!(
        files.len() > 3,
        "the walk found state's owner files: {}",
        files.len()
    );
    let mut failures = Vec::new();
    for file in files {
        let text = std::fs::read_to_string(&file).expect("read src file");
        let code = code_only(&text);
        for raw in STATE_FORBIDDEN {
            for at in offsets_of(&code, raw) {
                failures.push(format!(
                    "{}:{}: state names a stage — `{raw}`",
                    file.display(),
                    line_of(&code, at)
                ));
            }
        }
        for (n, line) in code.lines().enumerate() {
            if !line.trim_start().starts_with("use crate::pkg::body::") {
                continue;
            }
            for (word, _, _) in words(line) {
                if !BODY_USE_WORDS.contains(&word) {
                    failures.push(format!(
                        "{}:{}: a `use crate::pkg::body::` line names `{word}` — ST5 allows only the body records",
                        file.display(),
                        n + 1
                    ));
                }
            }
        }
    }
    assert!(
        failures.is_empty(),
        "state names no stage (ST5):\n{}",
        failures.join("\n")
    );
}
