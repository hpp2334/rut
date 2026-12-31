//! Source-pack laws — the directory packed to its source zip (the one
//! artifact): the file-set shape and order, entry-name normalization,
//! the conventional output path, the directory≡packed equivalence,
//! the dep-graph closure, the JSONC manifest, and the child-miss
//! ledger. The pack/load round trips live
//! in the sibling driver tests — this file never builds a session
//! except to prove the packed bytes compile and run.

use std::path::{Path, PathBuf};

use rut_driver::bundle::entry_key;
use rut_driver::Spec;
use rut_native::default_out_path;

mod common;
use common as rut_vm;
use common::{dep_dir, empty, load_path, pack_zip, pkg_named};

fn scratch(tag: &str) -> rut_testkit::Scratch {
    rut_testkit::Scratch::new(&format!("source-pack-{tag}"))
}

fn write(dir: &Path, rel: &str, text: &str) {
    let p = dir.join(rel);
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(p, text).unwrap();
}

fn names_of(bytes: &[u8]) -> Vec<String> {
    rut_driver::bundle::read_srczip(bytes)
        .expect("the source zip reads")
        .into_iter()
        .map(|(n, _)| n)
        .collect()
}

/// A one-file module in a temp dir (one directory, one entry file).
fn make_dir(base: &Path) -> PathBuf {
    let dir = base.join("mod");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("rut.jsonc"), r#"{"name": "mod"}"#).unwrap();

    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("src/index.rut"),
        "export function seven() -> int32 { return 7; }\nfunction main() -> int32 { return seven(); }\n",
    )
    .unwrap();
    dir
}

fn linked_program(loaded: &rut_driver::Bundle) -> common::TestProgram {
    let mut program = rut_driver::Bundle::builder()
        .root(loaded.root_spec().expect("a parsed archive names its root"));
    for p in loaded.pkgs().iter().cloned() {
        program = program.pkg(p);
    }
    let g = rut_driver::Session::builder()
        .bundle(program.build())
        .build()
        .compile()
        .expect("compile the walk");
    assert!(
        common::GraphOutput::from_compiled(g.clone())
            .diags
            .is_empty(),
        "{:?}",
        common::GraphOutput::from_compiled(g.clone()).diags
    );
    common::GraphOutput::from_compiled(g.clone())
        .program
        .expect("linked program")
}

#[test]
fn source_file_set_rides_manifest_first() {
    // a FLAT package's file set: its rewritten `rut.jsonc` and the
    // `src/` tree. The shape rides a declared-but-unused dep (nothing
    // links it): the dep stages as its own source tree under
    // `deps/<identity>/`, the manifest first.
    let root = scratch("order");
    let app = root.join("app");
    let json = root.join("json");
    write(&json, "rut.jsonc", r#"{"name": "json"}"#);
    write(
        &json,
        "src/index.rut",
        "export function f() -> string { return \"j\"; }\n",
    );
    write(
        &app,
        "rut.jsonc",
        r#"{"name": "app", "deps": {"json": {"path": "../json"}}}"#,
    );
    write(
        &app,
        "src/index.rut",
        "offer function main() -> int64 { return 0; }\n", // no `use json::` — the dep stays source
    );
    let bytes = pack_zip(&app, &empty()).expect("pack");
    let names = names_of(&bytes);
    assert_eq!(
        names.first().map(String::as_str),
        Some("rut.jsonc"),
        "the root manifest rides first: {names:?}"
    );
    assert!(
        names.contains(&"src/index.rut".to_string()),
        "the root source tree rides: {names:?}"
    );
    let group = dep_dir(&names, "json");
    let manifest_at = format!("{group}/rut.jsonc");
    let module_at = format!("{group}/src/index.rut");
    let idx = names
        .iter()
        .position(|n| *n == manifest_at)
        .unwrap_or_else(|| panic!("the json group's manifest rides: {names:?}"));
    assert!(
        names.contains(&module_at),
        "the dep rides as its source tree: {names:?}"
    );
    assert!(
        names
            .iter()
            .position(|n| *n == module_at)
            .is_some_and(|m| m > idx),
        "the group's manifest rides before its sources: {names:?}"
    );
    assert!(
        !names.iter().any(|n| n.ends_with(".rutc")),
        "a source zip carries no IR payload: {names:?}"
    );

    // the OLD envelope's spelling (the retired keys) REFUSES at the
    // dep manifest parse — no lane repacks it
    let bad = root.join("bad");
    write(
        &bad,
        "rut.jsonc",
        r#"{"name": "bad", "entry": {"lib": "./bad.rut", "libs": ["./store.rut"]}}"#,
    );
    write(&bad, "src/index.rut", "export function b()\n");
    write(
        &app,
        "rut.jsonc",
        r#"{"name": "app", "deps": {"bad": {"path": "../bad"}}}"#,
    );
    let err = pack_zip(&app, &empty()).unwrap_err().to_string();
    assert!(err.contains("entry: retired"), "{err}");
    assert!(err.contains("src/index.rut"), "{err}");
}

#[test]
fn a_manifest_named_file_the_tree_lacks_is_a_read_error() {
    // a flat pkg with no root module and no spelled surface — the
    // walk's entry law, surfaced through the pack: the same texts the
    // group collector spelled when the read seam was a closure.
    let root = scratch("noentry");
    let app = root.join("app");
    let json = root.join("json");
    write(&json, "rut.jsonc", r#"{"name": "json"}"#);
    write(
        &app,
        "rut.jsonc",
        r#"{"name": "app", "deps": {"json": {"path": "../json"}}}"#,
    );
    write(
        &app,
        "src/index.rut",
        "offer function main() -> int64 { return 0; }\n",
    );
    let err = pack_zip(&app, &empty()).unwrap_err().to_string();
    assert!(err.contains("has no entry"), "{err}");
    assert!(err.contains("the root module is `src/index.rut`"), "{err}");
}

#[test]
fn entry_names_normalize_and_escape_refuses() {
    assert_eq!(entry_key("./a.rut").unwrap(), "a.rut");
    assert_eq!(entry_key("deps/a.rut").unwrap(), "deps/a.rut");
    let err = entry_key("../evil.rut").unwrap_err();
    assert!(err.contains("escapes"), "{err}");
    assert!(entry_key("/abs.rut").is_err());
}

#[test]
fn default_out_path_is_a_sibling() {
    let z = default_out_path(Path::new("demo/mod"));
    assert_eq!(z, PathBuf::from("demo/mod.zip"));
}

#[test]
fn directory_and_packed_source_compile_identically() {
    let base = scratch("equivalence");
    let dir = make_dir(&base);

    // the directory form
    let loaded = load_path(&dir, &empty()).unwrap();
    let from_dir = linked_program(&loaded);

    // the packed form: same sources, same linked bytes
    let bytes = pack_zip(&dir, &empty()).unwrap();
    let zip_path = base.join("mod.zip");
    std::fs::write(&zip_path, &bytes).unwrap();
    let loaded = load_path(&zip_path, &empty()).unwrap();
    let from_zip = linked_program(&loaded);
    assert_eq!(from_dir, from_zip, "dir and source zip compile identically");

    // dispatch agrees on both forms
    let s1 = load_path(&dir, &empty()).unwrap();
    let s2 = load_path(&zip_path, &empty()).unwrap();
    assert_eq!(linked_program(&s1), from_dir);
    assert_eq!(linked_program(&s2), from_dir);
}

#[test]
fn a_single_file_child_mounts_beside_the_declaring_file_in_the_zip_lane() {
    // F51's law over the source zip: a carried tree's child mounts at
    // the SINGLE-FILE spelling `tool.rut` beside the declaring root (the
    // `mods.rs` `child_probes` law), never in a directory named after
    // the parent's mod path — so `mod tool;` mounts `tool.rut` and
    // records it by the display law's form.
    let base = scratch("loose");
    let dep = base.join("dep");
    std::fs::create_dir_all(&dep).unwrap();
    std::fs::write(dep.join("rut.jsonc"), r#"{"name": "dep"}"#).unwrap();
    std::fs::create_dir_all(dep.join("src")).unwrap();
    std::fs::write(
        dep.join("src/index.rut"),
        "\nimport { three } from \"@/tool\";\nimport * as tool from \"@/tool\";\nexport function go() -> int32 { return three(); }\n",
    )
    .unwrap();
    std::fs::write(
        dep.join("src/tool.rut"),
        "export function three() -> int32 { return 3; }\n",
    )
    .unwrap();
    let zip = pack_zip(&dep, &empty()).expect("pack the dep as a source zip");
    let url = "https://fixtures.test/dep.zip";

    let app = base.join("app");
    std::fs::create_dir_all(&app).unwrap();
    std::fs::write(
        app.join("rut.jsonc"),
        format!(r#"{{"name": "app", "deps": {{"dep": {{"url": "{url}"}}}}}}"#),
    )
    .unwrap();
    std::fs::create_dir_all(app.join("src")).unwrap();
    std::fs::write(
        app.join("src/index.rut"),
        "import { go } from \"dep\";\noffer function main() -> int32 { return go(); }\n",
    )
    .unwrap();
    let mut table = std::collections::BTreeMap::new();
    table.insert(url.to_string(), zip);
    common::write_lock(&app, &table);

    let loaded =
        common::load(&app, &common::Table::from(table).depot()).expect("the zip dep mounts");
    let dep_pkg = pkg_named(&loaded, "dep");
    assert_eq!(
        dep_pkg.children().keys().collect::<Vec<_>>(),
        vec!["tool.rut"]
    );
    assert_eq!(
        dep_pkg.children()["tool.rut"].module_path,
        "tool.rut",
        "the single-file twin's record is its own name beside the declaring file"
    );
}

#[test]
fn packs_the_dep_graph_and_loads_it_by_name() {
    // a source zip embeds the whole `[deps]` closure as source trees —
    // linkable pkgs and host pkgs alike — and the loader resolves the
    // groups' names (the deps' `path` keys are directory-time only)
    let base = scratch("deps");

    // the dep: a linkable source pkg
    let m = base.join("m");
    std::fs::create_dir_all(&m).unwrap();
    std::fs::write(m.join("rut.jsonc"), r#"{"name": "m"}"#).unwrap();
    std::fs::create_dir_all(m.join("src")).unwrap();
    std::fs::write(
        m.join("src/index.rut"),
        "export function four() -> int32 { return 4; }\n",
    )
    .unwrap();
    // the dep's dep: a pkg whose own module declares host rows
    let s = base.join("s");
    std::fs::create_dir_all(&s).unwrap();
    std::fs::write(s.join("rut.jsonc"), r#"{"name": "s"}"#).unwrap();
    std::fs::create_dir_all(s.join("src")).unwrap();
    std::fs::write(
        s.join("src/index.rut"),
        "export host function ping(x: int32) -> int32;\n",
    )
    .unwrap();
    // m uses s
    std::fs::write(
        m.join("rut.jsonc"),
        r#"{"name": "m", "deps": {"s": {"path": "../s"}}}"#,
    )
    .unwrap();

    // the consumer: m (+ transitively s)
    let main = base.join("consumer");
    std::fs::create_dir_all(&main).unwrap();
    std::fs::write(
        main.join("rut.jsonc"),
        r#"{"name": "main", "deps": {"m": {"path": "../m"}}}"#,
    )
    .unwrap();

    std::fs::create_dir_all(main.join("src")).unwrap();
    std::fs::write(
        main.join("src/index.rut"),
        "import { four } from \"m\";\noffer function main() -> int32 { return four(); }\n",
    )
    .unwrap();

    let bytes = pack_zip(&main, &empty()).unwrap();
    let names = names_of(&bytes);
    let m_dir = dep_dir(&names, "m");
    let s_dir = dep_dir(&names, "s");
    let mut want = vec![
        "rut.jsonc".to_string(),
        "src/index.rut".to_string(),
        format!("{m_dir}/rut.jsonc"),
        format!("{m_dir}/src/index.rut"),
        format!("{s_dir}/rut.jsonc"),
        format!("{s_dir}/src/index.rut"),
    ];
    want.sort();
    let mut got = names.clone();
    got.sort();
    assert_eq!(
        got, want,
        "the closure rides as source trees under deps/<identity>/"
    );

    // determinism with deps too
    assert_eq!(
        bytes,
        pack_zip(&main, &empty()).unwrap(),
        "same dir => byte-identical source zip"
    );

    // the packed form compiles like the directory form
    let zip = base.join("main.zip");
    std::fs::write(&zip, &bytes).unwrap();
    let session = load_path(&zip, &empty()).unwrap();
    assert_eq!(session.root_spec().map(Spec::pkg), Some("main"));
    assert_eq!(
        pkg_named(&session, "main").src(),
        "import { four } from \"m\";\noffer function main() -> int32 { return four(); }\n",
        "the root mounts as source"
    );
    let sf = pkg_named(&session, "s");
    // the host pkg rode along as a host body — its declared row is in
    // the source
    assert!(
        sf.src().contains("export host function ping"),
        "the dep's host rows ride under its bare-name scope"
    );
    let mf = pkg_named(&session, "m");
    assert_eq!(mf.manifest().name.as_deref(), Some("m"));
    assert!(
        mf.manifest().deps.contains_key("s"),
        "the group's own dep rows ride"
    );
    let g = rut_driver::Session::builder()
        .bundle(session.clone())
        .build()
        .compile()
        .unwrap();
    assert!(
        common::GraphOutput::from_compiled(g.clone())
            .diags
            .is_empty(),
        "{:?}",
        common::GraphOutput::from_compiled(g.clone()).diags
    );
    assert!(common::GraphOutput::from_compiled(g.clone())
        .program
        .is_some());

    // a source zip missing a declared dep group refuses at the load
    // door, naming the group
    let stripped: Vec<(String, Vec<u8>)> = rut_driver::bundle::read_srczip(&bytes)
        .unwrap()
        .into_iter()
        .filter(|(n, _)| !n.starts_with(&format!("{m_dir}/")))
        .collect();
    let bytes = rut_driver::bundle::write_srczip(&stripped).unwrap();
    let err = rut_driver::Bundle::parse(&bytes).unwrap_err().to_string();
    assert!(err.contains("the archive carries no such group"), "{err}");
}

#[test]
fn the_directory_manifest_speaks_jsonc() {
    // the JSONC leniency through the LOADER lane: `//` and `/* */`
    // comments and trailing commas in a directory's `rut.jsonc` — the
    // same value laws underneath
    let base = scratch("jsonc-dir");
    let dir = base.join("jsonc");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("rut.jsonc"),
        r#"// mod — the JSONC manifest
{
  // the header prose
  "name": "mod", /* beside the value */
  "style": { "indent": "2", }, // a trailing comma, the JSONC way
}
"#,
    )
    .unwrap();

    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("src/index.rut"),
        "export function seven() -> int32 { return 7; }\nfunction main() -> int32 { return seven(); }\n",
    )
    .unwrap();
    let loaded = load_path(&dir, &empty()).unwrap();
    let root = loaded.root_spec();
    assert_eq!(root.map(Spec::pkg), Some("mod"));
}

#[test]
fn a_packed_re_export_loads_when_the_re_exporter_owns_no_fn() {
    // a re-export row names the DECLARING unit's fn table; the
    // source zip must LOAD and the program must run. The chain is utilx
    // (`pub fn f`) → midx (`pub use utilx::{ f };`, NO own fn) → app.
    let base = scratch("reexport");
    let write = |name: &str, manifest: &str, src: &str| -> PathBuf {
        let dir = base.join(name);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("rut.jsonc"), manifest).unwrap();
        std::fs::write(dir.join("src/index.rut"), src).unwrap();
        dir
    };
    write(
        "utilx",
        r#"{"name": "utilx"}"#,
        "export function f() -> int32 { return 7; }\n",
    );
    write(
        "midx",
        r#"{"name": "midx", "deps": {"utilx": {"path": "../utilx"}}}"#,
        "export { f } from \"utilx\";\n",
    );
    let app = write(
        "app",
        r#"{"name": "app", "deps": {"midx": {"path": "../midx"}}}"#,
        "import { f } from \"midx\";\noffer function main() -> int32 { return f(); }\n",
    );

    let bytes = pack_zip(&app, &empty()).unwrap();
    let loaded = match rut_driver::Bundle::parse(&bytes) {
        Ok(l) => l,
        Err(e) => panic!("LOAD REFUSED: {e}"),
    };
    // the program runs on the loaded bundle: `main` answers f's 7
    let mut program = rut_driver::Bundle::builder()
        .root(loaded.root_spec().expect("a parsed archive names its root"));
    for p in loaded.pkgs().iter().cloned() {
        program = program.pkg(p);
    }
    let g = rut_driver::Session::builder()
        .bundle(program.build())
        .build()
        .compile()
        .expect("compile the loaded walk");
    assert!(
        common::GraphOutput::from_compiled(g.clone())
            .diags
            .is_empty(),
        "{:?}",
        common::GraphOutput::from_compiled(g.clone()).diags
    );
    let flat = common::GraphOutput::from_compiled(g.clone())
        .program
        .expect("linked program");
    let limits = rut_vm::interp::Limits {
        fuel: Some(2_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
    };
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(flat))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm");
    assert_eq!(vm.call::<_, i32>("main", ()).expect("run"), 7);
}

#[test]
fn a_missing_own_module_refuses_as_a_source_diagnostic() {
    // source diagnostics precede the tree gate: a missing own-package
    // specifier refuses at its import span (exit 1 class, Source) long
    // before the archive is emitted — the old child-miss ledger ride is
    // superseded by the source check.
    let base = scratch("child-diagnostic");
    let pkg = base.join("pkg");
    std::fs::create_dir_all(&pkg).unwrap();
    std::fs::write(pkg.join("rut.jsonc"), r#"{"name": "pkg"}"#).unwrap();
    std::fs::create_dir_all(pkg.join("src")).unwrap();
    std::fs::write(
        pkg.join("src/index.rut"),
        "import { f } from \"@/gone\";\noffer function main() -> int64 { return f(); }\n",
    )
    .unwrap();

    let fs = rut_native::Disk::new();
    let err = rut_driver::Packer::builder(&fs, &empty())
        .build()
        .pack(&rut_native::resolve_cwd(&pkg).expect("resolve pkg"))
        .map(|_| ())
        .expect_err("the missing own module refuses at the pack source check");
    assert!(
        matches!(err, rut_driver::PackError::Source(_)),
        "source diagnostics are the Source class: {err:?}"
    );
    let text = err.to_string();
    assert!(
        text.contains("no `gone.rut` or `gone/index.rut` resolves `@/gone`"),
        "{text}"
    );
    assert!(
        text.contains("src/index.rut:1:") && text.contains("error:"),
        "the rendered diagnostic names the file and line:column: {text}"
    );
}

#[test]
fn manifest_syntax_errors_carry_the_path_and_line_col() {
    // the root manifest's located error keeps its path and line:column
    let root = scratch("manifest-root-path");
    let app = root.join("app");
    write(
        &app,
        "rut.jsonc",
        "{\n  \"name\": \"app\",\n  \"deps\": {\n",
    );
    write(
        &app,
        "src/index.rut",
        "offer function main() -> int64 { return 0; }\n",
    );
    let err = pack_zip(&app, &empty())
        .map(|_| ())
        .expect_err("the root manifest refuses");
    let text = err.to_string();
    assert!(
        text.contains("app/rut.jsonc:") && !text.contains("line "),
        "the root manifest error carries path:line:column, never a bare line: {text}"
    );

    // a dep manifest's syntax error names the dep manifest's own path
    let dep_world = scratch("manifest-dep-path");
    let app = dep_world.join("app");
    let dep = dep_world.join("dep");
    write(
        &app,
        "rut.jsonc",
        r#"{"name": "app", "deps": {"dep": {"path": "../dep"}}}"#,
    );
    write(
        &app,
        "src/index.rut",
        "offer function main() -> int64 { return 0; }\n",
    );
    write(&dep, "rut.jsonc", "{\n  \"name\": \"dep\",\n");
    write(
        &dep,
        "src/index.rut",
        "export function f() -> int64 { return 1; }\n",
    );
    let err = pack_zip(&app, &empty())
        .map(|_| ())
        .expect_err("the dep manifest refuses");
    let text = err.to_string();
    assert!(
        text.contains("dep/rut.jsonc:") && !text.contains("line "),
        "the dep manifest error carries its own path:line:column: {text}"
    );
}

// ---- provider artifact files in the directory/zip pack lanes ----------

const ONE_PROVIDER_MANIFEST: &str = r#"{
  "name": "pkg",
  "host": {
    "providers": [
      { "kind": "web-wasm", "target": "wasm32-unknown-unknown",
        "artifact": "host/web-wasm/p.web.wasm", "abi": 1 }
    ]
  }
}"#;

fn provider_pkg(base: &Path, tag: &str, manifest: &str) -> PathBuf {
    let dir = base.join(tag);
    write(&dir, "rut.jsonc", manifest);
    write(
        &dir,
        "src/index.rut",
        "export host function f() -> int32;\n",
    );
    dir
}

#[test]
fn provider_artifacts_pack_and_load_by_declared_path() {
    let root = scratch("provider-pack");
    let dir = provider_pkg(&root, "pkg", ONE_PROVIDER_MANIFEST);
    std::fs::create_dir_all(dir.join("host/web-wasm")).unwrap();
    std::fs::write(dir.join("host/web-wasm/p.web.wasm"), b"wasm-bytes").unwrap();
    // an inert root file is legal
    write(&dir, "README.md", "not a provider");
    let bytes = pack_zip(&dir, &empty()).expect("provider package packs");
    let names = names_of(&bytes);
    assert!(
        names.contains(&"host/web-wasm/p.web.wasm".to_string()),
        "{names:?}"
    );
    let bundle = rut_driver::Bundle::parse(&bytes).expect("packed source loads");
    let pkg = bundle.pkgs().first().expect("root pkg");
    assert_eq!(pkg.manifest().host.providers.len(), 1);
    assert_eq!(pkg.providers().len(), 1);
    assert_eq!(pkg.providers()[0].path, "host/web-wasm/p.web.wasm");
    assert_eq!(pkg.providers()[0].bytes, b"wasm-bytes");
}

#[test]
fn pack_refuses_a_missing_declared_provider_artifact() {
    let root = scratch("provider-missing");
    let dir = provider_pkg(&root, "pkg", ONE_PROVIDER_MANIFEST);
    let err = pack_zip(&dir, &empty()).expect_err("missing artifact refuses");
    let msg = err.to_string();
    assert!(
        msg.contains("manifest declares provider artifact 'host/web-wasm/p.web.wasm'")
            && msg.contains("does not exist"),
        "{msg}"
    );
}

#[test]
fn pack_refuses_an_undeclared_file_under_a_provider_channel() {
    let root = scratch("provider-undeclared");
    let dir = provider_pkg(&root, "pkg", r#"{"name": "pkg"}"#);
    std::fs::create_dir_all(dir.join("host/web-wasm")).unwrap();
    std::fs::write(dir.join("host/web-wasm/stray.wasm"), b"x").unwrap();
    let err = pack_zip(&dir, &empty()).expect_err("undeclared channel file refuses");
    let msg = err.to_string();
    assert!(
        msg.contains("undeclared provider file 'host/web-wasm/stray.wasm'"),
        "{msg}"
    );
}

#[cfg(unix)]
#[test]
fn pack_refuses_a_symlinked_provider_artifact() {
    let root = scratch("provider-symlink");
    let dir = provider_pkg(&root, "pkg", ONE_PROVIDER_MANIFEST);
    std::fs::create_dir_all(dir.join("host/web-wasm")).unwrap();
    std::fs::write(dir.join("stray.bin"), b"target").unwrap();
    std::os::unix::fs::symlink("../../stray.bin", dir.join("host/web-wasm/p.web.wasm")).unwrap();
    let err = pack_zip(&dir, &empty()).expect_err("symlink artifact refuses");
    let msg = err.to_string();
    assert!(msg.contains("is a symbolic link"), "{msg}");
}

#[cfg(unix)]
#[test]
fn pack_refuses_a_symlinked_provider_channel_or_ancestor() {
    let root = scratch("provider-symlink-ancestor");
    let dir = provider_pkg(&root, "pkg", ONE_PROVIDER_MANIFEST);
    let outside = root.join("outside-channel");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("p.web.wasm"), b"escaped").unwrap();
    std::fs::create_dir_all(dir.join("host")).unwrap();
    std::os::unix::fs::symlink(&outside, dir.join("host/web-wasm")).unwrap();
    let err = pack_zip(&dir, &empty()).expect_err("symlinked channel refuses");
    let msg = err.to_string();
    assert!(
        msg.contains("provider artifact 'host/web-wasm'")
            && msg.contains("crosses symbolic link component"),
        "{msg}"
    );

    let root = scratch("provider-symlink-host");
    let dir = provider_pkg(&root, "pkg", r#"{"name": "pkg"}"#);
    std::fs::create_dir_all(&outside).unwrap();
    std::os::unix::fs::symlink(&outside, dir.join("host")).unwrap();
    let err = pack_zip(&dir, &empty()).expect_err("symlinked channel ancestor refuses");
    let msg = err.to_string();
    assert!(
        msg.contains("provider channel") && msg.contains("crosses symbolic link component"),
        "{msg}"
    );
}

#[test]
fn source_zip_parse_refuses_missing_and_undeclared_provider_entries() {
    let manifest = ONE_PROVIDER_MANIFEST.as_bytes().to_vec();
    let src = b"export host function f() -> int32;\n".to_vec();
    let zip = rut_driver::bundle::write_srczip(&[
        ("rut.jsonc".to_string(), manifest.clone()),
        ("src/index.rut".to_string(), src.clone()),
    ])
    .expect("zip writes");
    let err = rut_driver::Bundle::parse(&zip).expect_err("missing provider entry refuses");
    let msg = err.to_string();
    assert!(
        msg.contains("declares provider artifact 'host/web-wasm/p.web.wasm'")
            && msg.contains("carries no such file"),
        "{msg}"
    );
    let zip = rut_driver::bundle::write_srczip(&[
        ("rut.jsonc".to_string(), manifest),
        ("src/index.rut".to_string(), src),
        ("host/web-wasm/p.web.wasm".to_string(), b"ok".to_vec()),
        ("host/web-wasm/extra.wasm".to_string(), b"extra".to_vec()),
    ])
    .expect("zip writes");
    let err = rut_driver::Bundle::parse(&zip).expect_err("undeclared provider entry refuses");
    let msg = err.to_string();
    assert!(
        msg.contains("undeclared provider file 'host/web-wasm/extra.wasm'"),
        "{msg}"
    );
}

// ---- host.providers kind "rust": declaration-only pack/identity ----------

const RUST_PROVIDER_MANIFEST: &str = r#"{
  "name": "pkg",
  "host": {
    "providers": [
      { "kind": "rust", "abi": 1 }
    ]
  }
}"#;

#[test]
fn rust_provider_row_packs_and_roundtrips_without_any_artifact_file() {
    let root = scratch("rust-provider-pack");
    let dir = provider_pkg(&root, "pkg", RUST_PROVIDER_MANIFEST);
    let bytes = pack_zip(&dir, &empty()).expect("rust provider package packs");
    let names = names_of(&bytes);
    assert_eq!(
        names,
        vec!["rut.jsonc".to_string(), "src/index.rut".to_string()],
        "a rust provider row adds no provider file to the source zip: {names:?}"
    );
    let bundle = rut_driver::Bundle::parse(&bytes).expect("packed rust source loads");
    let pkg = bundle.pkgs().first().expect("root pkg");
    assert_eq!(pkg.manifest().host.providers.len(), 1);
    assert_eq!(
        pkg.manifest().host.providers[0].kind,
        rut_driver::ProviderKind::Rust
    );
    assert_eq!(pkg.manifest().host.providers[0].abi, 1);
    assert!(pkg.manifest().host.providers[0].artifact.is_empty());
    assert!(pkg.manifest().host.providers[0].target.is_empty());
    assert!(pkg.manifest().host.providers[0].imports.is_empty());
    assert!(
        pkg.providers().is_empty(),
        "no provider artifact records ride a rust declaration"
    );
    let from_dir = load_path(&dir, &empty()).expect("directory rust package loads");
    assert_eq!(from_dir.root_spec(), bundle.root_spec());
}

#[test]
fn rust_provider_declaration_changes_the_spec_and_source_zip_but_pure_rut_keeps_its_fp() {
    let root = scratch("rust-provider-identity");
    let plain = provider_pkg(&root, "plain", r#"{"name": "pkg"}"#);
    let rust = provider_pkg(&root, "rust", RUST_PROVIDER_MANIFEST);
    let plain_zip = pack_zip(&plain, &empty()).expect("plain pack");
    let rust_zip = pack_zip(&rust, &empty()).expect("rust pack");
    assert_ne!(
        plain_zip, rust_zip,
        "the rust row bytes ride the manifest and move the source zip"
    );
    let plain_loaded = rut_driver::Bundle::parse(&plain_zip).expect("plain parse");
    let rust_loaded = rut_driver::Bundle::parse(&rust_zip).expect("rust parse");
    assert_ne!(
        plain_loaded.root_spec(),
        rust_loaded.root_spec(),
        "the manifest rust row changes the package Spec without any provider file"
    );
    // pure-rut identity stays pkg_fp (manifest + src only): no provider set added
    let manifest = br#"{"name": "pkg"}"#;
    let src = [(
        "src/index.rut".to_string(),
        b"export host function f() -> int32;\n".to_vec(),
    )];
    let expected = Spec::new("pkg", rut_driver::pkg_fp(manifest, &src));
    assert_eq!(plain_loaded.root_spec(), Some(&expected));
}

#[test]
fn pack_refuses_an_extra_rust_artifact_file_and_archive_extra_rust_entry() {
    let root = scratch("rust-provider-extra");
    let dir = provider_pkg(&root, "pkg", RUST_PROVIDER_MANIFEST);
    std::fs::create_dir_all(dir.join("host/rust")).unwrap();
    std::fs::write(dir.join("host/rust/extra.wasm"), b"x").unwrap();
    let err = pack_zip(&dir, &empty()).expect_err("extra rust artifact refuses");
    let msg = err.to_string();
    assert!(
        msg.contains("undeclared provider file 'host/rust/extra.wasm'"),
        "{msg}"
    );

    let zip = rut_driver::bundle::write_srczip(&[
        (
            "rut.jsonc".to_string(),
            RUST_PROVIDER_MANIFEST.as_bytes().to_vec(),
        ),
        (
            "src/index.rut".to_string(),
            b"export host function f() -> int32;\n".to_vec(),
        ),
        ("host/rust/extra.wasm".to_string(), b"extra".to_vec()),
    ])
    .expect("zip writes");
    let err = rut_driver::Bundle::parse(&zip).expect_err("extra rust entry refuses");
    let msg = err.to_string();
    assert!(
        msg.contains("undeclared provider file 'host/rust/extra.wasm'"),
        "{msg}"
    );
}

#[test]
fn wasi_p3_provider_artifact_packs_and_preview1_is_refused() {
    let root = scratch("provider-wasi-p3");
    let dir = provider_pkg(
        &root,
        "pkg",
        r#"{
  "name": "pkg",
  "host": {
    "providers": [
      { "kind": "wasi", "target": "wasm32-wasip3",
        "artifact": "host/wasi/wasm32-wasip3/p.wasi.wasm", "abi": 1,
        "imports": ["wasi:cli", "wasi:http"] }
    ]
  }
}"#,
    );
    write(&dir, "host/wasi/wasm32-wasip3/p.wasi.wasm", "wasip3-bytes");
    let bytes = pack_zip(&dir, &empty()).expect("wasi p3 package packs");
    let bundle = rut_driver::Bundle::parse(&bytes).expect("wasi p3 package loads");
    let pkg = bundle.pkgs().first().expect("root pkg");
    assert_eq!(pkg.providers().len(), 1);
    assert_eq!(
        pkg.providers()[0].path,
        "host/wasi/wasm32-wasip3/p.wasi.wasm"
    );
    assert_eq!(pkg.providers()[0].bytes, b"wasip3-bytes");

    // a preview1 manifest row is refused at parse
    let preview1 = scratch("provider-preview1");
    let dir = provider_pkg(
        &preview1,
        "pkg",
        r#"{
  "name": "pkg",
  "host": {
    "providers": [
      { "kind": "wasi", "target": "wasm32-wasip1",
        "artifact": "host/wasi/wasm32-wasip1/p.wasi.wasm", "abi": 1,
        "imports": ["wasi:cli"] }
    ]
  }
}"#,
    );
    write(&dir, "host/wasi/wasm32-wasip1/p.wasi.wasm", "old");
    let err = pack_zip(&dir, &empty()).expect_err("preview1 manifest refuses");
    let msg = err.to_string();
    assert!(
        msg.contains("target 'wasm32-wasip1' is not accepted for kind 'wasi'")
            && msg.contains("expected wasm32-wasip3"),
        "{msg}"
    );

    // a stray file left in the retired preview1 channel also refuses
    let stray = scratch("provider-preview1-stray");
    let dir = provider_pkg(&stray, "pkg", r#"{"name": "pkg"}"#);
    write(&dir, "host/wasi/wasm32-wasip1/stray.wasm", "old");
    let err = pack_zip(&dir, &empty()).expect_err("preview1 channel stray refuses");
    let msg = err.to_string();
    assert!(
        msg.contains("undeclared provider file 'host/wasi/wasm32-wasip1/stray.wasm'"),
        "{msg}"
    );
}
