//! The std-CDN laws — the url-dep mount lane end to end. Every world
//! here packs the LIVE tree fresh and serves the bytes through the
//! test-local depot table, because these laws are about MOUNT/COMPILE
//! behavior, not frozen bytes. The CDN lane itself is the `std-vNN`
//! SOURCE zips (freshness lives in rut-cli's `new_lane` pin gate +
//! `pack-std --check`); older tags stay at their immutable commits.
//!
//! 1. **Freshness** — every toolchain tree still PACKS clean (the std
//!    cut's raw material; the zip pins gate the cut).
//! 2. **The one grammar** — the retired manifest keys (`consts`,
//!    `namespace`) refuse loudly at the parse, naming the fix; the
//!    wire pair is an unknown key (there is no wire version).
//! 3. **The duplicate-mount law** — two source zips in one session:
//!    first-mount-wins by name.
//! 4. **The generic law** — a source-zip `gen` serves consumer-spelled
//!    shapes because the consumer compiles its source; determinism:
//!    same zip + same consumer ⇒ byte-identical output.
//! 5. **The concrete-lib law** — a source-zip concrete-struct lib (the
//!    string builder) serves its consumers' compile.
//! 6. **The ambient law** — the tree's auto-riding std face (core;
//!    declared rows only) and a url-mounted core zip coexist
//!    (first-mount-wins).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

mod common;
use common::{empty, load, pack_zip, write_lock, Table};

/// The std tree set: (tree dir, artifact name) — every pkg the cut
/// packs. The live zip rows are the lock's: crates/rut-cli/template/
/// rut.lock (the lock is the carrier).
const PKGS: &[(&str, &str)] = &[
    ("flow", "flow"),
    ("strbuild", "strbuild"),
    ("json", "json"),
    ("ink", "ink"),
    ("http", "http"),
    ("futures", "futures"),
    ("ink_host", "ink_host"),
    ("http_host", "http_host"),
    ("strbuild_host", "strbuild_host"),
    ("async_host", "async_host"),
    ("core", "core"),
    ("bench-cross", "bench_cross"),
];

/// One artifact's bytes + its url, keyed by the DEPS KEY a consumer
/// row spells (the manifest name). The bytes are the LIVE tree's fresh
/// pack — the committed envelope lane is gone — and the url is a
/// stand-in string: the fetcher here IS the test's in-memory table,
/// so any url a publisher might name works (the one transport is a
/// source zip ending `.zip`).
fn artifact(key: &str) -> (String, Vec<u8>) {
    let tree = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../rut")).join(key);
    let bytes = pack_zip(&tree, &empty()).unwrap_or_else(|e| panic!("pack rut/{key}: {e}"));
    let url = format!("https://cdn.jsdelivr.net/gh/hpp2334/rut@std-v19/dist/std/{key}.zip");
    (url, bytes)
}

/// The hermetic generic fixture packed as a source zip: a `gen/Box<T>`
/// lib (its `base` path dep rides its closure).
fn gen_artifact() -> (String, Vec<u8>) {
    let tree = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/sibs/gen"));
    let bytes = pack_zip(&tree, &empty()).unwrap_or_else(|e| panic!("pack gen fixture: {e}"));
    ("https://fixtures.test/gen.zip".to_string(), bytes)
}

/// Write a consumer app over the given dep rows + source, load it
/// through the fetcher, mount the std face (core auto-rides; the
/// declared rows mount), compile — the CDN-consumer lane end to end. Answers the
/// graph diags (empty = compiled).
fn load_and_compile(
    dir: &Path,
    rows: &str,
    table: BTreeMap<String, Vec<u8>>,
    src: &str,
) -> Result<Vec<String>, String> {
    load_compile_run(dir, rows, table, src).map(|(diags, _, _)| diags)
}

/// One consumer world over the fresh-packed source-zip stand-ins:
/// dep rows and source → (diags, linked program, the loaded program).
/// Empty diags ⇒ compiled.
fn load_compile_run(
    dir: &Path,
    rows: &str,
    table: BTreeMap<String, Vec<u8>>,
    src: &str,
) -> Result<
    (
        Vec<String>,
        Option<rut_core::binary::Program>,
        rut_driver::Bundle,
    ),
    String,
> {
    let app = dir.join("app");
    std::fs::create_dir_all(&app).unwrap();
    std::fs::write(
        app.join("rut.jsonc"),
        format!(
            r#"{{"name": "app", "deps": {{{}}}}}"#,
            rows.trim_end_matches(|c: char| c == ',' || c.is_whitespace())
        ),
    )
    .unwrap();
    std::fs::create_dir_all(app.join("src")).unwrap();
    std::fs::write(app.join("src/mod.rut"), src).unwrap();
    write_lock(&app, &table);
    let loaded = load(&app, &Table::from(table).depot()).map_err(|e| e.to_string())?;
    let mut program = loaded
        .pkgs()
        .iter()
        .cloned()
        .fold(rut_driver::Bundle::builder(), |b, p| b.pkg(p));
    program = program.pkg(
        rut_native::tree_pkg("strbuild_host").expect("the toolchain tree's rut/strbuild_host"),
    );
    let root = loaded.root().to_string();
    let g = rut_driver::Session::builder()
        .bundle(program.build())
        .entrypoint(&root)
        .build()
        .compile()
        .map_err(|e| e.to_string())?;
    let diags: Vec<String> = g.graph.diags.iter().map(|d| d.msg.clone()).collect();
    Ok((diags, g.graph.program, loaded))
}

/// The consumer-spelled shape served by the hermetic generic fixture.
const BOX_APP: &str = "use gen::{ Box };\n\nentry fn main() -> i32 {\n    let items: Box<i64> = Box::new();\n    items.push(7);\n    return items.len() as i32;\n}\n";

#[test]
fn every_toolchain_tree_packs_clean() {
    // the std cut's raw material: every tree in the set packs clean
    // under the current toolchain (the zip freshness law itself is the
    // pin gate — rut-cli's `new_lane` — and `pack-std --check`'s
    // byte-compare)
    for (dir, _) in PKGS {
        let tree = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../rut")).join(dir);
        pack_zip(&tree, &empty()).unwrap_or_else(|e| panic!("pack rut/{dir}: {e}"));
    }
}

#[test]
fn retired_manifest_keys_refuse_at_the_parse() {
    // the strict-grammar law, synthetic (the committed envelope that
    // carried the retired keys is gone): `consts` and `namespace` —
    // the surface spellings replaced them — refuse LOUDLY at the
    // parse, naming the fix (old bytes carrying the keys die at the
    // parse, never silently); the wire pair itself parses
    // legal-optional on the ONE grammar (the pack door stamps it)
    let err = rut_driver::bundle::parse_manifest(
        r#"{"name": "sample_host", "type": "host", "consts": {"PI": 3.141592653589793}}"#,
    )
    .unwrap_err();
    assert!(
        err.to_string().starts_with("consts: retired"),
        "the refusal names the key: {err}"
    );
    let err = rut_driver::bundle::parse_manifest(
        r#"{"name": "sample_host", "type": "host", "namespace": "Math"}"#,
    )
    .unwrap_err();
    assert!(
        err.to_string().contains("namespace: retired"),
        "the refusal names the key: {err}"
    );
    // the wire pair is an ordinary unknown key now: the source zip has
    // no compiler-versioned payload
    let err =
        rut_driver::bundle::parse_manifest(r#"{"name": "x", "format_version": 13}"#).unwrap_err();
    assert_eq!(err.to_string(), "manifest: unknown key 'format_version'");
}

#[test]
fn the_pin_set_loads_and_duplicates_first_mount_wins() {
    // 06-github-viewer-cli's pin set, loaded over the fresh-packed
    // artifacts: two archives (json's and http's) carry the SAME
    // strbuild (+ strbuild_host) groups — first-mount-wins mounts one
    // body, and the per-archive ledger namespacing means neither
    // archive argues about a scope number. The consumer binds json's
    // Writer struct + trait from its source over a LOCAL impl
    // (the concrete surface law — no owner-anchored instantiation).
    let mut table = BTreeMap::new();
    let mut rows = String::new();
    for key in ["futures", "http", "json"] {
        let (url, bytes) = artifact(key);
        rows.push_str(&format!("\"{key}\": {{\"url\": \"{url}\"}},\n"));
        table.insert(url, bytes);
    }
    let base = rut_testkit::Scratch::new("std-cdn-four");
    let diags = load_and_compile(
        &base,
        &rows,
        table,
        // json's source rows: the Writer struct binds from its source;
        // the interface crosses on the surface; the satisfaction is THIS
        // app's own members (structural, local dispatch)
        "use json::{ JsonWriter };\n\nstruct Item { name: str; n: i64; \n    pub fn encode(self, w: JsonWriter) -> nil {\n        w.begin_object();\n        w.key(\"name\");\n        w.string(self.name);\n        w.end_object();\n    }\n}\n\nentry fn main() -> str {\n    let w = JsonWriter::new();\n    let it = Item { name: \"a\", n: 1 };\n    it.encode(w);\n    let (s, e) = w.finish();\n    if (e != nil) { return \"err\"; }\n    return s!;\n}\n",
    )
    .expect("the four-pin world loads");
    assert!(diags.is_empty(), "{}", diags.join("; "));
}

#[test]
fn a_consumer_spelled_shape_compiles_from_a_source_zip_gen() {
    // a source-zip `gen` carries its source: consumer-spelled shapes
    // monomorphize at the consumer's own compile/link, and the linked
    // program runs.
    let (url, bytes) = gen_artifact();
    let base = rut_testkit::Scratch::new("std-cdn-gen");
    let mut table = BTreeMap::new();
    table.insert(url.clone(), bytes.clone());
    let (diags, program, _session) = load_compile_run(
        &base,
        &format!("\"gen\": {{\"url\": \"{url}\"}}"),
        table,
        "use gen::{ Box };\n\nentry fn main() -> i32 {\n    let items: Box<i64> = Box::new();\n    items.push(7);\n    items.push(9);\n    return items.len() as i32;\n}\n",
    )
    .expect("the CDN-gen world loads");
    assert!(diags.is_empty(), "{}", diags.join("; "));
    let prog = rut_core::link::flatten(program.expect("linked"));
    rut_vm::verify::verify(&prog).expect("verify");
    let limits = rut_vm::interp::Limits {
        fuel: Some(1_000_000),
        heap_limit_bytes: Some(4 * 1024 * 1024),
        interrupt_every: 1024,
    };
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(prog))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm");
    let out: i32 = vm.call("main", ()).expect("run");
    assert_eq!(out, 2, "the source-compiled body runs");
}

#[test]
fn mixed_dir_and_source_zip_of_one_pkg_mount_per_row() {
    // THE PER-ROW BINDING LAW, source flavor: a dep mounts under its
    // ROW's spelling — a path row bare, a url zip's embedded group
    // under the row key — and a name already mounted first wins at the
    // run. The mixed world compiles and links.
    let mut table = BTreeMap::new();
    let mut rows = String::new();
    {
        let key = "json";
        let (url, bytes) = artifact(key);
        rows.push_str(&format!("\"{key}\": {{\"url\": \"{url}\"}},\n"));
        table.insert(url, bytes);
    }
    let tree = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../rut")).join("strbuild");
    rows.push_str(&format!(
        "\"strbuild\": {{\"path\": \"{}\"}},\n",
        tree.display()
    ));
    let base = rut_testkit::Scratch::new("std-cdn-mixed");
    let (diags, program, session) = load_compile_run(
        &base,
        &rows,
        table,
        "use strbuild::{ StringBuilder };\n\nentry fn main() -> str {\n    let b = StringBuilder::new();\n    b.append(\"mixed\");\n    return b.build();\n}\n",
    )
    .expect("the mixed world loads");
    assert!(diags.is_empty(), "{}", diags.join("; "));
    // both mounts are source (the path dir and the embedded zip group)
    let mounts: Vec<&rut_driver::Pkg> = session
        .pkgs()
        .iter()
        .filter(|p| p.name() == "strbuild")
        .collect();
    assert!(
        !mounts.is_empty() && mounts.iter().all(|p| !p.src().is_empty()),
        "the strbuild mounts are source: {:?}",
        session
            .pkgs()
            .iter()
            .map(|p| p.name().to_string())
            .collect::<Vec<_>>()
    );
    let prog = rut_core::link::flatten(program.expect("linked"));
    rut_vm::verify::verify(&prog).expect("verify");
}

#[test]
fn the_packed_gen_compiles_deterministically() {
    // same source zip + same consumer ⇒ byte-identical output: the
    // compile is deterministic over the same inputs — no clocks, no
    // iteration-order hazards
    let (url, bytes) = gen_artifact();
    let src = BOX_APP;
    let mut outs: Vec<Vec<u8>> = Vec::new();
    for run in 0..2 {
        let base = rut_testkit::Scratch::new(&format!("std-cdn-det-{run}"));
        let mut table = BTreeMap::new();
        table.insert(url.clone(), bytes.clone());
        let (diags, program, _session) = load_compile_run(
            &base,
            &format!("\"gen\": {{\"url\": \"{url}\"}}"),
            table,
            src,
        )
        .expect("the determinism world loads");
        assert!(diags.is_empty(), "{}", diags.join("; "));
        let prog = program.expect("linked");
        outs.push(rut_core::binary::encode(&prog));
    }
    assert_eq!(
        outs[0], outs[1],
        "same source zip + same consumer ⇒ same bytes"
    );
}

#[test]
fn a_concrete_struct_lib_serves_from_the_source_zip() {
    // strbuild: a source-zip lib whose structs are CONCRETE — the
    // methods cross on the surface's inherent rows, the builder's
    // bodies ride the host pkg's rows (bound by the embedder below) —
    // the exact shape the CDN lane delivers for lib pkgs
    let (url, bytes) = artifact("strbuild");
    let base = rut_testkit::Scratch::new("std-cdn-sb");
    let mut table = BTreeMap::new();
    table.insert(url.clone(), bytes);
    let app = base.join("app");
    std::fs::create_dir_all(&app).unwrap();
    std::fs::write(
        app.join("rut.jsonc"),
        format!(r#"{{"name": "app", "deps": {{"strbuild": {{"url": "{url}"}}}}}}"#),
    )
    .unwrap();

    std::fs::create_dir_all(app.join("src")).unwrap();
    std::fs::write(
        app.join("src/mod.rut"),
        "use strbuild::{ StringBuilder };\n\nentry fn main() -> str {\n    let b = StringBuilder::new();\n    b.append(\"hello, \");\n    b.append(\"cdn\");\n    return b.build();\n}\n",
    )
    .unwrap();
    write_lock(&app, &table);
    let session = load(&app, &Table::from(table).depot()).expect("strbuild zip loads");
    // the builder's host rows demand bodies — the embedder half
    // (the core prelude auto-rides)
    let mut world = session
        .pkgs()
        .iter()
        .cloned()
        .fold(rut_driver::Bundle::builder(), |b, p| b.pkg(p));
    world = world.pkg(
        rut_native::tree_pkg("strbuild_host").expect("the toolchain tree's rut/strbuild_host"),
    );
    let world = world.build();
    let ctx = world.host_pkg_ctx();
    let mut hosts = rut_vm::interp::HostRegistry::new();
    hosts.install_host_pkg(&ctx, rut_std::strbuild::pkg());
    hosts.verify_against(&ctx.flatten());
    let root = world
        .pkgs()
        .first()
        .expect("the walked world mounts its root first")
        .name()
        .to_string();
    let g = rut_driver::Session::builder()
        .bundle(world)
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
    let prog = g.graph.program.expect("linked");
    rut_vm::verify::verify(&rut_core::link::flatten(prog.clone())).expect("verify");
    let limits = rut_vm::interp::Limits {
        fuel: Some(1_000_000),
        heap_limit_bytes: Some(4 * 1024 * 1024),
        interrupt_every: 1024,
    };
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(prog))
        .limits(limits)
        .hosts(hosts)
        .build()
        .expect("vm");
    let out: String = vm.call("main", ()).expect("run");
    assert_eq!(out, "hello, cdn");
    // and strbuild_host rode the zip as a host decl-surface group,
    // mounted under its row key, rows registered under the pkg's
    // bare name
    let sbh = common::pkg_named(&session, "strbuild_host");
    // the host body: its rows mount under the pkg's bare-name scope
    assert!(
        rut_driver::Bundle::builder()
            .pkg(sbh.clone())
            .build()
            .host_pkg_ctx()
            .is_mounted("strbuild_host"),
        "strbuild_host rides as a host body (rows under its bare-name scope)"
    );
}

#[test]
fn ambient_std_and_a_url_std_zip_coexist() {
    // the redundancy note, post-ambient-tier (Q2-3: nothing ambient-
    // mounts — only declared rows mount; core still
    // auto-offers): a url row naming core beside the tree's own core
    // offer is a HARMLESS doubled mount of core (first-mount-wins —
    // the same law as any duplicate) and custom hosts that offer none
    // of the std get the rows from the zip
    let (url, bytes) = artifact("core");
    let base = rut_testkit::Scratch::new("std-cdn-core");
    let mut table = BTreeMap::new();
    table.insert(url.clone(), bytes.clone());
    let diags = load_and_compile(
        &base,
        &format!("\"core\": {{\"url\": \"{url}\"}}"),
        table,
        "entry fn main() -> i32 {\n    return 7;\n}\n",
    )
    .expect("core loads");
    assert!(diags.is_empty(), "{}", diags.join("; "));
}
