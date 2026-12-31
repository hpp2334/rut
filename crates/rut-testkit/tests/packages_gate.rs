//! The rows-earn-the-crate law's workspace gate: `pkgs/` is the repo's
//! production user-package home — one directory per package whose
//! `rut/` is an ordinary package directory (the one address of a row's
//! source). A row carries a `host/` crate (`rut-<name>`, the package's
//! only door to a Rust host) iff its rut source declares `host
//! function` rows — the crate exists to carry their bodies. `flow`,
//! `json` and `sse` declare none: source only, no crate. The engine
//! surface `builtin` is NOT a `pkgs/` row — it lives beside its carrier
//! crate at `crates/rut-driver/builtin/` (`rut.jsonc` + `src/`,
//! embedded by `crates/rut-driver/src/builtin.rs`) and has no `host/`
//! crate. `pkgs/` holds production packages only; a test-only package
//! is a fixture under `crates/<crate>/tests/data/<name>/`, never a
//! `pkgs/` row. The gate pins the layout (a `host/` crate iff the row
//! declares host rows, the fact derived from the sources), the
//! artifact (each crate's `build.rs` embeds `../rut` through the ONE
//! packer, byte-identical to `rut pack pkgs/<name>/rut` — and the test
//! door's bytes match) and the door (`ZIP` + `pkg`), then refuses the
//! retired lane: no production code reaches a package by path, a build
//! script reaches one only through `rut_native::embed_zip`, no test
//! packs or walks a package directory by its own path, the retired
//! `rut-std` vocabulary names nothing. This file spells the words it
//! refuses, so the raw-text checks skip it (the `word_gate.rs` model).

use std::path::{Path, PathBuf};

/// The repo's production user packages — `pkgs/`'s rows.
const PACKAGES: [&str; 5] = ["flow", "http", "ink", "json", "sse"];

/// The rows that declare host rows — the ones that carry a crate
/// (`a_row_carries_a_crate_iff_it_declares_host_rows` derives the set
/// from the sources and pins it here).
const CRATED: [&str; 2] = ["http", "ink"];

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

/// The pack and walk spellings a package directory is packed or walked
/// with — a `pkgs` segment on the same line is the call's own path
/// argument. A test takes a repo package's zip through
/// `rut_testkit::package_zip`; corpus roots, fixture reads and manifest
/// rows name `pkgs` on lines of their own and stay legal.
const WALK_SPELLINGS: [&str; 6] = [
    "dir_pkgs(",
    ".pack(",
    "Packer::builder",
    "pack_dir(",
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

/// Does the row's rut source declare a `host [async] function` row? —
/// code lines only (comments stripped), the keyword sequence spelled
/// in order. THE fact the layout law reads: a row carries a crate iff
/// this answers true.
fn declares_host_rows(root: &Path, name: &str) -> bool {
    let mut files = Vec::new();
    walk_files(
        &root.join("pkgs").join(name).join("rut").join("src"),
        &mut files,
    );
    assert!(!files.is_empty(), "pkgs/{name}: the row has a source tree");
    files.iter().any(|file| {
        let text = std::fs::read_to_string(file).expect("read a package source file");
        code_lines(&text).into_iter().any(|line| {
            let words: Vec<&str> = line.split_whitespace().collect();
            words
                .windows(2)
                .any(|w| w == ["host", "function"].as_slice())
                || words
                    .windows(3)
                    .any(|w| w == ["host", "async", "function"].as_slice())
        })
    })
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
fn a_row_carries_a_crate_iff_it_declares_host_rows() {
    let root = workspace_root();
    let mut crated = Vec::new();
    for name in PACKAGES {
        let host = root.join("pkgs").join(name).join("host");
        if !declares_host_rows(&root, name) {
            assert!(
                !host.exists(),
                "pkgs/{name} declares no host row and carries no host/ crate"
            );
            continue;
        }
        crated.push(name);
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
            lib.contains("provider!("),
            "{}/src/lib.rs: the crate is a provider! ABI-v1 crate",
            host.display()
        );
        assert!(
            !lib.contains("pub const ZIP") && !has_pkg_door(&lib),
            "{}/src/lib.rs: no static ZIP/pkg door exists",
            host.display()
        );
        assert!(
            !host.join("build.rs").exists(),
            "{}/build.rs: provider crates do not build-time embed package zips",
            host.display()
        );
        let pkg_manifest =
            std::fs::read_to_string(root.join("pkgs").join(name).join("rut").join("rut.jsonc"))
                .unwrap_or_else(|e| panic!("read {name} manifest: {e}"));
        let parsed = rut_driver::parse_manifest(&pkg_manifest).expect("package manifest parses");
        assert!(
            !parsed.host.providers.is_empty(),
            "pkgs/{name}/rut/rut.jsonc declares host.providers rows"
        );
        for decl in &parsed.host.providers {
            let art = root
                .join("pkgs")
                .join(name)
                .join("rut")
                .join(&decl.artifact);
            assert!(
                art.is_file(),
                "pkgs/{name}: declared provider artifact {} is committed",
                decl.artifact
            );
        }
        // First-party host packages are WASI-first: one wasm32-wasip3
        // component row plus the browser web-wasm core-module row; no
        // native or preview1 lane remains.
        let kinds: Vec<rut_driver::ProviderKind> =
            parsed.host.providers.iter().map(|decl| decl.kind).collect();
        assert_eq!(
            kinds,
            vec![
                rut_driver::ProviderKind::Wasi,
                rut_driver::ProviderKind::WebWasm,
            ],
            "pkgs/{name}: first-party rows are wasi component + web-wasm core"
        );
        let wasi = &parsed.host.providers[0];
        assert_eq!(wasi.target, "wasm32-wasip3");
        assert_eq!(
            wasi.artifact,
            format!("host/wasi/wasm32-wasip3/{name}.wasi.wasm")
        );
        let wasi_imports: Vec<&str> = wasi.imports.iter().map(String::as_str).collect();
        let want_imports: &[&str] = if name == "ink" {
            &["wasi:cli", "wasi:clocks", "wasi:random"]
        } else {
            &["wasi:cli", "wasi:clocks", "wasi:random", "wasi:http"]
        };
        assert_eq!(
            wasi_imports, want_imports,
            "pkgs/{name}: catalog v2 WASI package groups"
        );
        let wasi_bytes = std::fs::read(
            root.join("pkgs")
                .join(name)
                .join("rut")
                .join(&wasi.artifact),
        )
        .expect("read wasi component artifact");
        assert_eq!(
            &wasi_bytes[..8],
            b"\0asm\x0d\0\x01\0",
            "pkgs/{name}: wasi artifact is a component-model binary"
        );
        let web = &parsed.host.providers[1];
        assert_eq!(web.target, "wasm32-unknown-unknown");
        assert_eq!(web.artifact, format!("host/web-wasm/{name}.web.wasm"));
        assert_eq!(
            web.imports.iter().map(String::as_str).collect::<Vec<_>>(),
            if name == "ink" {
                vec!["browser:console"]
            } else {
                vec!["browser:fetch"]
            }
        );
        let web_bytes = std::fs::read(root.join("pkgs").join(name).join("rut").join(&web.artifact))
            .expect("read web-wasm artifact");
        assert_eq!(
            &web_bytes[..4],
            b"\0asm",
            "pkgs/{name}: web-wasm core module"
        );
        assert_ne!(
            &web_bytes[..8],
            b"\0asm\x0d\0\x01\0",
            "pkgs/{name}: web-wasm row stays a core module, not a component"
        );
        for retired in [
            format!("host/wasi/wasm32-wasip1/{name}.wasi.wasm"),
            format!("host/native/x86_64-unknown-linux-gnu/lib{name}_provider.so"),
        ] {
            assert!(
                !root
                    .join("pkgs")
                    .join(name)
                    .join("rut")
                    .join(&retired)
                    .exists(),
                "pkgs/{name}: retired artifact {retired} is gone"
            );
        }
    }
    assert_eq!(
        crated, CRATED,
        "the rows that declare host rows are exactly these"
    );
    // no manifest anywhere names a crate for a pure-rut row
    let mut manifests = Vec::new();
    for base in ["crates", "examples", "benches"] {
        for entry in std::fs::read_dir(root.join(base)).expect("read a root family") {
            manifests.push(entry.expect("dir entry").path().join("Cargo.toml"));
        }
    }
    for entry in std::fs::read_dir(root.join("pkgs")).expect("read pkgs") {
        manifests.push(
            entry
                .expect("pkgs entry")
                .path()
                .join("host")
                .join("Cargo.toml"),
        );
    }
    manifests.push(root.join("Cargo.toml"));
    for manifest in manifests {
        let Ok(text) = std::fs::read_to_string(&manifest) else {
            continue;
        };
        for name in PACKAGES.into_iter().filter(|n| !CRATED.contains(n)) {
            assert!(
                !text.contains(&format!("name = \"rut-{name}\"")),
                "{}: no crate names the pure-rut row {name}",
                manifest.display()
            );
        }
    }
    // the test kit no longer dev-deps the old host crates
    let testkit = std::fs::read_to_string(root.join("crates/rut-testkit/Cargo.toml"))
        .expect("read testkit manifest");
    for banned in ["rut-http", "rut-ink"] {
        assert!(
            !testkit.contains(banned),
            "crates/rut-testkit/Cargo.toml: retired static host dep `{banned}`"
        );
    }
}

#[test]
fn a_build_script_reaches_a_package_through_the_embed_door() {
    let root = workspace_root();
    let mut scripts = Vec::new();
    for entry in std::fs::read_dir(root.join("crates")).expect("read crates") {
        scripts.push(entry.expect("crates entry").path().join("build.rs"));
    }
    for base in ["pkgs", "examples", "benches"] {
        for entry in std::fs::read_dir(root.join(base)).expect("read a root family") {
            let dir = entry.expect("dir entry").path();
            scripts.push(dir.join("build.rs"));
            scripts.push(dir.join("host").join("build.rs"));
        }
    }
    let mut seen = Vec::new();
    for script in &scripts {
        let Some(text) = std::fs::read_to_string(script).ok() else {
            continue; // no build script here
        };
        seen.push(relative(script));
        for (no, line) in code_lines(&text).into_iter().enumerate() {
            if line.contains("pkgs/") {
                assert!(
                    line.contains("rut_native::embed_zip("),
                    "{}:{}: a build script names a package only through the embed door",
                    relative(script),
                    no + 1
                );
            }
        }
    }
    for want in ["crates/rut-wasm/build.rs", "benches/probe/build.rs"] {
        assert!(
            seen.iter().any(|s| s == want),
            "the walk found {want}: {seen:?}"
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
    for name in PACKAGES {
        let dir = root.join("pkgs").join(name).join("rut");
        let packed =
            rut_native::pack_dir(&dir).unwrap_or_else(|e| panic!("pack {}: {e}", dir.display()));
        assert_eq!(
            rut_testkit::package_zip(name),
            packed,
            "the test door answers the packer's bytes over pkgs/{name}/rut"
        );
        let bundle = rut_driver::Bundle::parse(&packed)
            .unwrap_or_else(|e| panic!("parse the {name} zip: {e}"));
        let root_pkg = bundle.pkgs().first().expect("the zip's root package");
        assert_eq!(root_pkg.name(), name);
        if CRATED.contains(&name) {
            assert!(
                !root_pkg.manifest().host.providers.is_empty(),
                "the {name} package zip carries its declared provider artifacts"
            );
            assert!(
                !root_pkg.providers().is_empty(),
                "the {name} bundle carries the exact provider file records"
            );
        } else {
            assert!(root_pkg.manifest().host.providers.is_empty());
        }
    }
    // every committed fixture package packs and parses cleanly
    let fixtures = root.join("crates/rut-testkit/tests/data/provider-fixtures");
    let mut ids: Vec<String> = std::fs::read_dir(&fixtures)
        .expect("read fixture root")
        .filter_map(|e| {
            let p = e.ok()?.path();
            if p.is_dir() {
                Some(p.file_name()?.to_string_lossy().into_owned())
            } else {
                None
            }
        })
        .collect();
    ids.sort();
    assert!(!ids.is_empty());
    for id in ids {
        let bundle = rut_testkit::fixture_package(&id);
        let root_pkg = bundle.pkgs().first().expect("fixture root pkg");
        let dir = rut_testkit::fixture_package_dir(&id);
        // Every fixture directory names its package, with the one hyphenated
        // fixture directory (`rust-host`) pinning its bare package spelling
        // (`rust_host` — bare package names are [A-Za-z0-9_]+).
        let expected = if id == "rust-host" {
            "rust_host"
        } else {
            id.as_str()
        };
        assert_eq!(
            root_pkg.name(),
            expected,
            "fixture {id}: directory name pins the package name"
        );
        let decls = &root_pkg.manifest().host.providers;
        assert!(!decls.is_empty(), "fixture {id} declares its provider rows");
        for decl in decls {
            assert!(
                matches!(
                    decl.kind,
                    rut_driver::ProviderKind::Wasi
                        | rut_driver::ProviderKind::WebWasm
                        | rut_driver::ProviderKind::Rust
                ),
                "fixture {id}: provider row is wasi, web-wasm or rust (no native lane)"
            );
        }
        let native = dir.join("host").join("native");
        let mut native_files = Vec::new();
        if native.exists() {
            walk_files(&native, &mut native_files);
        }
        assert!(
            native_files.is_empty(),
            "fixture {id}: no host/native artifact files remain: {native_files:?}"
        );
        let rust_only = decls
            .iter()
            .all(|d| d.kind == rut_driver::ProviderKind::Rust);
        if rust_only {
            assert!(
                root_pkg.providers().is_empty(),
                "fixture {id}: a kind:\"rust\" declaration carries no provider artifact records"
            );
            let host = dir.join("host");
            let mut files = Vec::new();
            if host.exists() {
                walk_files(&host, &mut files);
            }
            assert!(
                files.is_empty(),
                "fixture {id}: a kind:\"rust\" declaration carries no artifact files under host/: {files:?}"
            );
            for decl in decls {
                assert!(
                    decl.target.is_empty() && decl.artifact.is_empty() && decl.imports.is_empty(),
                    "fixture {id}: rust provider row has no target/artifact/imports"
                );
            }
        } else {
            assert!(
                !root_pkg.providers().is_empty(),
                "fixture {id} carries its provider file records"
            );
        }
    }
}

/// The retired native lane is gone from shipped package trees and the
/// ledger: no `host/native/**` file under `pkgs/`, the fixtures or the
/// examples, and `provider.lock.json` carries no native row.
#[test]
fn no_native_provider_artifacts_or_ledger_rows_remain() {
    let root = workspace_root();
    let mut files = Vec::new();
    walk_files(&root.join("pkgs"), &mut files);
    walk_files(&root.join("examples"), &mut files);
    walk_files(
        &root.join("crates/rut-testkit/tests/data/provider-fixtures"),
        &mut files,
    );
    let hits: Vec<String> = files
        .iter()
        .map(|file| relative(file))
        .filter(|rel| rel.contains("/host/native/"))
        .collect();
    assert!(
        hits.is_empty(),
        "the native provider lane is gone from package trees:\n{}",
        hits.join("\n")
    );
    let ledger =
        std::fs::read_to_string(root.join("provider.lock.json")).expect("read provider.lock.json");
    for needle in ["\"kind\": \"native\"", "\"artifact_path\": \"host/native/"] {
        assert!(
            !ledger.contains(needle),
            "provider.lock.json carries no native row (`{needle}`)"
        );
    }
}

/// The `kind: "rust"` declaration has one exact closed shape and no artifact
/// lane: the committed fixture and the example package both declare it with
/// no `host/` file, external artifact fields are refused, provider file
/// records pointing at a rust row refuse, and an extra `host/rust/**` file
/// is refused by the one packer.
#[test]
fn rust_provider_declarations_carry_no_artifact_and_refuse_external_fields() {
    let root = workspace_root();
    for dir in [
        rut_testkit::fixture_package_dir("rust-host"),
        root.join("examples/rust-embed-host/rust_host"),
    ] {
        let rel = relative(&dir);
        let text = std::fs::read_to_string(dir.join("rut.jsonc"))
            .unwrap_or_else(|e| panic!("read {rel}/rut.jsonc: {e}"));
        let parsed = rut_driver::parse_manifest(&text)
            .unwrap_or_else(|e| panic!("{rel}: manifest parses: {e}"));
        let rows: Vec<_> = parsed
            .host
            .providers
            .iter()
            .filter(|d| d.kind == rut_driver::ProviderKind::Rust)
            .collect();
        assert_eq!(rows.len(), 1, "{rel}: exactly one kind:rust row");
        for row in &rows {
            assert_eq!(row.abi, 1, "{rel}: rust row abi is 1");
            assert!(row.target.is_empty(), "{rel}: rust row has no target");
            assert!(row.artifact.is_empty(), "{rel}: rust row has no artifact");
            assert!(row.imports.is_empty(), "{rel}: rust row has no imports");
        }
        let host = dir.join("host");
        let mut files = Vec::new();
        if host.exists() {
            walk_files(&host, &mut files);
        }
        assert!(
            files.is_empty(),
            "{rel}: no provider artifact files exist under host/: {files:?}"
        );
    }

    // The fixture provider crate uses the in-process Rust API, never the
    // external artifact SDK.
    let provider_manifest = std::fs::read_to_string(
        rut_testkit::fixture_package_dir("rust-host").join("provider/Cargo.toml"),
    )
    .expect("read fixture provider manifest");
    assert!(
        provider_manifest.contains("rut-host ="),
        "fixture provider crate depends on rut-host"
    );
    assert!(
        !provider_manifest.contains("rut-provider"),
        "fixture provider crate does not use the external provider SDK"
    );

    // External artifact fields inside a rust row are refused loudly.
    for field in [
        r#""target": "x86_64-unknown-linux-gnu""#,
        r#""artifact": "host/rust/rust_host.wasm""#,
        r#""imports": ["browser:console"]"#,
        r#""entry": "rust_host""#,
    ] {
        let manifest = format!(
            r#"{{"name": "rust_host", "host": {{"providers": [{{"kind": "rust", "abi": 1, {field}}}]}}}}"#
        );
        assert!(
            rut_driver::parse_manifest(&manifest).is_err(),
            "rust row refuses external field {field}"
        );
    }

    // Provider file records pointing at a rust declaration are refused.
    let manifest = rut_driver::parse_manifest(
        r#"{"name": "rust_host", "host": {"providers": [{"kind": "rust", "abi": 1}]}}"#,
    )
    .expect("rust manifest parses");
    let refused = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ =
            rut_driver::Pkg::builder("rust_host", "export host function ping(x: i32) -> i32;\n")
                .manifest(manifest)
                .provider_files(vec![rut_driver::ProviderFileRecord {
                    path: "host/rust/rust_host.wasm".to_string(),
                    bytes: vec![0],
                }])
                .build();
    }));
    assert!(
        refused.is_err(),
        "provider_files pointing at a rust declaration must refuse"
    );

    // The one packer refuses an extra host/rust/** file beside a rust row.
    let scratch = rut_testkit::Scratch::new("rust-provider-extra");
    let dir = scratch.join("rust_host");
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::create_dir_all(dir.join("host/rust")).unwrap();
    std::fs::write(
        dir.join("rut.jsonc"),
        r#"{"name": "rust_host", "host": {"providers": [{"kind": "rust", "abi": 1}]}}"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("src/index.rut"),
        "export host function ping(x: i32) -> i32;\n",
    )
    .unwrap();
    std::fs::write(dir.join("host/rust/extra.wasm"), b"extra").unwrap();
    let err = rut_native::pack_dir(&dir).expect_err("extra rust artifact refuses");
    assert!(
        err.to_string()
            .contains("undeclared provider file 'host/rust/extra.wasm'"),
        "{err}"
    );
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
        "a test reads a package FILE, takes its zip through \
         `rut_testkit::package_zip`, or spells a `path` row — it never \
         packs or walks a package directory by its own path:\n{}",
        hits.join("\n")
    );
}
