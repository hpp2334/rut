//! The engine-surface home law's workspace gate: `pkgs/` is the repo's
//! production user-package home — one directory per user package
//! holding its two halves (`rut/` the ordinary package directory,
//! `host/` the crate `rut-<name>` that is the package's only door to a
//! Rust host). The engine surface `builtin` is NOT a `pkgs/` row — it
//! lives beside its carrier crate at `crates/rut-driver/builtin/`
//! (`rut.jsonc` + `src/`, embedded by `crates/rut-driver/src/builtin.rs`)
//! and has no `host/` crate. `pkgs/` holds production packages only; a
//! test-only package is a fixture under
//! `crates/<crate>/tests/data/<name>/`, never a `pkgs/` row. The gate
//! pins the layout, the artifact (each crate's `build.rs` embeds
//! `../rut` through the ONE packer, byte-identical to
//! `rut pack pkgs/<name>/rut`) and the door (`ZIP` + `pkg`), then
//! refuses the retired lane: no production code reaches a package by
//! path, the retired `rut-std` vocabulary names nothing, and no test
//! walks a package directory into a world. This file spells the words
//! it refuses, so the raw-text checks skip it (the `word_gate.rs`
//! model).

use std::path::{Path, PathBuf};

/// The repo's production user packages — `pkgs/`'s rows, each
/// directory named by its package and carrying both halves (`rut/`
/// and `host/`). The engine surface `builtin` lives beside its carrier
/// at `crates/rut-driver/builtin/` and is not a row.
const PACKAGES: [&str; 7] = ["flow", "futures", "http", "ink", "json", "sse", "strbuild"];

/// Each package crate's embedded zip, by package.
const CRATE_ZIPS: &[(&str, &[u8])] = &[
    ("flow", rut_flow::ZIP),
    ("futures", rut_futures::ZIP),
    ("http", rut_http::ZIP),
    ("ink", rut_ink::ZIP),
    ("json", rut_json::ZIP),
    ("sse", rut_sse::ZIP),
    ("strbuild", rut_strbuild::ZIP),
];

/// This file — the raw-text checks skip it, it spells the words it
/// refuses.
const GATE_FILE: &str = "crates/rut-testkit/tests/packages_gate.rs";

/// The retired lane's spellings, refused raw (comments included,
/// case-insensitively) — one hit is one drift.
const RETIRED: [&str; 6] = [
    "rut-std",
    "rut_std",
    "tree_pkg",
    "tree_dir",
    "toolchain tree",
    "toolchain-tree",
];

/// The `std_*` compound spellings the retired lane minted, refused as
/// whole words (`std_set` is a hit; `fast_std_set` is not).
const STD_WORDS: [&str; 9] = [
    "pkg", "pin", "cdn", "dep", "set", "cut", "surface", "depot", "pkgs",
];

/// The walk spellings a package-directory walk is spelled with — a
/// `pkgs` segment on the same line is the walk's own path argument
/// (corpus roots, fixture reads and manifest rows name `pkgs` on lines
/// of their own and stay legal).
const WALK_SPELLINGS: [&str; 5] = [
    "dir_pkgs(",
    ".pack(",
    "Packer::builder",
    "tree_pkg(",
    "tree_dir(",
];

/// The workspace root (rut-testkit sits two levels under it).
fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .to_path_buf()
}

/// The file's path relative to the workspace root, `/`-separated.
fn relative(file: &Path) -> String {
    file.strip_prefix(workspace_root())
        .unwrap_or(file)
        .to_string_lossy()
        .replace('\\', "/")
}

/// Every file under `dir` and its subdirectories (a root family's
/// member that carries no such tree — an example with no `src/` —
/// simply yields nothing).
fn walk_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries {
        let path = entry.expect("dir entry").path();
        if path.is_dir() {
            walk_files(&path, out);
        } else {
            out.push(path);
        }
    }
}

/// The file's text, or `None` for a binary file (a fixture like a
/// `.zip` or a `.jpg` — no vocabulary rides in bytes that are not
/// UTF-8 text).
fn read_utf8(file: &Path) -> Option<String> {
    let bytes = std::fs::read(file).expect("read a scanned file");
    String::from_utf8(bytes).ok()
}

/// The production sources: `crates/*/src`, `pkgs/*/host/src`,
/// `examples/*/src` and `benches/probe/src`, sorted.
fn production_files() -> Vec<PathBuf> {
    let root = workspace_root();
    let mut dirs = Vec::new();
    for (base, join) in [("crates", false), ("pkgs", true), ("examples", false)] {
        for entry in std::fs::read_dir(root.join(base)).expect("read a root family") {
            let dir = entry.expect("dir entry").path();
            dirs.push(if join {
                dir.join("host").join("src")
            } else {
                dir.join("src")
            });
        }
    }
    dirs.push(root.join("benches/probe/src"));
    let mut files = Vec::new();
    for dir in &dirs {
        walk_files(dir, &mut files);
    }
    files.sort();
    assert!(
        files.len() > 200,
        "the walk found the workspace's src files: {}",
        files.len()
    );
    files
}

/// The vocabulary scan's files: every production and test file of the
/// engine crates (`crates/*/src`, `crates/*/tests`, each
/// `crates/*/Cargo.toml`), the CLI's template, the package crates
/// (`pkgs/*/host`), the examples (`src` and `tests`) and the probe
/// bench — raw text, comments included.
fn vocabulary_files() -> Vec<PathBuf> {
    let root = workspace_root();
    let mut files = Vec::new();
    let mut dirs = Vec::new();
    for entry in std::fs::read_dir(root.join("crates")).expect("read crates") {
        let dir = entry.expect("crates entry").path();
        dirs.push(dir.join("src"));
        dirs.push(dir.join("tests"));
        let manifest = dir.join("Cargo.toml");
        if manifest.is_file() {
            files.push(manifest);
        }
    }
    dirs.push(root.join("crates/rut-cli/template"));
    for entry in std::fs::read_dir(root.join("pkgs")).expect("read pkgs") {
        dirs.push(entry.expect("pkgs entry").path().join("host"));
    }
    for entry in std::fs::read_dir(root.join("examples")).expect("read examples") {
        let dir = entry.expect("examples entry").path();
        dirs.push(dir.join("src"));
        dirs.push(dir.join("tests"));
    }
    dirs.push(root.join("benches/probe/src"));
    for dir in &dirs {
        walk_files(dir, &mut files);
    }
    files.sort();
    assert!(
        files.len() > 300,
        "the walk found the scanned files: {}",
        files.len()
    );
    files
}

/// The test trees: `crates/*/tests`, `examples/*/tests` and the whole
/// probe bench (`benches/probe`), sorted.
fn test_files() -> Vec<PathBuf> {
    let root = workspace_root();
    let mut dirs = Vec::new();
    for entry in std::fs::read_dir(root.join("crates")).expect("read crates") {
        dirs.push(entry.expect("crates entry").path().join("tests"));
    }
    for entry in std::fs::read_dir(root.join("examples")).expect("read examples") {
        dirs.push(entry.expect("examples entry").path().join("tests"));
    }
    dirs.push(root.join("benches/probe"));
    let mut files = Vec::new();
    for dir in &dirs {
        walk_files(dir, &mut files);
    }
    files.sort();
    assert!(
        files.len() > 100,
        "the walk found the test files: {}",
        files.len()
    );
    files
}

/// Comment-stripped source lines — the file cut into lines, `//` line
/// comments removed, nested `/* */` block comments removed, string
/// literal contents KEPT (the test-home gate's `strip` model, line
/// oriented so a hit reports its line).
fn code_lines(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut in_block = false;
    for line in text.lines() {
        out.push(code_line(line, &mut in_block));
    }
    out
}

/// One line's code text, carrying block-comment state across lines.
fn code_line(line: &str, in_block: &mut bool) -> String {
    let mut code = String::with_capacity(line.len());
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if *in_block {
            if bytes[i] == b'*' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
                *in_block = false;
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }
        if bytes[i] == b'/' && i + 1 < bytes.len() {
            if bytes[i + 1] == b'/' {
                break; // the rest of the line is a comment
            }
            if bytes[i + 1] == b'*' {
                *in_block = true;
                i += 2;
                continue;
            }
        }
        // a string literal — its content is data; keep it
        if bytes[i] == b'"' {
            code.push('"');
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' {
                    code.push(bytes[i] as char);
                    if i + 1 < bytes.len() {
                        code.push(bytes[i + 1] as char);
                    }
                    i += 2;
                    continue;
                }
                let c = line[i..].chars().next().expect("a char at a boundary");
                code.push(c);
                i += c.len_utf8();
                if c == '"' {
                    break;
                }
            }
            continue;
        }
        let c = line[i..].chars().next().expect("a char at a boundary");
        code.push(c);
        i += c.len_utf8();
    }
    code
}

/// Does the line NAME the path segment `pkgs` — a `pkgs` with a quote
/// (single, double or backquote) or a slash on each side? The
/// identifier `dir_pkgs` is not a segment (an underscore is neither a
/// quote nor a slash) and is never a hit.
fn names_pkgs_segment(line: &str) -> bool {
    const EDGES: [char; 4] = ['\'', '"', '`', '/'];
    for (at, _) in line.match_indices("pkgs") {
        let before = line[..at].chars().next_back();
        let after = line[at + "pkgs".len()..].chars().next();
        if let (Some(l), Some(r)) = (before, after) {
            if EDGES.contains(&l) && EDGES.contains(&r) {
                return true;
            }
        }
    }
    false
}

/// Is `b` a word character (`[0-9A-Za-z_]`) — the `\b` of the
/// `std_*` check?
fn is_word_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// The first whole-word `std_<word>` spelling in lowercased text, if
/// any — the raw `\bstd_(pkg|pin|cdn|dep|set|cut|surface|depot|pkgs)\b`
/// check, hand-spelled (no regex dependency).
fn std_word_hit(lower: &str) -> Option<(usize, String)> {
    let bytes = lower.as_bytes();
    for (at, _) in lower.match_indices("std_") {
        if at > 0 && is_word_char(bytes[at - 1]) {
            continue; // inside a longer identifier — no left boundary
        }
        let rest = &lower[at + "std_".len()..];
        for word in STD_WORDS {
            if rest.starts_with(word) {
                let after = at + "std_".len() + word.len();
                if after == bytes.len() || !is_word_char(bytes[after]) {
                    return Some((at, format!("std_{word}")));
                }
            }
        }
    }
    None
}

/// A rut.jsonc's `"key"` value — the manifests are machine-written
/// `"key": "value"` rows (a `//` comment row may precede).
fn manifest_field(manifest: &str, key: &str) -> Option<String> {
    let wanted = format!("\"{key}\"");
    for line in manifest.lines() {
        let line = line.split("//").next().unwrap_or("").trim();
        let Some(at) = line.find(&wanted) else {
            continue;
        };
        let Some(rest) = line[at + wanted.len()..].trim_start().strip_prefix(':') else {
            continue;
        };
        let value = rest.trim_start().strip_prefix('"')?;
        let end = value.find('"')?;
        return Some(value[..end].to_string());
    }
    None
}

/// The root manifest's `[workspace.package]` version.
fn workspace_version(manifest: &str) -> String {
    let mut in_package = false;
    for line in manifest.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_package = line == "[workspace.package]";
            continue;
        }
        if in_package {
            if let Some(rest) = line.strip_prefix("version") {
                let value = rest
                    .trim_start()
                    .strip_prefix('=')
                    .expect("the workspace version row is `version = \"..\"`")
                    .trim();
                return value.trim_matches('"').to_string();
            }
        }
    }
    panic!("the root Cargo.toml spells [workspace.package] version");
}

/// The door spelled — `pub fn pkg` with its paren (or generic list)
/// right behind it (ink's door takes the sink as a generic).
fn has_pkg_door(lib: &str) -> bool {
    const DOOR: &str = "pub fn pkg";
    for (at, _) in lib.match_indices(DOOR) {
        let after = lib[at + DOOR.len()..].chars().next();
        if after.is_some_and(|c| c == '(' || c == '<') {
            return true;
        }
    }
    false
}

#[test]
fn every_package_is_a_directory_with_its_rut_half() {
    let root = workspace_root();
    let mut found: Vec<String> = std::fs::read_dir(root.join("pkgs"))
        .expect("read pkgs dir")
        .map(|entry| {
            entry
                .expect("pkgs dir entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    found.sort();
    assert_eq!(
        found, PACKAGES,
        "pkgs/ is the repo's one package home — its rows are exactly these"
    );
    let version = workspace_version(
        &std::fs::read_to_string(root.join("Cargo.toml")).expect("read the root manifest"),
    );
    for name in PACKAGES {
        let manifest = root.join("pkgs").join(name).join("rut").join("rut.jsonc");
        let text = std::fs::read_to_string(&manifest)
            .unwrap_or_else(|e| panic!("read {}: {e}", manifest.display()));
        assert_eq!(
            manifest_field(&text, "name").as_deref(),
            Some(name),
            "{}: the rut half's manifest names its package",
            manifest.display()
        );
        assert_eq!(
            manifest_field(&text, "version").as_deref(),
            Some(version.as_str()),
            "{}: the package version is the workspace's",
            manifest.display()
        );
    }
}

#[test]
fn every_package_is_a_crate() {
    let root = workspace_root();
    for name in PACKAGES {
        let host = root.join("pkgs").join(name).join("host");
        let manifest = std::fs::read_to_string(host.join("Cargo.toml"))
            .unwrap_or_else(|e| panic!("read {}/Cargo.toml: {e}", host.display()));
        assert!(
            manifest
                .lines()
                .any(|line| line.trim() == format!("name = \"rut-{name}\"")),
            "{}/Cargo.toml: the crate is rut-{name}",
            host.display()
        );
        let lib = std::fs::read_to_string(host.join("src").join("lib.rs"))
            .unwrap_or_else(|e| panic!("read {}/src/lib.rs: {e}", host.display()));
        assert!(
            lib.contains(
                "pub const ZIP: &[u8] = include_bytes!(concat!(env!(\"OUT_DIR\"), \"/pkg.zip\"))"
            ),
            "{}/src/lib.rs: the crate's artifact is the embedded zip",
            host.display()
        );
        assert!(
            has_pkg_door(&lib),
            "{}/src/lib.rs: the crate's door is `pub fn pkg(..)`",
            host.display()
        );
        let build = std::fs::read_to_string(host.join("build.rs"))
            .unwrap_or_else(|e| panic!("read {}/build.rs: {e}", host.display()));
        assert!(
            build.contains("cargo:rerun-if-changed=../rut"),
            "{}/build.rs: the build re-embeds when the rut half changes",
            host.display()
        );
        assert!(
            build.contains("rut_native::pack_dir"),
            "{}/build.rs: the ONE packer embeds ../rut",
            host.display()
        );
    }
}

#[test]
fn the_engine_surface_lives_with_its_carrier() {
    let root = workspace_root();
    assert!(
        !root.join("pkgs/builtin").exists(),
        "the engine surface `builtin` is not a `pkgs/` row"
    );
    let dir = root.join("crates/rut-driver/builtin");
    assert!(
        dir.join("rut.jsonc").is_file(),
        "the engine surface's manifest sits beside its carrier"
    );
    assert!(
        dir.join("src/index.rut").is_file(),
        "the engine surface's source tree sits beside its carrier"
    );
    assert!(
        !dir.join("host").exists(),
        "the engine surface has no host crate — the driver embeds its files"
    );
    let manifest =
        std::fs::read_to_string(dir.join("rut.jsonc")).expect("read the engine manifest");
    assert_eq!(
        manifest_field(&manifest, "name").as_deref(),
        Some("builtin"),
        "the engine surface's manifest names `builtin`"
    );
    let version = workspace_version(
        &std::fs::read_to_string(root.join("Cargo.toml")).expect("read the root manifest"),
    );
    assert_eq!(
        manifest_field(&manifest, "version").as_deref(),
        Some(version.as_str()),
        "the engine surface's version is the workspace's"
    );
}

#[test]
fn the_embedded_zip_is_the_packers_bytes() {
    let root = workspace_root();
    for &(name, zip) in CRATE_ZIPS {
        let dir = root.join("pkgs").join(name).join("rut");
        let packed =
            rut_native::pack_dir(&dir).unwrap_or_else(|e| panic!("pack {}: {e}", dir.display()));
        assert_eq!(
            packed, zip,
            "pkgs/{name}/host's ZIP is byte-identical to `rut pack pkgs/{name}/rut`"
        );
        let bundle =
            rut_driver::Bundle::parse(zip).unwrap_or_else(|e| panic!("parse the {name} zip: {e}"));
        let root_pkg = bundle.pkgs().first().expect("the zip's root package");
        assert_eq!(
            root_pkg.name(),
            name,
            "the {name} zip's first package is the package itself"
        );
    }
    assert_eq!(CRATE_ZIPS.len(), PACKAGES.len(), "every package is a crate");
}

#[test]
fn production_reaches_no_package_by_path() {
    let mut hits = Vec::new();
    for file in production_files() {
        let rel = relative(&file);
        let Some(text) = read_utf8(&file) else {
            continue;
        };
        for (no, line) in code_lines(&text).into_iter().enumerate() {
            if line.contains("pkgs/") {
                hits.push(format!("{rel}:{}", no + 1));
            }
        }
    }
    assert!(
        hits.is_empty(),
        "no production path reaches a package — a doc comment may NAME the \
         package home, only CODE that reaches a path is refused:\n{}",
        hits.join("\n")
    );
}

#[test]
fn the_retired_lane_names_nothing() {
    let mut hits = Vec::new();
    for file in vocabulary_files() {
        let rel = relative(&file);
        if rel == GATE_FILE {
            continue;
        }
        let Some(text) = read_utf8(&file) else {
            continue;
        };
        let lower = text.to_ascii_lowercase();
        for word in RETIRED {
            if let Some(at) = lower.find(word) {
                let line = lower[..at].matches('\n').count() + 1;
                hits.push(format!("{rel}:{line}: `{word}`"));
            }
        }
        if let Some((at, word)) = std_word_hit(&lower) {
            let line = lower[..at].matches('\n').count() + 1;
            hits.push(format!("{rel}:{line}: `{word}`"));
        }
    }
    assert!(
        hits.is_empty(),
        "the retired lane names nothing (rut-std, the tree lane and their \
         vocabulary are gone):\n{}",
        hits.join("\n")
    );
}

#[test]
fn a_test_never_walks_a_package_directory() {
    let mut hits = Vec::new();
    for file in test_files() {
        let rel = relative(&file);
        if rel == GATE_FILE {
            continue;
        }
        let Some(text) = read_utf8(&file) else {
            continue;
        };
        let mut in_block = false;
        for (no, line) in text.lines().enumerate() {
            let code = code_line(line, &mut in_block);
            if names_pkgs_segment(&code) && WALK_SPELLINGS.iter().any(|w| code.contains(w)) {
                hits.push(format!("{rel}:{}", no + 1));
            }
        }
    }
    assert!(
        hits.is_empty(),
        "a test reads a package FILE or spells a `path` row — it never \
         walks a package directory into a world:\n{}",
        hits.join("\n")
    );
}
