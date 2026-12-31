//! A package with host rows packs as its own source zip: the root IS
//! its module tree (single-package, no groups). The mechanism tests:
//! the pack/load round trip, the url lane (pin law, the leaf law), the
//! row tree as FILES under `src/`, and pack determinism.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

mod common;
use common::{empty, load, pack_zip, pkg_named, write_lock};
use rut_driver::Spec;

use rut_abi::shape::{Shape, TY_NIL, TY_OPAQUE, TY_STRING};

/// The emitted host demand rows of a declared host pkg, exercised by an
/// app that calls the rows.
fn demands_of(
    pkg: &rut_driver::Pkg,
    package: &str,
    app_src: &str,
) -> BTreeMap<String, (Vec<Shape>, Shape)> {
    let program = rut_driver::Bundle::builder()
        .pkg(pkg.clone())
        .pkg(
            rut_driver::Pkg::builder("app", app_src)
                .manifest(rut_driver::Manifest::lib("app", &[package]))
                .build(),
        )
        .root("app")
        .build();
    let compiled = rut_driver::Session::builder()
        .bundle(program)
        .build()
        .compile()
        .expect("composes");
    assert!(
        compiled.diags().is_empty(),
        "demands compile: {:?}",
        compiled.diags()
    );
    compiled
        .emitted()
        .expect("emitted")
        .host_demands
        .iter()
        .map(|r| (r.leaf.clone(), (r.params.clone(), r.ret)))
        .collect()
}

// ------------------------------------------------------------------
// the fixture world: a host-row pkg + a consumer, in scratch dirs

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

/// A package manifest — the keys PREPEND (before any table).
fn pkg_manifest(name: &str) -> String {
    format!(r#"{{"name": "{name}"}}"#)
}

/// A host-row pkg world: one `src/index.rut`, one manifest. Returns the
/// pkg dir.
fn pkg_world(tag: &str, name: &str, decls: &str) -> (rut_testkit::Scratch, PathBuf) {
    let root = scratch(tag);
    let dir = root.join(name);
    write(&dir, "rut.jsonc", &pkg_manifest(name));
    write(&dir, "src/index.rut", decls);
    (root, dir)
}

// the shared harness's closed world serves the url rows here (the
// primed depot; a fetch-counting remote would count nothing — the
// bytes seam is gone, the depot vouches)

// ------------------------------------------------------------------
// the tests

#[test]
fn host_row_pkg_packs_and_loads_back() {
    let (_base, dir) = pkg_world(
        "roundtrip",
        "logger",
        "export host function make_logger(tag: string) -> opaque;\nexport host function log(line: string);\n",
    );

    // pack: the manifest + the root module under `src/` — the one
    // source tree
    let bytes = pack_zip(&dir, &empty()).expect("pack the pkg");
    let entries = rut_driver::bundle::read_srczip(&bytes).expect("read the zip");
    let names: Vec<String> = entries.iter().map(|(n, _)| n.clone()).collect();
    assert_eq!(
        names,
        vec!["rut.jsonc".to_string(), "src/index.rut".to_string()],
        "a source zip is its manifest + its root module: {names:?}"
    );
    // the riding manifest is the directory's own (no wire rows exist)
    let staged = entries
        .iter()
        .find(|(n, _)| n == "rut.jsonc")
        .map(|(_, b)| String::from_utf8_lossy(b).into_owned())
        .unwrap();
    let dir_manifest = std::fs::read_to_string(dir.join("rut.jsonc")).unwrap();
    assert_eq!(staged, dir_manifest, "the manifest rides byte-for-byte");

    // load: the root's host rows derive from its own source
    let session = rut_driver::Bundle::parse(&bytes).expect("load");
    assert_eq!(session.root_spec().map(Spec::pkg), Some("logger"));
    let rows = demands_of(
        pkg_named(&session, "logger"),
        "logger",
        "import { make_logger, log } from \"logger\";\noffer function main() { let l = make_logger(\"t\"); log(\"x\"); }\n",
    );
    let mut want = BTreeMap::new();
    want.insert(
        "make_logger".to_string(),
        (vec![Shape::elem(TY_STRING)], Shape::elem(TY_OPAQUE)),
    );
    want.insert(
        "log".to_string(),
        (vec![Shape::elem(TY_STRING)], Shape::elem(TY_NIL)),
    );
    assert_eq!(rows, want, "the rows derive path-flat: {rows:?}");
}

#[test]
fn consumer_compiles_against_a_host_row_source_zip_url_dep() {
    // the url lane: pin law at the door, the dep's rows deriving from
    // its own source, and a consumer program compiling `use` against
    // them — the CDN-consumer shape end to end
    let (_base, dir) = pkg_world(
        "urllane",
        "logger",
        "export host function log(line: string);\n",
    );
    let bytes = pack_zip(&dir, &empty()).expect("pack");
    let url = "https://cdn.test/std-v2/dist/std/logger.zip";

    let app_base = scratch("urllane-app");
    let app = app_base.join("app");
    write(
        &app,
        "rut.jsonc",
        &format!(r#"{{"name": "app", "deps": {{"logger": {{"url": "{url}"}}}}}}"#),
    );
    write(
        &app,
        "src/index.rut",
        "import { log } from \"logger\";\n\noffer function main() -> nil {\n    log(\"hello from the CDN surface\");\n}\n",
    );

    let mut table = BTreeMap::new();
    table.insert(url.to_string(), bytes.clone());
    write_lock(&app, &table);
    let session = load(&app, &common::Table::from(table).depot()).expect("url load");
    assert_eq!(session.root_spec().map(Spec::pkg), Some("app"));
    let units = rut_driver::Session::builder()
        .bundle(session)
        .build()
        .compile()
        .expect("compile the walk");
    assert!(
        !units
            .emitted()
            .map(|e| e.host_demands.is_empty())
            .unwrap_or(true),
        "the dep's rows derive from its own source"
    );
    assert!(
        common::GraphOutput::from_compiled(units.clone())
            .diags
            .is_empty(),
        "{}",
        units
            .diags()
            .iter()
            .map(|d| d.message.clone())
            .collect::<Vec<_>>()
            .join("; ")
    );
    assert!(
        common::GraphOutput::from_compiled(units.clone())
            .program
            .is_some(),
        "the consumer links"
    );
}

/// The real package roots, shim-packed: the manifests ride
/// byte-for-byte, and the root module rides under `src/`. `flow` is an
/// ordinary single-file pure source package (`flow` declares no host
/// rows — the pairs merged, there is no `*_host` pkg) with no path dep,
/// so the root shim copies it whole. A wasi-first host package (the
/// `kind:"wasi"` target `wasm32-wasip3` channel) packs and loads back
/// with its declared provider artifacts.
fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let src = entry.path();
        let dst = to.join(entry.file_name());
        if src.is_dir() {
            copy_tree(&src, &dst);
        } else {
            std::fs::copy(&src, &dst).unwrap();
        }
    }
}

fn shim_pkg_root(tag: &str, name: &str) -> (rut_testkit::Scratch, PathBuf) {
    let tree = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../pkgs"))
        .join(name)
        .join("rut");
    let root = scratch(tag);
    let dir = root.join(name);
    copy_tree(&tree, &dir);
    (root, dir)
}

#[test]
fn the_real_package_roots_pack_and_load() {
    let name = "flow";
    let (_base, dir) = shim_pkg_root("pkg", name);
    let bytes = pack_zip(&dir, &empty()).unwrap_or_else(|e| panic!("pack pkgs/{name}/rut: {e}"));
    let entries = rut_driver::bundle::read_srczip(&bytes).expect("read the zip");
    let names: Vec<String> = entries.iter().map(|(n, _)| n.clone()).collect();
    assert_eq!(
        names,
        vec!["rut.jsonc".to_string(), "src/index.rut".to_string()],
        "pkgs/{name}/rut: the root module rides under src/: {names:?}"
    );
    let session =
        rut_driver::Bundle::parse(&bytes).unwrap_or_else(|e| panic!("load pkgs/{name}/rut: {e}"));
    assert_eq!(session.root_spec().map(Spec::pkg), Some(name));
    let has_decl = session
        .pkgs()
        .iter()
        .any(|p| p.src().contains("host function"));
    assert!(
        !has_decl,
        "pkgs/{name}/rut: a pure package declares no host rows"
    );
}

#[test]
fn wasi_p3_host_package_packs_and_loads_back() {
    let root = scratch("wasi-p3-pkg");
    let dir = root.join("ink");
    write(
        &dir,
        "rut.jsonc",
        r#"{
  "name": "ink",
  "host": {
    "providers": [
      { "kind": "wasi", "target": "wasm32-wasip3",
        "artifact": "host/wasi/wasm32-wasip3/ink.wasi.wasm", "abi": 1,
        "imports": ["wasi:cli", "wasi:clocks", "wasi:random"] },
      { "kind": "web-wasm", "target": "wasm32-unknown-unknown",
        "artifact": "host/web-wasm/ink.web.wasm", "abi": 1,
        "imports": ["browser:console"] }
    ]
  }
}"#,
    );
    write(
        &dir,
        "src/index.rut",
        "export host function log(line: string);\n",
    );
    write(
        &dir,
        "host/wasi/wasm32-wasip3/ink.wasi.wasm",
        "wasi-p3-component",
    );
    write(&dir, "host/web-wasm/ink.web.wasm", "web-wasm-bytes");
    let bytes = pack_zip(&dir, &empty()).expect("pack wasi p3 host package");
    let entries = rut_driver::bundle::read_srczip(&bytes).expect("read the zip");
    let names: Vec<String> = entries.iter().map(|(n, _)| n.clone()).collect();
    assert_eq!(
        names,
        vec![
            "rut.jsonc".to_string(),
            "host/wasi/wasm32-wasip3/ink.wasi.wasm".to_string(),
            "host/web-wasm/ink.web.wasm".to_string(),
            "src/index.rut".to_string(),
        ]
    );
    let session = rut_driver::Bundle::parse(&bytes).expect("load wasi p3 host package");
    let pkg = pkg_named(&session, "ink");
    assert_eq!(pkg.manifest().host.providers.len(), 2);
    assert_eq!(pkg.manifest().host.providers[0].target, "wasm32-wasip3");
    assert_eq!(
        pkg.manifest().host.providers[0].imports,
        vec!["wasi:cli", "wasi:clocks", "wasi:random"]
    );
    assert_eq!(pkg.providers().len(), 2);
    assert!(pkg.src().contains("export host function log"));
}

#[test]
fn host_pack_is_deterministic() {
    let (_base, dir) = pkg_world(
        "determinism",
        "h",
        "export host function f(x: int32) -> int32;\n",
    );
    let a = pack_zip(&dir, &empty()).expect("pack a");
    let b = pack_zip(&dir, &empty()).expect("pack b");
    assert_eq!(a, b, "same pkg dir ⇒ byte-identical source zip");
}

#[test]
fn the_retired_manifest_pin_refuses() {
    let (_base, dir) = pkg_world(
        "pins",
        "logger",
        "export host function log(line: string);\n",
    );
    let bytes = pack_zip(&dir, &empty()).expect("pack");
    let url = "https://cdn.test/std-v2/dist/std/logger.zip";

    // the retired manifest pin refuses at parse (pins live in
    // rut.lock) — even value-shaped right, even with a fetcher in hand
    let wrong = "1234567890abcdef1234567890abcdef1234567890abcdef1234567890abcdef";
    let pins_base = scratch("pins-app");
    let app = pins_base.join("app");
    write(
        &app,
        "rut.jsonc",
        &format!(
            r#"{{"name": "app", "deps": {{"logger": {{"url": "{url}", "sha256": "{wrong}"}}}}}}"#
        ),
    );
    write(&app, "src/index.rut", "offer function main() -> nil {}\n");
    let mut table = BTreeMap::new();
    table.insert(url.to_string(), bytes.clone());
    let err = load(&app, &common::Table::from(table).depot())
        .unwrap_err()
        .to_string();
    assert!(err.contains("deps.logger: 'sha256' retired"), "{err}");
    assert!(err.contains("rut.lock"), "{err}");
}

#[test]
fn a_url_source_zip_is_a_leaf_no_fetch_walk() {
    // the leaf law: mounting a source zip fetches THAT ZIP and nothing
    // else — url deps are leaves, there is no closure beyond them to
    // walk (a path dep beside it mounts from the tree)
    let (_base, dir) = pkg_world(
        "leaf",
        "logger",
        "export host function log(line: string);\n",
    );
    let bytes = pack_zip(&dir, &empty()).expect("pack");
    let url = "https://cdn.test/std-v2/dist/std/logger.zip";

    let root_dir = scratch("leaf");
    let app = root_dir.join("app");
    write(
        &app,
        "rut.jsonc",
        &format!(
            r#"{{"name": "app", "deps": {{"gen": {{"path": "../gen"}}, "logger": {{"url": "{url}"}}}}}}"#
        ),
    );
    write(&app, "src/index.rut", "offer function main() -> nil {}\n");
    // the path dep needs its dir to exist (never fetched — only the
    // url row goes through the fetcher)
    let gen = root_dir.join("gen");
    std::fs::create_dir_all(&gen).unwrap();
    write(&gen, "rut.jsonc", r#"{"name": "gen"}"#);
    write(
        &gen,
        "src/index.rut",
        "export struct Box<T> {\n    items: [T];\n}\n",
    );

    let mut table = BTreeMap::new();
    table.insert(url.to_string(), bytes);
    write_lock(&app, &table);
    let session = load(&app, &common::Table::from(table).depot()).expect("load");
    assert!(
        pkg_named(&session, "logger")
            .src()
            .contains("export host function log"),
        "the leaf's rows mount"
    );
    // the leaf mounted; the dir dep mounted beside it — one fetch shape,
    // zero walking (the source-zip group lane mounts under the dep's
    // content identity; the bare name-half is what consumers bind)
    assert!(
        session.pkgs().iter().any(|p| p.name() == "gen"),
        "the dir dep mounted beside the leaf"
    );
}

#[test]
fn std_then_a_host_row_source_zip_consumer_runs_the_pattern() {
    // the embedder story end to end: the std mount (core auto-rides, a
    // std pkg offered), then a consumer that names BOTH the ambient
    // core rows and a CDN-fetched host surface compiles + links
    let (_base, dir) = pkg_world(
        "embed",
        "logger",
        "export host function log(line: string);\n",
    );
    let bytes = pack_zip(&dir, &empty()).expect("pack");
    let url = "https://cdn.test/std-v2/dist/std/logger.zip";
    let embed_base = scratch("embed");
    let app = embed_base.join("app");
    write(
        &app,
        "rut.jsonc",
        &format!(r#"{{"name": "app", "deps": {{"logger": {{"url": "{url}"}}}}}}"#),
    );
    write(
        &app,
        "src/index.rut",
        "import { log } from \"logger\";\n\noffer function main() -> int32 {\n    log(\"hi\");\n    return 7;\n}\n",
    );
    let mut table = BTreeMap::new();
    table.insert(url.to_string(), bytes);
    write_lock(&app, &table);
    let session = load(&app, &common::Table::from(table).depot()).expect("load");
    let program = session.pkgs().iter().cloned().fold(
        rut_driver::Bundle::builder().root(
            session
                .root_spec()
                .expect("a parsed archive names its root"),
        ),
        |b, p| b.pkg(p),
    );
    let g = rut_driver::Session::builder()
        .bundle(program.build())
        .build()
        .compile()
        .expect("compile the walk");
    assert!(
        common::GraphOutput::from_compiled(g.clone())
            .diags
            .is_empty(),
        "{}",
        common::GraphOutput::from_compiled(g.clone())
            .diags
            .iter()
            .map(|d| d.message.clone())
            .collect::<Vec<_>>()
            .join("; ")
    );
    assert!(common::GraphOutput::from_compiled(g.clone())
        .program
        .is_some());
}
