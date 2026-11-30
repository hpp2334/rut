//! The decl root — a `type = "host"` pkg packs as its OWN bundle:
//! the root IS its declaration surface (single-package, no ledger, no
//! groups, nothing to decode), `format_version` 13 — the ONE wire
//! number, the manifest's `type` routes the root kind. The mechanism
//! tests: the pack/load round trip, the url lane (pin law,
//! name-vs-key, the leaf law), the refusal matrix, the one-wire-number
//! law over a lib root, and host-pack determinism. The CLI face
//! (`rut pack` works, `rut run` refuses) is pinned in rut-cli's
//! `decl_bundles_cli.rs`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

mod common;
use common::{empty, load, pack_bin, pack_opts, pkg_named, write_lock};

use rut_driver::Mode;

use rut_core::types::{TY_NIL, TY_OPAQUE, TY_STR};

/// The demand-side context of one loaded pkg — the read the host-row
/// pins go through (`rows_of(scope)` / `is_mounted(scope)`).
fn host_ctx(pkg: &rut_driver::Pkg) -> rut_vm::interp::HostPkgContext {
    rut_driver::Bundle::builder()
        .pkg(pkg.clone())
        .build()
        .host_pkg_ctx()
}

// ------------------------------------------------------------------
// the fixture world: a host pkg + a consumer, in scratch dirs

/// One source pkg over the auto core — the chain's graph. Closure and
/// shape refusals come back as one span-0 diagnostic.
#[allow(dead_code)] // not every suite in this file needs both lanes
fn compiled(spec: &str, src: &str) -> rut_driver::GraphOutput {
    graph_of(
        rut_driver::Session::builder()
            .bundle(rut_driver::BundleBuilder::module(spec, src, Mode::Impl).build())
            .build()
            .compile(),
    )
}

/// [`compiled`] with calc offered: core auto-rides, `calc` is an
/// ordinary pkg).
#[allow(dead_code)]
fn compiled_std(spec: &str, src: &str) -> rut_driver::GraphOutput {
    graph_of(
        rut_driver::Session::builder()
            // the root DECLARES its calc use (the structural form; the
            // offer stays the walked tree pkg)
            .bundle(
                rut_driver::Bundle::builder()
                    .pkg(
                        rut_driver::Pkg::builder(spec, src, Mode::Impl)
                            .manifest(rut_driver::Manifest::lib(spec, &["calc_host"]))
                            .build(),
                    )
                    .pkg(
                        rut_native::tree_pkg("calc_host")
                            .expect("the toolchain tree's rut/calc_host"),
                    )
                    .build(),
            )
            .entrypoint(spec)
            .build()
            .compile(),
    )
}

#[allow(dead_code)]
fn graph_of(c: Result<rut_driver::Compiled, rut_driver::RunError>) -> rut_driver::GraphOutput {
    match c {
        Ok(c) => c.graph,
        Err(e) => rut_driver::GraphOutput {
            diags: vec![rut_lexer::diag::Diag::new(
                rut_lexer::span::Span::new(0, 0),
                e.msg,
            )],
            program: None,
        },
    }
}

fn scratch(tag: &str) -> rut_testkit::Scratch {
    rut_testkit::Scratch::new(&format!("decl-bundles-{tag}"))
}

fn write(dir: &Path, rel: &str, text: &str) {
    let p = dir.join(rel);
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(p, text).unwrap();
}

/// A host manifest — the keys PREPEND (before any table).
fn host_manifest(name: &str, surface: &str) -> String {
    format!(r#"{{"name": "{name}", "type": "host", "entry": {{"type": "./{surface}"}}}}"#)
}

/// A host pkg world: one `.d.rut`, one manifest. Returns the pkg dir.
fn host_world(
    tag: &str,
    name: &str,
    surface: &str,
    decls: &str,
) -> (rut_testkit::Scratch, PathBuf) {
    let root = scratch(tag);
    let dir = root.join(name);
    write(&dir, "rut.jsonc", &host_manifest(name, surface));
    write(&dir, &format!("src/{surface}"), decls);
    (root, dir)
}

/// Rewrite one archive entry and re-seal the container — the
/// doctored-bundle fixtures.
fn resealed(bytes: &[u8], key: &str, text: &str) -> Vec<u8> {
    let mut entries: Vec<(String, Vec<u8>)> = rut_driver::bundle::parse_bundle(bytes).unwrap();
    for (n, b) in entries.iter_mut() {
        if n == key {
            *b = text.as_bytes().to_vec();
        }
    }
    rut_driver::bundle::write_bundle(&entries).unwrap()
}

/// Append one archive entry and re-seal — the fabricated-payload
/// fixtures.
fn appended(bytes: &[u8], key: &str, payload: &[u8]) -> Vec<u8> {
    let mut entries: Vec<(String, Vec<u8>)> = rut_driver::bundle::parse_bundle(bytes).unwrap();
    entries.push((key.to_string(), payload.to_vec()));
    rut_driver::bundle::write_bundle(&entries).unwrap()
}

/// Entry names of a bundle, in archive order.
fn entry_names(bytes: &[u8]) -> Vec<String> {
    rut_driver::bundle::parse_bundle(bytes)
        .unwrap()
        .into_iter()
        .map(|(n, _)| n)
        .collect()
}

// the shared harness's closed world serves the url rows here (the
// primed depot; a fetch-counting remote would count nothing — the
// bytes seam is gone, the depot vouches)

// ------------------------------------------------------------------
// the tests

#[test]
fn host_root_packs_and_loads_back() {
    let (_base, dir) = host_world(
        "roundtrip",
        "logger_host",
        "logger_host.d.rut",
        "pub host fn make_logger(tag: str) -> opaque;\npub host fn log(line: str);\n",
    );

    // pack: two entries, the surface riding as source
    let bytes = pack_bin(&dir, &empty()).expect("pack the host pkg");
    let names = entry_names(&bytes);
    assert_eq!(
        names,
        vec!["rut.jsonc".to_string(), "mod.d.rut".to_string()],
        "a host bundle is its manifest + its surface (the canonical name), nothing else: {names:?}"
    );
    // the riding manifest is the directory's own PLUS the wire rows
    // the pack door stamps (the directory grammar carries neither key;
    // the staged rows land right after the opening brace, everything
    // else byte-for-byte)
    let toml = rut_driver::bundle::parse_bundle(&bytes)
        .unwrap()
        .into_iter()
        .find(|(n, _)| n == "rut.jsonc")
        .map(|(_, b)| String::from_utf8_lossy(&b).into_owned())
        .unwrap();
    let dir_manifest = std::fs::read_to_string(dir.join("rut.jsonc")).unwrap();
    let staged = format!(
        "{}\n  \"format\": \"rutbundle\",\n  \"format_version\": 13,{}",
        &dir_manifest[..dir_manifest.find('{').unwrap() + 1],
        &dir_manifest[dir_manifest.find('{').unwrap() + 1..]
    );
    assert_eq!(toml, staged, "the dir manifest + the stamped wire rows");
    let m = rut_driver::bundle::parse_manifest(&toml).unwrap();
    assert_eq!(m.format_version, Some(13), "a decl root declares 13");

    // load: the root mounts as the pkg's host rows
    let session = rut_driver::Bundle::parse(&bytes).expect("load");
    assert_eq!(session.root(), "logger_host");
    let rows = host_ctx(pkg_named(&session, "logger_host"))
        .rows_of("logger_host")
        .expect("the decl root mounts as host rows")
        .clone();
    let mut want = BTreeMap::new();
    want.insert("make_logger".to_string(), (vec![TY_STR], TY_OPAQUE));
    want.insert("log".to_string(), (vec![TY_STR], TY_NIL));
    assert_eq!(rows, want, "the decl root mounts as host rows: {rows:?}");
}

#[test]
fn consumer_compiles_against_a_decl_bundle_url_dep() {
    // the url lane: pin law at the door, the root mounting as host
    // rows, and a consumer program compiling `use` against them —
    // the CDN-consumer shape end to end
    let (_base, dir) = host_world(
        "urllane",
        "logger_host",
        "logger_host.d.rut",
        "pub host fn log(line: str);\n",
    );
    let bytes = pack_bin(&dir, &empty()).expect("pack");
    let url = "https://cdn.test/std-v2/dist/std/logger_host.rutbundle";

    let app_base = scratch("urllane-app");
    let app = app_base.join("app");
    write(
        &app,
        "rut.jsonc",
        &format!(r#"{{"name": "app", "deps": {{"logger_host": {{"url": "{url}"}}}}}}"#),
    );
    write(
        &app,
        "src/mod.rut",
        "use logger_host::{log};\n\nentry fn main() -> nil {\n    log(\"hello from the CDN surface\");\n}\n",
    );

    let mut table = BTreeMap::new();
    table.insert(url.to_string(), bytes.clone());
    write_lock(&app, &table);
    let session = load(&app, &common::Table::from(table).depot()).expect("url load");
    assert_eq!(session.root(), "app");
    assert!(
        host_ctx(pkg_named(&session, "logger_host")).is_mounted("logger_host"),
        "the root mounting as host rows"
    );
    let units = rut_driver::Session::builder()
        .bundle(session)
        .build()
        .compile()
        .expect("compile the walk");
    assert!(
        units.graph.diags.is_empty(),
        "{}",
        units
            .graph
            .diags
            .iter()
            .map(|d| d.msg.clone())
            .collect::<Vec<_>>()
            .join("; ")
    );
    assert!(units.graph.program.is_some(), "the consumer links");
}

/// The real tree host pkgs, shim-packed: the std manifests already
/// carry their format keys (the std-cdn phase added them), so the
/// tree's `rut.jsonc` rides byte-for-byte — the point is REAL surfaces
/// (including `nmap_host`, whose surface is named `nmap.d.rut` — NOT
/// `<name>.d.rut` — and `async_host`, `engine.d.rut`: the entry's
/// own rel path keys the archive).
fn shim_tree_host(tag: &str, name: &str, surface: &str) -> (rut_testkit::Scratch, PathBuf) {
    let tree = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../rut")).join(name);
    let root = scratch(tag);
    let dir = root.join(name);
    let toml = std::fs::read_to_string(tree.join("rut.jsonc")).unwrap();
    write(&dir, "rut.jsonc", &toml);
    write(
        &dir,
        &format!("src/{surface}"),
        &std::fs::read_to_string(tree.join("src").join(surface)).unwrap(),
    );
    (root, dir)
}

#[test]
fn the_real_tree_host_pkgs_pack_and_load() {
    for (name, surface) in [
        ("ink_host", "ink_host.d.rut"),
        ("nmap_host", "nmap.d.rut"),
        ("async_host", "engine.d.rut"),
        ("core", "core.d.rut"),
    ] {
        let (_base, dir) = shim_tree_host("tree", name, surface);
        let bytes = pack_bin(&dir, &empty()).unwrap_or_else(|e| panic!("pack rut/{name}: {e}"));
        let names = entry_names(&bytes);
        assert_eq!(
            names,
            vec!["rut.jsonc".to_string(), "mod.d.rut".to_string()],
            "rut/{name}: the surface rides at the canonical name: {names:?}"
        );
        let session =
            rut_driver::Bundle::parse(&bytes).unwrap_or_else(|e| panic!("load rut/{name}: {e}"));
        assert_eq!(session.root(), name);
        // the ctx partitions the real host pkgs' rows (ink/nmap/async
        // mount host rows under their bare-name scopes); `core` mounts
        // NO host rows — the tree's own law ("core registers no host
        // bodies at all"): its builtin surface loads as the decl unit
        // it is, the kind read off the rows
        let mounted = host_ctx(pkg_named(&session, name)).is_mounted(name);
        if name == "core" {
            assert!(!mounted, "rut/{name}: core registers no host bodies");
        } else {
            assert!(mounted, "rut/{name}: the root mounts as host rows");
        }
    }
}

#[test]
fn host_pack_is_deterministic() {
    let (_base, dir) = host_world(
        "determinism",
        "h",
        "h.d.rut",
        "pub host fn f(x: i32) -> i32;\n",
    );
    let a = pack_bin(&dir, &empty()).expect("pack a");
    let b = pack_bin(&dir, &empty()).expect("pack b");
    assert_eq!(a, b, "same host dir ⇒ byte-identical bundle");
}

#[test]
fn a_lib_root_packs_the_one_wire_number_too() {
    // a lib root packs compiled under the SAME one wire number: 13 in
    // the riding manifest, compiled root, ledger, groups — the
    // `type` row (absent ⇒ lib) routes the layout, never the version
    let base = scratch("onewire");
    let lib = base.join("util");
    write(&lib, "rut.jsonc", r#"{"name": "util"}"#);
    write(
        &lib,
        "src/mod.rut",
        "pub fn twice(v: i64) -> i64 {\n    return v * 2;\n}\n",
    );
    let bytes = pack_bin(&lib, &empty()).expect("pack the lib");
    let manifest_text = rut_driver::bundle::parse_bundle(&bytes)
        .unwrap()
        .into_iter()
        .find(|(n, _)| n == "rut.jsonc")
        .map(|(_, b)| String::from_utf8_lossy(&b).into_owned())
        .unwrap();
    let m = rut_driver::bundle::parse_manifest(&manifest_text).unwrap();
    assert_eq!(
        m.format_version,
        Some(13),
        "a lib root's manifest declares 13, the current wire"
    );
    let names = entry_names(&bytes);
    assert!(names.contains(&"rut.scopes".to_string()), "{names:?}");
    assert!(names.contains(&"mod.rutc".to_string()), "{names:?}");
    // and the same dir packs byte-identically twice (no drift from the
    // host arm sharing the code path)
    assert_eq!(bytes, pack_bin(&lib, &empty()).unwrap());
}

#[test]
fn strip_refuses_on_a_host_root() {
    let (_base, dir) = host_world("strip", "h", "h.d.rut", "pub host fn f(x: i32) -> i32;\n");
    let err = pack_opts(&dir, &empty(), true).unwrap_err().to_string();
    assert!(err.contains("no symbols to strip"), "{err}");
}

#[test]
fn any_other_version_refuses_with_the_one_recipe() {
    // ONE wire number: a v9 manifest — host flavor — refuses with the
    // same uniform re-pack recipe; and 11 refuses TOO — the old lane
    // is gone, stale bytes re-pack, nothing is grandfathered
    let (_base, dir) = host_world("pairing", "h", "h.d.rut", "pub host fn f(x: i32) -> i32;\n");
    let bytes = pack_bin(&dir, &empty()).expect("pack");
    let v9_host = r#"{"format": "rutbundle", "format_version": 9, "name": "h", "type": "host", "entry": {"type": "./h.d.rut"}}"#.to_string();
    let err = rut_driver::Bundle::parse(&resealed(&bytes, "rut.jsonc", &v9_host))
        .unwrap_err()
        .to_string();
    assert!(err.contains("reads bundle format_version 13 only"), "{err}");
    assert!(err.contains("found 9"), "{err}");
    assert!(err.contains("re-pack the directory"), "{err}");

    // 11 — the retired lane — refuses the same way: the reader reads
    // ONE number, and the re-pack recipe is the migration
    let v11_host = r#"{"format": "rutbundle", "format_version": 11, "name": "h", "type": "host", "entry": {"type": "./h.d.rut"}}"#;
    let err = rut_driver::Bundle::parse(&resealed(&bytes, "rut.jsonc", v11_host))
        .unwrap_err()
        .to_string();
    assert!(err.contains("reads bundle format_version 13 only"), "{err}");
    assert!(err.contains("found 11"), "{err}");

    // a missing version refuses with the same one-line shape
    let nov =
        r#"{"format": "rutbundle", "name": "h", "type": "host", "entry": {"type": "./h.d.rut"}}"#;
    let err = rut_driver::Bundle::parse(&resealed(&bytes, "rut.jsonc", nov))
        .unwrap_err()
        .to_string();
    assert!(err.contains("found none"), "{err}");
}

#[test]
fn a_decl_root_refuses_compiled_shaped_entries() {
    let (_base, dir) = host_world("shapes", "h", "h.d.rut", "pub host fn f(x: i32) -> i32;\n");
    let bytes = pack_bin(&dir, &empty()).expect("pack");

    // a root `.rutc` in a host bundle: the contradiction refusal —
    // a host bundle's root is its surface, not a compiled unit
    let with_rutc = appended(&bytes, "mod.rutc", b"not a real program");
    let err = rut_driver::Bundle::parse(&with_rutc)
        .unwrap_err()
        .to_string();
    assert!(err.contains("a host bundle's root is its surface"), "{err}");
    assert!(err.contains("mod.rutc"), "{err}");

    // a scope ledger: no programs, no ledger
    let with_ledger = appended(&bytes, "rut.scopes", b"0 = \"h\"\n");
    let err = rut_driver::Bundle::parse(&with_ledger)
        .unwrap_err()
        .to_string();
    assert!(err.contains("no programs"), "{err}");

    // a dep group: single-package law
    let group_manifest = rut_driver::bundle::write_bundle(&[(
        "g/rut.jsonc".into(),
        br#"{"name": "g", "entry": {"lib": "./g.rut"}}"#.to_vec(),
    )])
    .unwrap();
    let entries: Vec<(String, Vec<u8>)> = rut_driver::bundle::parse_bundle(&bytes)
        .unwrap()
        .into_iter()
        .chain(rut_driver::bundle::parse_bundle(&group_manifest).unwrap())
        .collect();
    let with_group = rut_driver::bundle::write_bundle(&entries).unwrap();
    let err = rut_driver::Bundle::parse(&with_group)
        .unwrap_err()
        .to_string();
    assert!(err.contains("single-package"), "{err}");

    // a missing surface: the root IS the surface — no entry, no bundle
    let stripped: Vec<(String, Vec<u8>)> = rut_driver::bundle::parse_bundle(&bytes)
        .unwrap()
        .into_iter()
        .filter(|(n, _)| n != "mod.d.rut")
        .collect();
    let err = rut_driver::Bundle::parse(&rut_driver::bundle::write_bundle(&stripped).unwrap())
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("root is `mod.d.rut` beside the manifest"),
        "{err}"
    );
}

#[test]
fn the_retired_manifest_pin_refuses_and_the_name_key_holds_for_host_bundles() {
    let (_base, dir) = host_world(
        "pins",
        "logger_host",
        "logger_host.d.rut",
        "pub host fn log(line: str);\n",
    );
    let bytes = pack_bin(&dir, &empty()).expect("pack");
    let url = "https://cdn.test/std-v2/dist/std/logger_host.rutbundle";

    // the retired manifest pin refuses at parse (pins live in
    // rut.lock) — even value-shaped right, even with a fetcher in hand
    let wrong = "1234567890abcdef1234567890abcdef1234567890abcdef1234567890abcdef";
    let pins_base = scratch("pins-app");
    let app = pins_base.join("app");
    write(
        &app,
        "rut.jsonc",
        &format!(
            r#"{{"name": "app", "deps": {{"logger_host": {{"url": "{url}", "sha256": "{wrong}"}}}}}}"#
        ),
    );
    write(&app, "src/mod.rut", "entry fn main() -> nil {}\n");
    let mut table = BTreeMap::new();
    table.insert(url.to_string(), bytes.clone());
    let err = load(&app, &common::Table::from(table.clone()).depot())
        .unwrap_err()
        .to_string();
    assert!(err.contains("deps.logger_host: 'sha256' retired"), "{err}");
    assert!(err.contains("rut.lock"), "{err}");

    // name-vs-key: the key spells the mounted name
    let pins_base2 = scratch("pins-app2");
    let app2 = pins_base2.join("app2");
    write(
        &app2,
        "rut.jsonc",
        &format!(r#"{{"name": "app2", "deps": {{"not_logger": {{"url": "{url}"}}}}}}"#),
    );
    write(&app2, "src/mod.rut", "entry fn main() -> nil {}\n");
    write_lock(&app2, &table);
    let err = load(&app2, &common::Table::from(table).depot())
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("the bundle names itself `logger_host`"),
        "{err}"
    );
}

#[test]
fn url_host_bundle_is_a_leaf_no_fetch_walk() {
    // the leaf law: mounting a host bundle fetches THE BUNDLE and
    // nothing else — there is no closure to walk (and a bundle-internal
    // url row would be inert metadata anyway; a host manifest cannot
    // even carry one)
    let (_base, dir) = host_world(
        "leaf",
        "logger_host",
        "logger_host.d.rut",
        "pub host fn log(line: str);\n",
    );
    let bytes = pack_bin(&dir, &empty()).expect("pack");
    let url = "https://cdn.test/std-v2/dist/std/logger_host.rutbundle";

    let root_dir = scratch("leaf");
    let app = root_dir.join("app");
    write(
        &app,
        "rut.jsonc",
        &format!(
            r#"{{"name": "app", "deps": {{"pouch": {{"path": "../pouch"}}, "logger_host": {{"url": "{url}"}}}}}}"#
        ),
    );
    write(&app, "src/mod.rut", "entry fn main() -> nil {}\n");
    // the path dep needs its dir to exist (never fetched — only the
    // url row goes through the fetcher)
    let pouch = root_dir.join("pouch");
    std::fs::create_dir_all(&pouch).unwrap();
    write(&pouch, "rut.jsonc", r#"{"name": "pouch"}"#);
    write(
        &pouch,
        "src/mod.rut",
        "pub class Vec<T> {\n    items: [T];\n}\n",
    );

    let mut table = BTreeMap::new();
    table.insert(url.to_string(), bytes);
    write_lock(&app, &table);
    let session = load(&app, &common::Table::from(table).depot()).expect("load");
    assert!(
        host_ctx(pkg_named(&session, "logger_host")).is_mounted("logger_host"),
        "the leaf mounts as host rows"
    );
    // the leaf mounted; the dir dep mounted beside it — one fetch shape,
    // zero walking (the source-zip group lane mounts under the dep's
    // content identity; the bare name-half is what consumers bind)
    assert!(
        session
            .pkgs()
            .iter()
            .any(|p| rut_driver::bundle::identity::mount_name(p.name()) == "pouch"),
        "the dir dep mounted beside the leaf"
    );
}

#[test]
fn std_then_a_decl_bundle_consumer_runs_the_pattern() {
    // the embedder story end to end: the std mount (core auto-rides,
    // calc offered), then a consumer that names BOTH the ambient core
    // rows and a CDN-fetched host surface compiles + links
    let (_base, dir) = host_world(
        "embed",
        "logger_host",
        "logger_host.d.rut",
        "pub host fn log(line: str);\n",
    );
    let bytes = pack_bin(&dir, &empty()).expect("pack");
    let url = "https://cdn.test/std-v2/dist/std/logger_host.rutbundle";
    let embed_base = scratch("embed");
    let app = embed_base.join("app");
    write(
        &app,
        "rut.jsonc",
        &format!(r#"{{"name": "app", "deps": {{"logger_host": {{"url": "{url}"}}}}}}"#),
    );
    write(
        &app,
        "src/mod.rut",
        "use logger_host::{log};\n\nentry fn main() -> i32 {\n    log(\"hi\");\n    return 7;\n}\n",
    );
    let mut table = BTreeMap::new();
    table.insert(url.to_string(), bytes);
    write_lock(&app, &table);
    let session = load(&app, &common::Table::from(table).depot()).expect("load");
    let mut program = session
        .pkgs()
        .iter()
        .cloned()
        .fold(rut_driver::Bundle::builder(), |b, p| b.pkg(p));
    program =
        program.pkg(rut_native::tree_pkg("calc_host").expect("the toolchain tree's rut/calc_host"));
    let root = session.root().to_string();
    let g = rut_driver::Session::builder()
        .bundle(program.build())
        .entrypoint(&root)
        .build()
        .compile()
        .expect("compile the walk");
    assert!(
        g.graph.diags.is_empty(),
        "{}",
        g.graph
            .diags
            .iter()
            .map(|d| d.msg.clone())
            .collect::<Vec<_>>()
            .join("; ")
    );
    assert!(g.graph.program.is_some());
}
