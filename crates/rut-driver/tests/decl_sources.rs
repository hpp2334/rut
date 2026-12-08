//! The decl root — a `type = "host"` pkg packs as its own source zip:
//! the root IS its declaration surface (single-package, no groups), the
//! manifest's `type` routes the root kind. The mechanism tests: the
//! pack/load round trip, the url lane (pin law, the leaf law), the host
//! tree as FILES under `src/`, and host-pack determinism. The CLI face
//! (`rut pack` works, `rut run` refuses) is pinned in rut-cli's
//! `decl_sources_cli.rs`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

mod common;
use common::{empty, load, pack_zip, pkg_named, write_lock};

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

fn scratch(tag: &str) -> rut_testkit::Scratch {
    rut_testkit::Scratch::new(&format!("decl-sources-{tag}"))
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

    // pack: the manifest + the surface file under `src/` — the one
    // source tree
    let bytes = pack_zip(&dir, &empty()).expect("pack the host pkg");
    let entries = rut_driver::bundle::read_srczip(&bytes).expect("read the zip");
    let names: Vec<String> = entries.iter().map(|(n, _)| n.clone()).collect();
    assert_eq!(
        names,
        vec!["rut.jsonc".to_string(), "src/logger_host.d.rut".to_string()],
        "a host source zip is its manifest + its surface file: {names:?}"
    );
    // the riding manifest is the directory's own (no wire rows exist)
    let staged = entries
        .iter()
        .find(|(n, _)| n == "rut.jsonc")
        .map(|(_, b)| String::from_utf8_lossy(b).into_owned())
        .unwrap();
    let dir_manifest = std::fs::read_to_string(dir.join("rut.jsonc")).unwrap();
    assert_eq!(staged, dir_manifest, "the manifest rides byte-for-byte");

    // load: the root mounts as the pkg's host rows
    let session = rut_driver::Bundle::parse(&bytes).expect("load");
    assert!(session.is_host(), "the root's manifest says host");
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
fn consumer_compiles_against_a_decl_source_zip_url_dep() {
    // the url lane: pin law at the door, the root mounting as host
    // rows, and a consumer program compiling `use` against them —
    // the CDN-consumer shape end to end
    let (_base, dir) = host_world(
        "urllane",
        "logger_host",
        "logger_host.d.rut",
        "pub host fn log(line: str);\n",
    );
    let bytes = pack_zip(&dir, &empty()).expect("pack");
    let url = "https://cdn.test/std-v2/dist/std/logger_host.zip";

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

/// The real tree host pkgs, shim-packed: the std manifests ride
/// byte-for-byte, and the surface file rides under `src/` (including
/// `async_host`'s `engine.d.rut` — NOT `<name>.d.rut` — the entry's own
/// rel path keys the archive). `core_host` is the engine's host pkg;
/// `core` is an ordinary lib now (compiled and auto-offered, never
/// packed as a host decl root).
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
        ("async_host", "engine.d.rut"),
        ("core_host", "core.d.rut"),
    ] {
        let (_base, dir) = shim_tree_host("tree", name, surface);
        let bytes = pack_zip(&dir, &empty()).unwrap_or_else(|e| panic!("pack rut/{name}: {e}"));
        let entries = rut_driver::bundle::read_srczip(&bytes).expect("read the zip");
        let names: Vec<String> = entries.iter().map(|(n, _)| n.clone()).collect();
        assert_eq!(
            names,
            vec!["rut.jsonc".to_string(), format!("src/{surface}")],
            "rut/{name}: the surface file rides under src/: {names:?}"
        );
        let session =
            rut_driver::Bundle::parse(&bytes).unwrap_or_else(|e| panic!("load rut/{name}: {e}"));
        assert!(session.is_host(), "rut/{name}: the root says host");
        assert_eq!(session.root(), name);
        // every real host pkg mounts its rows under the bare-name scope
        let mounted = host_ctx(pkg_named(&session, name)).is_mounted(name);
        assert!(mounted, "rut/{name}: the root mounts as host rows");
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
    let a = pack_zip(&dir, &empty()).expect("pack a");
    let b = pack_zip(&dir, &empty()).expect("pack b");
    assert_eq!(a, b, "same host dir ⇒ byte-identical source zip");
}

#[test]
fn the_retired_manifest_pin_refuses() {
    let (_base, dir) = host_world(
        "pins",
        "logger_host",
        "logger_host.d.rut",
        "pub host fn log(line: str);\n",
    );
    let bytes = pack_zip(&dir, &empty()).expect("pack");
    let url = "https://cdn.test/std-v2/dist/std/logger_host.zip";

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
    let err = load(&app, &common::Table::from(table).depot())
        .unwrap_err()
        .to_string();
    assert!(err.contains("deps.logger_host: 'sha256' retired"), "{err}");
    assert!(err.contains("rut.lock"), "{err}");
}

#[test]
fn url_host_source_zip_is_a_leaf_no_fetch_walk() {
    // the leaf law: mounting a host source zip fetches THAT ZIP and
    // nothing else — there is no closure to walk (a host manifest
    // cannot carry a deps table)
    let (_base, dir) = host_world(
        "leaf",
        "logger_host",
        "logger_host.d.rut",
        "pub host fn log(line: str);\n",
    );
    let bytes = pack_zip(&dir, &empty()).expect("pack");
    let url = "https://cdn.test/std-v2/dist/std/logger_host.zip";

    let root_dir = scratch("leaf");
    let app = root_dir.join("app");
    write(
        &app,
        "rut.jsonc",
        &format!(
            r#"{{"name": "app", "deps": {{"gen": {{"path": "../gen"}}, "logger_host": {{"url": "{url}"}}}}}}"#
        ),
    );
    write(&app, "src/mod.rut", "entry fn main() -> nil {}\n");
    // the path dep needs its dir to exist (never fetched — only the
    // url row goes through the fetcher)
    let gen = root_dir.join("gen");
    std::fs::create_dir_all(&gen).unwrap();
    write(&gen, "rut.jsonc", r#"{"name": "gen"}"#);
    write(
        &gen,
        "src/mod.rut",
        "pub struct Box<T> {\n    items: [T];\n}\n",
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
            .any(|p| rut_driver::bundle::identity::mount_name(p.name()) == "gen"),
        "the dir dep mounted beside the leaf"
    );
}

#[test]
fn std_then_a_decl_source_zip_consumer_runs_the_pattern() {
    // the embedder story end to end: the std mount (core auto-rides,
    // a host surface offered), then a consumer that names BOTH the
    // ambient core rows and a CDN-fetched host surface compiles + links
    let (_base, dir) = host_world(
        "embed",
        "logger_host",
        "logger_host.d.rut",
        "pub host fn log(line: str);\n",
    );
    let bytes = pack_zip(&dir, &empty()).expect("pack");
    let url = "https://cdn.test/std-v2/dist/std/logger_host.zip";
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
    program = program.pkg(
        rut_native::tree_pkg("strbuild_host").expect("the toolchain tree's rut/strbuild_host"),
    );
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
