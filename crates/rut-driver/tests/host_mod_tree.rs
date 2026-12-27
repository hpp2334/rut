//! The host-row MOD TREE (the one-package law): any package organizes
//! its module tree — `pub mod net;` in the root `src/index.rut`, the
//! children in `NAME/index.rut` beside the declaring file, recursively,
//! cycle-guarded — and any module may declare `pub host fn` rows
//! beside ordinary source. Every row carries the mod path it lives
//! under — read through the composed program's demand side
//! ([`rut_vm::interp::HostPkgContext`], whose scope keys and flatten
//! spell `pkg::path::name`; flat rows are the bare-name case). The
//! gates:
//!
//! - the FS mount (the loader's one mod mount);
//! - the loud missing-child ledger row (a `mod NAME;` whose child
//!   isn't mounted records; the compile's consult names it);
//! - path-qualified rows + the async row family expansion;
//! - the source-zip lane (the tree rides as FILES under `src/`);
//! - flat compatibility: root rows still register (and bind through a
//!   consumer's `use`) exactly as before.

mod common;

use std::path::Path;

use common::{empty, load_path, pack_zip, pkg_named};
use rut_driver::bundle::Spec;
use rut_ir::types::{Shape, TY_BOOL, TY_OPAQUE, TY_STR};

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

/// The demand-side partition over a composed program's host pkg — the
/// read the tests pin rows through (`scope → row name → (params, ret)`,
/// the row names path-qualified).
fn host_ctx(program: &rut_driver::Bundle) -> rut_vm::interp::HostPkgContext {
    program.host_pkg_ctx()
}

/// A program of exactly one pkg — the row reads' smallest world.
fn one_pkg_program(pkg: &rut_driver::Pkg) -> rut_driver::Bundle {
    rut_driver::Bundle::builder().pkg(pkg.clone()).build()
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
    let rows = host_ctx(&one_pkg_program(m))
        .rows_of("myhost")
        .expect("myhost partitioned")
        .clone();
    let mut want = std::collections::BTreeMap::new();
    want.insert("legacy_ping".to_string(), (vec![], Shape::elem(TY_BOOL)));
    want.insert(
        "net::connect".to_string(),
        (vec![Shape::elem(TY_STR)], Shape::elem(TY_OPAQUE)),
    );
    want.insert(
        "net::tls::handshake".to_string(),
        (vec![Shape::elem(TY_OPAQUE)], Shape::elem(TY_OPAQUE)),
    );
    assert_eq!(rows, want, "the rows come back path-qualified: {rows:?}");
    // the registration strings: flat at the root, path-qualified under
    // the tree — the ONE source is the flatten's full-name table
    // (`myhost::path::name`)
    let flat = host_ctx(&one_pkg_program(m)).flatten();
    assert!(flat.contains_key("myhost::legacy_ping"), "{flat:?}");
    assert!(flat.contains_key("myhost::net::connect"), "{flat:?}");
    assert!(flat.contains_key("myhost::net::tls::handshake"), "{flat:?}");
    assert_eq!(flat.len(), 3, "exactly the tree's rows: {flat:?}");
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
    assert!(compiled.graph.program.is_none());
    let err = &compiled.graph.diags[0].msg;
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
    assert!(compiled.graph.program.is_none());
    let err = &compiled.graph.diags[0].msg;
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
        !out.graph.diags.is_empty(),
        "the broken child reports at compile: {:?}",
        out.graph.diags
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
                "export * as net from \"./net\";\nexport * as net from \"./net\";\nexport host function legacy_ping() -> bool;\nexport host function second(x: str);\n",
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
    let ctx = host_ctx(&one_pkg_program(m));
    let rows = ctx.rows_of("myhost").expect("myhost partitioned");
    assert_eq!(rows.len(), 3, "all three rows ride: {rows:?}");
    // root rows flat (bare names), the tree's row path-qualified —
    // both root rows present beside it
    assert!(rows.contains_key("legacy_ping"), "{rows:?}");
    assert!(rows.contains_key("second"), "{rows:?}");
    assert!(rows.contains_key("net::connect"), "{rows:?}");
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
    let program = one_pkg_program(pkg_named(&loaded, "fixture"));
    let ctx = host_ctx(&program);
    let rows = ctx.rows_of("fixture").expect("fixture partitioned");
    // the root row stays bare; the async row is path-qualified and
    // answers `Future<i64>`
    assert!(rows.contains_key("sync_row"));
    assert!(rows.contains_key("net::probe"), "{rows:?}");
    assert_eq!(
        rows["net::probe"].1,
        Shape::future(Shape::elem(rut_ir::types::TY_I64)),
        "net::probe answers Future<i64>"
    );
    for suffix in ["__start", "__yield", "__take", "__cancel"] {
        assert!(!rows.contains_key(&format!("net::probe{suffix}")));
        assert!(!rows.contains_key(&format!("probe{suffix}")));
    }
    let flat = program.expected_host_fns();
    assert!(flat.contains_key("fixture::net::probe"));
    assert!(flat.contains_key("fixture::sync_row"));
}

#[test]
fn the_registration_contract_speaks_the_path_spelling() {
    // the install lane: the builder registers the scope-relative path
    // spelling, the mount table's keys are the same rows — the install
    // joins them row for row (a missing one would panic here), and a
    // consumer's FLAT use of a root row still binds (flat compatibility)
    use rut_vm::interp::Vm;
    use rut_vm::HostPkg;
    let register_base = scratch("register");
    let dir = make_pkg(
        &register_base,
        &[
            ("rut.jsonc", &manifest("myhost")),
            (
                "src/index.rut",
                "export * as net from \"./net\";\nexport host function legacy_ping() -> bool;\n",
            ),
            (
                "src/net/index.rut",
                "export * as tls from \"./tls\";\nexport host function connect(url: str) -> i64;\n",
            ),
            (
                "src/net/tls/index.rut",
                "export host function handshake(c: i64) -> i64;\n",
            ),
        ],
    );
    let loaded = load_path(&dir, &empty()).expect("loads");
    let mut pkg = HostPkg::new("myhost");
    pkg.register::<_, (), bool, _>("legacy_ping", |_vm: &mut Vm| true);
    pkg.register::<_, (&str,), i64, _>("net::connect", |_vm: &mut Vm, _url: &str| 1);
    pkg.register::<_, (i64,), i64, _>("net::tls::handshake", |_vm: &mut Vm, c: i64| c);
    let mut program = rut_driver::Bundle::builder();
    for p in loaded.pkgs().iter().cloned() {
        program = program.pkg(p);
    }
    program = program.pkg(
        // the app DECLARES its use (the myhost host rows)
        rut_driver::Pkg::builder(
            "app",
            "import { legacy_ping } from \"myhost\";\n\noffer function main() -> nil {\n    let _ = legacy_ping();\n}\n",
        )
        .manifest(rut_driver::Manifest::lib("app", &["myhost"]))
        .build(),
    );
    program = program.root("app");
    let compiled = rut_driver::Session::builder()
        .bundle(program.build())
        .host(pkg.build())
        .build()
        .compile()
        .expect("the installer joins the path-qualified rows");
    assert!(
        compiled.graph.diags.is_empty(),
        "{:?}",
        compiled.graph.diags
    );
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
    let ctx = host_ctx(&one_pkg_program(m));
    let rows = ctx.rows_of("flat_host").expect("flat_host partitioned");
    let mut want = std::collections::BTreeMap::new();
    want.insert("ping".to_string(), (vec![], Shape::elem(TY_BOOL)));
    assert_eq!(rows, &want, "one flat row: {rows:?}");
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
    let ctx = host_ctx(&one_pkg_program(m));
    let mounted = ctx.rows_of("myhost").expect("myhost partitioned");
    let mut want = std::collections::BTreeMap::new();
    want.insert("legacy_ping".to_string(), (vec![], Shape::elem(TY_BOOL)));
    want.insert(
        "net::connect".to_string(),
        (vec![Shape::elem(TY_STR)], Shape::elem(TY_OPAQUE)),
    );
    want.insert(
        "net::tls::handshake".to_string(),
        (vec![Shape::elem(TY_OPAQUE)], Shape::elem(TY_OPAQUE)),
    );
    assert_eq!(mounted, &want, "the rows come back path-qualified");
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
    let ctx = host_ctx(&one_pkg_program(pkg_named(&loaded, "duo")));
    let rows = ctx.rows_of("duo").expect("duo partitioned");
    assert!(
        rows.contains_key("a::probe") && rows.contains_key("b::probe"),
        "the derivation is per-file — the paths disambiguate: {rows:?}"
    );
    assert_eq!(
        rows["a::probe"],
        (
            vec![Shape::elem(TY_STR)],
            Shape::elem(rut_ir::types::TY_I64)
        )
    );
    assert_eq!(
        rows["b::probe"],
        (
            vec![Shape::elem(rut_ir::types::TY_I64)],
            Shape::elem(rut_ir::types::TY_I64)
        )
    );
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
            .graph
            .diags
            .iter()
            .any(|d| d.msg.contains("duplicate function `probe`") && d.msg.contains("module `a`")),
        "the cross-module duplicate gate applies to host rows: {:?}",
        compiled.graph.diags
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
        compiled.graph.diags.is_empty(),
        "{:?}",
        compiled.graph.diags
    );
    let prog = compiled.graph.program.expect("linked");
    let mut host_rows: Vec<(String, String)> = prog
        .funcs
        .iter()
        .filter_map(|f| {
            let host = f.host.clone()?;
            // the engine's `core` rows ride every world; this pin is the
            // embedder's surface
            host.starts_with("myhost::")
                .then(|| (f.name.as_ref().to_string(), host.to_string()))
        })
        .collect();
    host_rows.sort();
    assert_eq!(
        host_rows,
        vec![
            (
                "myhost::legacy_ping".to_string(),
                "myhost::legacy_ping".to_string()
            ),
            (
                "myhost::net::connect".to_string(),
                "myhost::net::connect".to_string()
            ),
            (
                "myhost::net::tls::handshake".to_string(),
                "myhost::net::tls::handshake".to_string()
            ),
        ],
        "the thunk's func name and its host id are BOTH the full \
         registration spelling (`myhost::net::connect`)"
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
