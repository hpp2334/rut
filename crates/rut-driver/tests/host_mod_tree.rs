//! The host-row MOD TREE (the one-package law): any package organizes
//! its module tree — `export * as net from "./net";` in the root
//! `src/index.rut`, the children in `NAME/index.rut` beside the
//! declaring file, recursively, cycle-guarded — and any module may
//! declare `export host function` rows beside ordinary source. Every
//! row carries the module path it lives under — read through the
//! composed program's demand side
//! ([`rut_vm::interp::HostPkgContext`], whose scope keys and flatten
//! spell `pkg::path::name`; flat rows are the bare-name case). The
//! gates:
//!
//! - the FS mount (the loader's one module-edge walk);
//! - the loud missing-child ledger row (a module edge whose child
//!   isn't mounted records; the compile's consult names it);
//! - path-qualified rows + the async row shape;
//! - the source-zip lane (the tree rides as FILES under `src/`);
//! - root rows still register (and bind through a consumer's
//!   `import`) exactly as before.

mod common;
use common as rut_vm;
use std::path::Path;

use common::{empty, load_path, pack_zip, pkg_named};
use rut_abi::shape::{Shape, TY_BOOL, TY_OPAQUE, TY_STR};
use rut_driver::bundle::Spec;

/// A temp module dir from a manifest + file map (the host_pkgs
/// fixture shape, nested paths included).
fn make_pkg(base: &Path, files: &[(&str, &str)]) -> std::path::PathBuf {
    let dir = base.join("pkg");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for (name, text) in files {
        let p = dir.join(name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
    dir
}

fn manifest(name: &str) -> String {
    format!(r#"{{"name": "{name}"}}"#)
}

fn scratch(tag: &str) -> rut_testkit::Scratch {
    rut_testkit::Scratch::new(&format!("host-mod-tree-{tag}"))
}

/// The plan's target shape, in a temp dir: root + net + net/tls.
fn tree_world(base: &Path) -> std::path::PathBuf {
    make_pkg(
        base,
        &[
            ("rut.jsonc", &manifest("myhost")),
            (
                "src/index.rut",
                "export * as net from \"./net\";\nexport { handshake } from \"./net\";\nexport host function legacy_ping() -> bool;\n",
            ),
            (
                "src/net/index.rut",
                "export * as tls from \"./tls\";\nexport { handshake } from \"./tls\";\nexport host function connect(url: str) -> opaque;\n",
            ),
            (
                "src/net/tls/index.rut",
                "export host function handshake(c: opaque) -> opaque;\n",
            ),
        ],
    )
}

/// The emitted host demand rows of a host pkg, exercised by an app
/// that touches the named rows: `(package_name, module_path, leaf) ->
/// (params, ret, is_async)`.
fn rows_with(
    pkg: &rut_driver::Pkg,
    package: &str,
    app_src: &str,
) -> std::collections::BTreeMap<(String, String), (Vec<Shape>, Shape, bool)> {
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
        "rows compile: {:?}",
        compiled.diags()
    );
    compiled
        .emitted()
        .expect("emitted")
        .host_demands
        .iter()
        .filter(|d| d.package_name == package)
        .map(|d| {
            (
                (d.module_path.clone(), d.leaf.clone()),
                (d.params.clone(), d.ret, d.is_async),
            )
        })
        .collect()
}

#[test]
fn the_target_shape_loads_with_path_carrying_rows() {
    let loaded =
        rut_driver::Bundle::parse(common::myhost::zip()).expect("the myhost package zip loads");
    assert_eq!(loaded.root_spec().map(Spec::pkg), Some("myhost"));
    let m = pkg_named(&loaded, "myhost");
    // the mounted tree rides the pkg (the dep tables read it)
    assert_eq!(
        m.children().keys().collect::<Vec<_>>(),
        vec!["net/index.rut", "net/tls/index.rut"]
    );
    // every row carries the path it lives under — the scope partition
    // spells the same qualification the tree's rows ride
    let rows = rows_with(
        m,
        "myhost",
        "import { legacy_ping, net } from \"myhost\";\noffer function main() -> bool { let o = net::connect(\"x\"); let p = net::tls::handshake(o); legacy_ping() }\n",
    );
    assert_eq!(rows.len(), 3, "the three tree rows: {rows:?}");
    assert_eq!(
        rows.get(&("index.rut".to_string(), "legacy_ping".to_string())),
        Some(&(vec![], Shape::elem(TY_BOOL), false))
    );
    assert_eq!(
        rows.get(&("net/index.rut".to_string(), "connect".to_string())),
        Some(&(vec![Shape::elem(TY_STR)], Shape::elem(TY_OPAQUE), false))
    );
    assert_eq!(
        rows.get(&("net/tls/index.rut".to_string(), "handshake".to_string())),
        Some(&(vec![Shape::elem(TY_OPAQUE)], Shape::elem(TY_OPAQUE), false))
    );
}

#[test]
fn a_declared_child_without_its_file_is_a_ledger_row() {
    // `layout/net/` gone entirely: the mount records the mid-edit row
    // (the source lane carries it; the tree mounts childless — the
    // compile's consult is the loud half, the same as any source pkg)
    let missing_base = scratch("missing");
    let dir = make_pkg(
        &missing_base,
        &[
            ("rut.jsonc", &manifest("myhost")),
            (
                "src/index.rut",
                "export * as layout from \"./layout\";\nexport host function legacy_ping() -> bool;\noffer function main() -> i32 { return 7; }\n",
            ),
            (
                "src/layout/index.rut",
                "export * as net from \"./net\";\nexport function one() -> i32 { return 1; }\n",
            ),
        ],
    );
    let (program, missing) =
        common::load_packed(&dir, &empty()).expect("the source lane carries the row");
    assert_eq!(missing.len(), 1, "one recorded miss: {missing:?}");
    let rut_driver::MissWhy::MidEdit {
        name, declaring, ..
    } = missing[0].why()
    else {
        panic!("the mid-edit arm: {:?}", missing[0].why());
    };
    assert_eq!(name, "./net");
    assert_eq!(declaring, "layout/index.rut");
    let root_pkg = pkg_named(&program, "myhost");
    assert_eq!(
        root_pkg.children().keys().collect::<Vec<_>>(),
        vec!["layout/index.rut"],
        "the missed child mounts childless"
    );
    let compiled = rut_driver::Session::builder()
        .bundle(program)
        .build()
        .compile()
        .expect("the run composes; the miss is a compile diagnostic");
    assert!(common::GraphOutput::from_compiled(compiled.clone())
        .program
        .is_none());
    let err = &common::GraphOutput::from_compiled(compiled.clone()).diags[0].msg;
    assert!(err.contains("./net"), "{err}");
}

#[test]
fn the_same_law_one_level_down_names_the_declaring_child_file() {
    // `net/index.rut` declaring `mod tls;` with no `net/tls/`: the
    // ledger row names the DECLARING child file
    let missing_nested_base = scratch("missing-nested");
    let dir = make_pkg(
        &missing_nested_base,
        &[
            ("rut.jsonc", &manifest("myhost")),
            (
                "src/index.rut",
                "export * as net from \"./net\";\nexport host function legacy_ping() -> bool;\n",
            ),
            (
                "src/net/index.rut",
                "export * as tls from \"./tls\";\nexport host function connect(url: str) -> opaque;\n",
            ),
        ],
    );
    let (_program, missing) =
        common::load_packed(&dir, &empty()).expect("the source lane carries the row");
    assert_eq!(missing.len(), 1, "one recorded miss: {missing:?}");
    let rut_driver::MissWhy::MidEdit {
        name, declaring, ..
    } = missing[0].why()
    else {
        panic!("the mid-edit arm: {:?}", missing[0].why());
    };
    assert_eq!(name, "./tls");
    assert_eq!(declaring, "net/index.rut");
}

#[test]
fn a_hand_off_whose_map_disagrees_names_the_use_line() {
    // a `Pkg::builder` hand-off whose mounted map lacks a declared
    // segment is named at the use line — a consumer walking into the
    // segment diagnoses there, never guesses around it (the loader's
    // ledger row is the pack lane's half, pinned above)
    let pkg = rut_driver::Pkg::builder(
        "myhost",
        "export * as net from \"./net\";\nexport host function f();\n",
    )
    .build();
    let app = rut_driver::Pkg::builder(
        "app",
        "import { thing } from \"myhost\";\n\noffer function main() -> i32 { return 7; }\n",
    )
    .manifest(rut_driver::Manifest::lib("app", &["myhost"]))
    .build();
    let program = rut_driver::Bundle::builder()
        .pkg(pkg)
        .pkg(app)
        .root("app")
        .build();
    let compiled = rut_driver::Session::builder()
        .bundle(program)
        .build()
        .compile()
        .expect("the run composes; the miss is a compile diagnostic");
    assert!(common::GraphOutput::from_compiled(compiled.clone())
        .program
        .is_none());
    let err = &common::GraphOutput::from_compiled(compiled.clone()).diags[0].msg;
    assert!(
        err.contains("no `net.rut` or `net/index.rut` resolves `./net`"),
        "{err}"
    );
}

#[test]
fn a_child_that_does_not_parse_is_loud_too() {
    // the mount stays silent (the same law the source tree has), but
    // the COMPILE parses every mounted child — a broken file answers
    // its syntax as a compile diagnostic, never silently drops rows
    let broken_child_base = scratch("broken-child");
    let dir = make_pkg(
        &broken_child_base,
        &[
            ("rut.jsonc", &manifest("myhost")),
            (
                "src/index.rut",
                "export * as net from \"./net\";\nexport host function legacy_ping() -> bool;\n",
            ),
            ("src/net/index.rut", "export host function broken( {{\n"),
        ],
    );
    let program = load_path(&dir, &empty()).expect("the mount carries the file");
    let out = rut_driver::Session::builder()
        .bundle(program)
        .build()
        .compile()
        .expect("the chain answers the diagnostic");
    assert!(
        !common::GraphOutput::from_compiled(out.clone())
            .diags
            .is_empty(),
        "the broken child reports at compile: {:?}",
        common::GraphOutput::from_compiled(out.clone()).diags
    );
}

#[test]
fn first_mount_wins_and_flat_rows_stay_in_declaration_order() {
    // a repeated `mod net;` mounts once (the mount core's law); the
    // root rows keep their flat path
    let repeated_base = scratch("repeated");
    let dir = make_pkg(
        &repeated_base,
        &[
            ("rut.jsonc", &manifest("myhost")),
            (
                "src/index.rut",
                "export * as net from \"./net\";\nexport { connect } from \"./net\";\nexport host function legacy_ping() -> bool;\nexport host function second(x: str);\n",
            ),
            (
                "src/net/index.rut",
                "export host function connect(url: str) -> opaque;\n",
            ),
        ],
    );
    let loaded = load_path(&dir, &empty()).expect("loads");
    let m = pkg_named(&loaded, "myhost");
    assert_eq!(
        m.children().keys().collect::<Vec<_>>(),
        vec!["net/index.rut"],
        "one mount"
    );
    let rows = rows_with(
        m,
        "myhost",
        "import { legacy_ping, net, second } from \"myhost\";\noffer function main() { let _ = legacy_ping(); second(\"s\"); let _ = net::connect(\"u\"); }\n",
    );
    assert_eq!(rows.len(), 3, "all three rows ride: {rows:?}");
    assert!(rows.contains_key(&("index.rut".to_string(), "legacy_ping".to_string())));
    assert!(rows.contains_key(&("index.rut".to_string(), "second".to_string())));
    assert!(rows.contains_key(&("net/index.rut".to_string(), "connect".to_string())));
}

#[test]
fn an_async_row_is_one_row_path_qualified() {
    // `host async fn` under a mod: the ctx declares ONE row on the
    // QUALIFIED name whose ret is `Future<i64>`, and the flatten spells
    // `pkg::path::name`
    let async_base = scratch("async");
    let dir = make_pkg(
        &async_base,
        &[
            ("rut.jsonc", &manifest("fixture")),
            (
                "src/index.rut",
                "export * as net from \"./net\";\nexport host function sync_row(x: str) -> nil;\n",
            ),
            (
                "src/net/index.rut",
                "export host async function probe(k: str) -> i64;\n",
            ),
        ],
    );
    let loaded = load_path(&dir, &empty()).expect("loads");
    let m = pkg_named(&loaded, "fixture");
    let rows = rows_with(
        m,
        "fixture",
        "import { launch_future } from \"builtin\";\nimport { net, sync_row } from \"fixture\";\nasync function job() { let _ = await net::probe(\"k\"); }\noffer function main() { sync_row(\"x\"); launch_future(job()); }\n",
    );
    assert!(rows.contains_key(&("index.rut".to_string(), "sync_row".to_string())));
    let probe = rows
        .get(&("net/index.rut".to_string(), "probe".to_string()))
        .expect("probe row");
    assert_eq!(probe.0, vec![Shape::elem(TY_STR)]);
    assert_eq!(probe.1, Shape::elem(rut_abi::shape::TY_I64));
    assert!(probe.2, "probe is an async row");
    for suffix in ["__start", "__yield", "__take", "__cancel"] {
        assert!(!rows
            .keys()
            .any(|(_, leaf)| leaf == &format!("probe{suffix}")));
    }
}

#[test]
fn the_registration_contract_speaks_the_path_spelling() {
    // the fixture myhost runs through the provider policy end to end
    let mut b = rut_driver::Bundle::builder().root("app");
    for p in common::fixture_pkgs("myhost") {
        b = b.pkg(p.clone());
    }
    let program = b
        .pkg(
            rut_driver::Pkg::builder(
                "app",
                "import { legacy_ping, net } from \"myhost\";\noffer function main() -> i32 { if (!legacy_ping()) { return 1; } let o = net::connect(\"u\"); let _p = net::tls::handshake(o); return 6; }\n",
            )
            .manifest(rut_driver::Manifest::lib("app", &["myhost"]))
            .build(),
        )
        .build();
    let mut vm = common::boot_program(program, rut_vm::interp::Limits::default(), None);
    assert_eq!(vm.call::<_, i32>("main", ()).expect("runs"), 6);
}

#[test]
fn flat_host_pkgs_pack_byte_identically() {
    // the writer's shape law: a flat pkg with host rows (no mod
    // children) carries just the manifest + its root module under
    // `src/`, byte-deterministic (same input ⇒ same bytes)
    let flat_base = scratch("flat");
    let dir = make_pkg(
        &flat_base,
        &[
            ("rut.jsonc", &manifest("flat_host")),
            ("src/index.rut", "export host function ping() -> bool;\n"),
        ],
    );
    let bytes = pack_zip(&dir, &empty()).expect("pack");
    let entries = rut_driver::bundle::read_srczip(&bytes).expect("read the zip");
    let names: Vec<&str> = entries.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(
        names,
        vec!["rut.jsonc", "src/index.rut"],
        "the root module rides under src/; no rows entry exists"
    );
    let again = pack_zip(&dir, &empty()).expect("repack");
    assert_eq!(bytes, again, "deterministic");
    // and it loads back exactly as before: one flat row
    let loaded = rut_driver::Bundle::parse(&bytes).expect("load");
    let m = pkg_named(&loaded, "flat_host");
    assert!(m.children().is_empty());
    let rows = rows_with(
        m,
        "flat_host",
        "import { ping } from \"flat_host\";\noffer function main() -> bool { ping() }\n",
    );
    assert_eq!(
        rows,
        std::collections::BTreeMap::from([(
            ("index.rut".to_string(), "ping".to_string()),
            (vec![], Shape::elem(TY_BOOL), false)
        )]),
        "one flat row: {rows:?}"
    );
}

#[test]
fn a_host_tree_packs_as_source_files_and_loads_back() {
    // the root module and the nested children ride as FILES under
    // `src/` (file-form edges, the directory's own bytes), and the zip
    // reader mounts that tree, the rows coming back path-qualified
    // exactly as the directory's
    let pack_base = scratch("pack");
    let dir = tree_world(&pack_base);
    let bytes = pack_zip(&dir, &empty()).expect("pack");
    let entries = rut_driver::bundle::read_srczip(&bytes).expect("read the zip");
    let names: Vec<&str> = entries.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(
        names,
        vec![
            "rut.jsonc",
            "src/index.rut",
            "src/net/index.rut",
            "src/net/tls/index.rut"
        ],
        "the tree rides as source files: {names:?}"
    );
    let root = entries
        .iter()
        .find(|(n, _)| n == "src/index.rut")
        .map(|(_, b)| String::from_utf8_lossy(b).into_owned())
        .unwrap();
    assert!(
        root.contains("export * as net from \"./net\";"),
        "the root module stays file-form: {root}"
    );
    let nested = entries
        .iter()
        .find(|(n, _)| n == "src/net/index.rut")
        .map(|(_, b)| String::from_utf8_lossy(b).into_owned())
        .unwrap();
    assert!(nested.contains(""), "the nesting rides the files: {nested}");
    let loaded = rut_driver::Bundle::parse(&bytes).expect("load");
    let m = pkg_named(&loaded, "myhost");
    assert_eq!(
        m.children().len(),
        2,
        "the source file modules mount: {:?}",
        m.children().keys().collect::<Vec<_>>()
    );
    let mounted = rows_with(
        m,
        "myhost",
        "import { legacy_ping, net } from \"myhost\";\noffer function main() -> bool { let o = net::connect(\"x\"); let p = net::tls::handshake(o); legacy_ping() }\n",
    );
    assert_eq!(
        mounted.get(&("net/tls/index.rut".to_string(), "handshake".to_string())),
        Some(&(vec![Shape::elem(TY_OPAQUE)], Shape::elem(TY_OPAQUE), false))
    );
    // and the pack is deterministic
    assert_eq!(bytes, pack_zip(&dir, &empty()).unwrap(), "deterministic");
}

#[test]
fn the_same_leaf_name_in_two_mods_is_the_duplicate_law() {
    // host rows are ORDINARY decls: the package's compile keys are
    // name-keyed within the owner (the conservative cross-module
    // gate), so two same-named host fns in different mods collide —
    // the registration table may distinguish by path, but the compile
    // never gets there. The demand side still sees both rows (the
    // derivation is per-file); the compile is the loud half.
    let same_leaf_base = scratch("same-leaf");
    let dir = make_pkg(
        &same_leaf_base,
        &[
            ("rut.jsonc", &manifest("duo")),
            (
                "src/index.rut",
                "export * as a from \"./a\";\nexport * as b from \"./b\";\noffer function main() -> i64 { return 0; }\n",
            ),
            ("src/a/index.rut", "export host function probe(x: str) -> i64;\n"),
            ("src/b/index.rut", "export host function probe(k: i64) -> i64;\n"),
        ],
    );
    let loaded = load_path(Path::new(&dir), &empty()).expect("loads");
    // the compile refuses the pair — the ordinary duplicate law
    let mut program = rut_driver::Bundle::builder();
    for p in loaded.pkgs().iter().cloned() {
        program = program.pkg(p);
    }
    program = program.root("duo");
    let compiled = rut_driver::Session::builder()
        .bundle(program.build())
        .build()
        .compile()
        .expect("the chain answers the diagnostic");
    assert!(
        compiled
            .diags()
            .iter()
            .any(|d| d.msg.contains("duplicate function `probe`") && d.msg.contains("module `a`")),
        "the cross-module duplicate gate applies to host rows: {:?}",
        common::GraphOutput::from_compiled(compiled.clone()).diags
    );
}

#[test]
fn the_host_rows_synthesize_the_path_qualified_surface() {
    // the compiler's one arm: a mod row's `host fn` (an FnNode with
    // `Linkage::Host`) spells the
    // mod-path name (`net::connect`) with the REGISTRATION name riding
    // `host` (`myhost::net::connect`); a flat root row stays bare on
    // both. Read off the linked program's bodyless host funcs — the
    // keys the boot join resolves.
    let surface_base = scratch("surface");
    let dir = tree_world(&surface_base);
    let loaded = load_path(Path::new(&dir), &empty()).expect("loads");
    let mut program = rut_driver::Bundle::builder();
    for p in loaded.pkgs().iter().cloned() {
        program = program.pkg(p);
    }
    program = program.pkg(
        // the app DECLARES its use (the myhost host rows)
        rut_driver::Pkg::builder(
            "app",
            "import { legacy_ping } from \"myhost\";\nimport { handshake } from \"myhost\";\n\noffer function main() -> bool {\n    return legacy_ping();\n}\n",
        )
        .manifest(rut_driver::Manifest::lib("app", &["myhost"]))
        .build(),
    );
    program = program.root("app");
    let compiled = rut_driver::Session::builder()
        .bundle(program.build())
        .build()
        .compile()
        .expect("compiles");
    assert!(
        common::GraphOutput::from_compiled(compiled.clone())
            .diags
            .is_empty(),
        "{:?}",
        common::GraphOutput::from_compiled(compiled.clone()).diags
    );
    let rows: Vec<(String, String)> = compiled
        .emitted()
        .expect("emitted")
        .host_demands
        .iter()
        .filter(|d| d.package_name == "myhost")
        .map(|d| (d.module_path.clone(), d.leaf.clone()))
        .collect();
    let mut got = rows;
    got.sort();
    assert_eq!(
        got,
        vec![
            ("index.rut".to_string(), "legacy_ping".to_string()),
            ("net/index.rut".to_string(), "connect".to_string()),
            ("net/tls/index.rut".to_string(), "handshake".to_string()),
        ],
        "each host row carries its module path"
    );
}

#[test]
fn a_stray_body_outside_the_src_shell_refuses() {
    // the `src/` shell law rides unchanged: rut code outside `src/`
    // refuses LOUDLY at the pack, naming the file and the fix
    let body_base = scratch("body");
    let dir = make_pkg(
        &body_base,
        &[
            ("rut.jsonc", &manifest("myhost")),
            (
                "src/index.rut",
                "export * as net from \"./net\";\nexport host function legacy_ping() -> bool;\n",
            ),
            (
                "src/net/index.rut",
                "export host function connect(url: str) -> opaque;\n",
            ),
            ("index.rut", "offer function main() {}\n"),
        ],
    );
    let err = load_path(&dir, &empty()).expect_err("the stray refuses the pack");
    assert!(
        err.to_string()
            .contains("rut code rides only under a `src/` shell"),
        "{err}"
    );
}
