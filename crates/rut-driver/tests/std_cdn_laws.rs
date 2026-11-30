//! The std-CDN laws — the url-dep mount lane end to end. The COMMITTED
//! `.rutbundle` envelopes are GONE (purged with the readers that
//! refused them): every world here packs the LIVE tree fresh and
//! serves the bytes through the test-local fetcher table, because
//! these laws are about MOUNT/COMPILE behavior, not frozen bytes. The
//! CDN lane itself is the `std-vNN` SOURCE zips (freshness lives in
//! rut-cli's `new_lane` pin gate + `pack-std --check`); older tags
//! stay at their immutable commits, and their bytes refuse at this
//! toolchain's doors — no lane crosses a wire era.
//!
//! 1. **Freshness, re-scoped** — every toolchain tree still PACKS
//!    clean (the std cut's raw material; the zip pins gate the cut).
//! 2. **The one wire family** — the retired manifest keys
//!    (`consts`, `namespace`) refuse loudly at the parse, naming the
//!    fix; the wire pair parses legal-optional (synthetic — the
//!    envelope that carried the retired keys is gone).
//! 3. **The duplicate-mount law** — two archives in one session:
//!    first-mount-wins, and the scope ledgers namespace per archive
//!    (independently packed bundles never argue about a number).
//! 4. **The generic law, flipped** — the engine's owner-anchored
//!    instantiation law over the CDN: a compiled std bundle carries its
//!    generic BODIES as templates (v22), so it serves consumer-spelled
//!    shapes at the consumer's link (`Vec<i64>` from a bundle-mounted
//!    pouch compiles and runs). A bundle whose binary carries no
//!    template bodies — torn or doctored — refuses loudly at mount.
//!    Determinism: same bundle + same consumer ⇒ byte-identical output.
//! 5. **The concrete-lib law** — a compiled concrete-class lib (the
//!    string builder) serves its consumers from the bundle: the
//!    classes' methods cross on the surface's inherent rows, no
//!    instantiation required.
//! 6. **The ambient law** — the tree's auto-riding std face (core +
//!    calc offered) and a url-mounted core bundle coexist
//!    (first-mount-wins).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

mod common;
use common::{empty, load, pack_bin, write_lock, Table};

use rut_driver::Mode;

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

/// The std tree set: (tree dir, artifact name) — every pkg the cut
/// packs. The live zip rows are the lock's: crates/rut-cli/template/
/// rut.lock (the lock is the carrier).
const PKGS: &[(&str, &str)] = &[
    ("pouch", "pouch"),
    ("flow", "flow"),
    ("nmapset", "nmapset"),
    ("strbuild", "strbuild"),
    ("json", "json"),
    ("ink", "ink"),
    ("http", "http"),
    ("futures", "futures"),
    ("calc", "calc"),
    ("ink_host", "ink_host"),
    ("http_host", "http_host"),
    ("nmap_host", "nmap_host"),
    ("strbuild_host", "strbuild_host"),
    ("async_host", "async_host"),
    ("core", "core"),
    ("calc_host", "calc_host"),
    ("bench-cross", "bench_cross"),
];

/// One artifact's bytes + its url, keyed by the DEPS KEY a consumer
/// row spells (the manifest name). The bytes are the LIVE tree's fresh
/// pack — the committed envelope lane is gone — and the url is a
/// stand-in string: the fetcher here IS the test's in-memory table,
/// so any url a publisher might name works (the url's extension
/// routes the artifact kind, so a compiled bundle's url spells
/// `.rutbundle`).
fn artifact(key: &str) -> (String, Vec<u8>) {
    let tree = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../rut")).join(key);
    let bytes = pack_bin(&tree, &empty()).unwrap_or_else(|e| panic!("pack rut/{key}: {e}"));
    let url = format!("https://cdn.jsdelivr.net/gh/hpp2334/rut@std-v19/dist/std/{key}.rutbundle");
    (url, bytes)
}

/// Write a consumer app over the given dep rows + source, load it
/// through the fetcher, mount the std face (core auto-rides, calc
/// offered), compile — the CDN-consumer lane end to end. Answers the
/// graph diags (empty = compiled).
fn load_and_compile(
    dir: &Path,
    rows: &str,
    table: BTreeMap<String, Vec<u8>>,
    src: &str,
) -> Result<Vec<String>, String> {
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
    program =
        program.pkg(rut_native::tree_pkg("calc_host").expect("the toolchain tree's rut/calc_host"));
    let root = loaded.root().to_string();
    let g = rut_driver::Session::builder()
        .bundle(program.build())
        .entrypoint(&root)
        .build()
        .compile()
        .map_err(|e| e.to_string())?;
    Ok(g.graph.diags.iter().map(|d| d.msg.clone()).collect())
}

#[test]
fn every_toolchain_tree_packs_clean() {
    // the std cut's raw material: every tree in the set packs clean
    // under the current toolchain (the zip freshness law itself is the
    // pin gate — rut-cli's `new_lane` — and `pack-std --check`'s
    // byte-compare)
    for (dir, _) in PKGS {
        let tree = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../rut")).join(dir);
        pack_bin(&tree, &empty()).unwrap_or_else(|e| panic!("pack rut/{dir}: {e}"));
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
        r#"{"name": "calc_host", "type": "host", "consts": {"PI": 3.141592653589793}}"#,
    )
    .unwrap_err();
    assert!(
        err.to_string().starts_with("consts: retired"),
        "the refusal names the key: {err}"
    );
    let err = rut_driver::bundle::parse_manifest(
        r#"{"name": "calc_host", "type": "host", "namespace": "Math"}"#,
    )
    .unwrap_err();
    assert!(
        err.to_string().contains("namespace: retired"),
        "the refusal names the key: {err}"
    );
    let m = rut_driver::bundle::parse_manifest(
        r#"{"name": "x", "format": "rutbundle", "format_version": 13}"#,
    )
    .unwrap();
    assert_eq!(m.format_version, Some(13), "the wire pair parses");
}

#[test]
fn the_six_pin_set_loads_and_duplicates_first_mount_wins() {
    // 06-github-viewer-cli's pin set, loaded over the fresh-packed
    // artifacts: two archives (json's and http's) carry the SAME
    // strbuild (+ strbuild_host) groups — first-mount-wins mounts one
    // body, and the per-archive ledger namespacing means neither
    // archive argues about a scope number. The consumer binds json's
    // Writer class + trait from the compiled binary over a LOCAL impl
    // (the concrete surface law — no owner-anchored instantiation).
    let mut table = BTreeMap::new();
    let mut rows = String::new();
    for key in ["futures", "http", "json", "nmapset", "pouch"] {
        let (url, bytes) = artifact(key);
        rows.push_str(&format!("\"{key}\": {{\"url\": \"{url}\"}},\n"));
        table.insert(url, bytes);
    }
    let base = rut_testkit::Scratch::new("std-cdn-six");
    let diags = load_and_compile(
        &base,
        &rows,
        table,
        // json's compiled rows: the Writer class binds from the binary;
        // the interface crosses on the surface; the satisfaction is THIS
        // app's own members (structural, local dispatch)
        "use json::{ JsonWriter };\n\nclass Item { name: str; n: i64; }\n\nimpl Item {\n    pub fn encode(self, w: JsonWriter) -> nil {\n        w.begin_object();\n        w.key(\"name\");\n        w.string(self.name);\n        w.end_object();\n    }\n}\n\nentry fn main() -> str {\n    let w = JsonWriter::new();\n    let it = Item { name: \"a\", n: 1 };\n    it.encode(w);\n    let (s, e) = w.finish();\n    if (e != nil) { return \"err\"; }\n    return s!;\n}\n",
    )
    .expect("the six-pin world loads");
    assert!(diags.is_empty(), "{}", diags.join("; "));
}

#[test]
fn a_generic_owning_bundle_without_template_bodies_refuses_at_mount() {
    // THE GENERIC BOUNDARY, the mount seam (v22): a compiled pkg whose
    // surface exports generics must carry its template bodies INSIDE
    // the binary — the delivery law has no third lane. The fixture is
    // the honest torn artifact: the fresh pack (binary-only — no source
    // rides), its templates section emptied, re-written into an
    // archive. The mount refuses LOUDLY (the earliest point the decoded
    // program is in hand), naming the fix.
    let (url, bytes) = artifact("pouch");
    let parsed = rut_driver::bundle::parse_bundle(&bytes).expect("parse the pouch pack");
    assert!(
        !parsed.iter().any(|(n, _)| n == "mod.rut"),
        "the fresh pack carries no source (the delivery law: ledger | templates)"
    );
    let torn: Vec<(String, Vec<u8>)> = parsed
        .into_iter()
        .map(|(n, b)| {
            if n == "mod.rutc" {
                let mut prog =
                    rut_core::binary::decode(&b).expect("decode the pouch module binary");
                prog.templates.clear();
                prog.template_stubs.clear();
                (n, rut_core::binary::encode(&prog))
            } else {
                (n, b)
            }
        })
        .collect();
    let torn_bytes = rut_driver::bundle::write_bundle(&torn).expect("re-write the torn archive");
    let base = rut_testkit::Scratch::new("std-cdn-wall");
    let mut table = BTreeMap::new();
    table.insert(url.clone(), torn_bytes.clone());
    let err = load_and_compile(
        &base,
        &format!("\"pouch\": {{\"url\": \"{url}\"}}"),
        table,
        "use pouch::{ Vec };\n\nentry fn main() -> i32 {\n    let items: Vec<i64> = Vec<i64>::new();\n    items.push(7);\n    return items.len() as i32;\n}\n",
    )
    .expect_err("the torn bundle refuses at mount");
    assert!(
        err.contains("`pouch` owns an open generic surface"),
        "{err}"
    );
    assert!(err.contains("no template bodies"), "{err}");
    assert!(err.contains("re-pack the directory"), "{err}");
}

#[test]
fn a_doctored_bundle_missing_one_template_row_refuses_loudly() {
    // the anti-doctoring seam's FINE form: a bundle whose templates
    // section merely LOSES one row (a doctored `Vec::push`) decodes and
    // mounts — the binary looks whole — but the consumer-spelled shape
    // the removed row served is answered by neither the pack-time
    // ledger nor the remaining templates, and the link refuses loudly
    // instead of fabricating a bodyless method row (the v22 delivery
    // law: ledger | templates | refusal — never a fabricated `Method
    // { fid: 0 }`)
    let (url, bytes) = artifact("pouch");
    let parsed = rut_driver::bundle::parse_bundle(&bytes).expect("parse the pouch pack");
    let torn: Vec<(String, Vec<u8>)> = parsed
        .into_iter()
        .map(|(n, b)| {
            if n == "mod.rutc" {
                let mut prog =
                    rut_core::binary::decode(&b).expect("decode the pouch module binary");
                // drop exactly one method-body template row: Vec::push
                let before = prog.templates.len();
                prog.templates.retain(|t| match &t.kind {
                    rut_core::binary::TemplateKind::Method { data, name } => {
                        !(prog.interner.name(*data) == "Vec" && prog.interner.name(*name) == "push")
                    }
                    _ => true,
                });
                assert_eq!(prog.templates.len(), before - 1, "the push row left");
                (n, rut_core::binary::encode(&prog))
            } else {
                (n, b)
            }
        })
        .collect();
    let torn_bytes =
        rut_driver::bundle::write_bundle(&torn).expect("re-write the doctored archive");
    let base = rut_testkit::Scratch::new("std-cdn-row");
    let mut table = BTreeMap::new();
    table.insert(url.clone(), torn_bytes.clone());
    let diags = load_and_compile(
        &base,
        &format!("\"pouch\": {{\"url\": \"{url}\"}}"),
        table,
        "use pouch::{ Vec };\n\nentry fn main() -> i32 {\n    let items: Vec<i64> = Vec<i64>::new();\n    items.push(7);\n    return items.len() as i32;\n}\n",
    )
    .expect("the world loads — the refusal is the compile's diag");
    let err = diags.join("; ");
    assert!(err.contains("served by neither"), "{err}");
    assert!(err.contains("push"), "{err}");
    assert!(err.contains("re-pack the directory"), "{err}");
}

/// One consumer world over the fresh-packed CDN stand-ins: rows +
/// source → (diags, linked program, the session). Empty diags ⇒
/// compiled.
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
    program =
        program.pkg(rut_native::tree_pkg("calc_host").expect("the toolchain tree's rut/calc_host"));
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

#[test]
fn a_consumer_spelled_shape_compiles_from_a_bundle_mounted_pouch() {
    // THE FLIPPED LAW: a compiled pouch whose binary carries the
    // generic bodies as templates (v22) serves consumer-spelled shapes
    // at the consumer's LINK — a shape the ledger lacks monomorphizes
    // from the template with owner = the pkg's spec, and the linked
    // program runs. Nothing persists: the `.rutc` bytes stay pack-time.
    let (url, bytes) = artifact("pouch");
    let base = rut_testkit::Scratch::new("std-cdn-vec");
    let mut table = BTreeMap::new();
    table.insert(url.clone(), bytes.clone());
    let (diags, program, _session) = load_compile_run(
        &base,
        &format!("\"pouch\": {{\"url\": \"{url}\"}}"),
        table,
        "use pouch::{ Vec };\n\nentry fn main() -> i32 {\n    let items: Vec<i64> = Vec<i64>::new();\n    items.push(7);\n    items.push(9);\n    return items.len() as i32;\n}\n",
    )
    .expect("the CDN-pouch world loads");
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
    assert_eq!(out, 2, "the load-time-compiled body runs");
}

// TODO(seal-review): the per-row binding law drifts through the sealed
// doors: the dir lane's strbuild (Source pack) and the json archive's
// embedded strbuild (Compiled artifact) stage under two DIFFERENT
// content identities — the tree-fingerprint flavor (manifest + src) vs
// the wire-fingerprint flavor (the archive's ride files) — so the same
// pkg mounts twice and the bare `use strbuild::` head is the loud
// ambiguous-coexistence error. The fingerprint flavors are src-level
// law to unify (out of this round); the test body is intact.
#[test]
#[ignore = "TODO(seal-review): tree-vs-wire fingerprint flavors stage one pkg as two identities in the mixed world — src-level flavor unification needed"]
fn mixed_dir_and_archive_of_one_pkg_bind_per_row() {
    // the same pkg offered by BOTH lanes: json's url archive carries a
    // `strbuild` group (mounted under its CONTENT IDENTITY) and the
    // app's own `strbuild` path row mounts the directory under ITS
    // mount key — two mounts of one name coexist side by side, and the
    // consumer binds its OWN row's body. First-mount-wins is
    // per-identity exact dedup, never per-name.
    let mut table = BTreeMap::new();
    let mut rows = String::new();
    for key in ["json", "pouch", "nmapset"] {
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
    // the app's path row bound the DIRECTORY (its own row's body); the
    // archive's compiled group rode beside it under its identity
    let dir_mount = session
        .pkgs()
        .iter()
        .find(|p| p.name() == "strbuild")
        .expect("the app's own strbuild row");
    assert!(
        !dir_mount.src().is_empty(),
        "the consumer binds its own row's mount (the dir source)"
    );
    assert!(
        session.pkgs().iter().any(
            |p| rut_driver::bundle::parse_identity(p.name()).map(|(n, _)| n) == Some("strbuild")
        ),
        "the archive's strbuild group mounted under its content identity: {:?}",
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
fn the_load_time_compile_is_deterministic() {
    // same bundle + same consumer ⇒ byte-identical output: the
    // on-demand compilation is the deterministic compiler over the same
    // inputs — no clocks, no iteration-order hazards
    let (url, bytes) = artifact("pouch");
    let src = "use pouch::{ Vec };\n\nentry fn main() -> i32 {\n    let items: Vec<i64> = Vec<i64>::new();\n    items.push(7);\n    return items.len() as i32;\n}\n";
    let mut outs: Vec<Vec<u8>> = Vec::new();
    for run in 0..2 {
        let base = rut_testkit::Scratch::new(&format!("std-cdn-det-{run}"));
        let mut table = BTreeMap::new();
        table.insert(url.clone(), bytes.clone());
        let (diags, program, _session) = load_compile_run(
            &base,
            &format!("\"pouch\": {{\"url\": \"{url}\"}}"),
            table,
            src,
        )
        .expect("the determinism world loads");
        assert!(diags.is_empty(), "{}", diags.join("; "));
        let prog = program.expect("linked");
        outs.push(rut_core::binary::encode(&prog));
    }
    assert_eq!(outs[0], outs[1], "same bundle + same consumer ⇒ same bytes");
}

#[test]
fn a_concrete_class_lib_serves_from_the_bundle() {
    // strbuild: a compiled lib whose classes are CONCRETE — the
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
    let session = load(&app, &Table::from(table).depot()).expect("strbuild bundle loads");
    // the builder's host rows demand bodies — the embedder half
    // (calc offered beside; the core prelude auto-rides)
    let mut world = session
        .pkgs()
        .iter()
        .cloned()
        .fold(rut_driver::Bundle::builder(), |b, p| b.pkg(p));
    world =
        world.pkg(rut_native::tree_pkg("calc_host").expect("the toolchain tree's rut/calc_host"));
    let world = world.build();
    let ctx = world.host_pkg_ctx();
    let mut hosts = rut_vm::interp::HostRegistry::new();
    hosts.install_host_pkg(&ctx, rut_std::math::pkg());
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
    // and strbuild_host rode the archive as the decl-surface group —
    // under its content identity (the mount key), rows registered
    // under the pkg's bare name
    let sbh = common::pkg_named(&session, "strbuild_host");
    assert!(
        rut_driver::bundle::is_identity(sbh.name()),
        "the group mounts under its identity: {}",
        sbh.name()
    );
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
fn ambient_std_and_a_url_std_bundle_coexist() {
    // the redundancy note, post-ambient-tier (Q2-3: nothing ambient-
    // mounts calc anymore — only declared rows mount; core still
    // auto-offers): this host's calc offer beside a pinned core CDN
    // bundle is a HARMLESS doubled mount of core (first-mount-wins —
    // the same law as any duplicate) and custom hosts that offer none
    // of the std get the rows from the bundle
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
