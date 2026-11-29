//! The program value's compose door — the contract's journey shapes,
//! pinned through the doors embedders spell: [`BundleBuilder`]
//! (`module`/`manifest`/`pkg`/`build`), [`PkgBuilder`]
//! (`children`/`manifest`/`build`), and `Session::builder()`
//! (`bundle`/`host`/`entrypoint`/`build` → `compile`).

mod common;
use common::{empty, pack_bin};

use rut_driver::{BundleBuilder, Session};

const APP: &str = "use util::{twice};\n\nentry fn go() -> i64 {\n    return twice(21);\n}\n";
const UTIL: &str = "pub fn twice(v: i64) -> i64 {\n    return v * 2;\n}\n";

#[test]
fn a_bare_module_composes_and_compiles() {
    // the bare single-module world: `BundleBuilder::module` is the
    // whole program, its name the root — the core prelude auto-rides
    let compiled = Session::builder()
        .bundle(
            BundleBuilder::module(
                "app",
                "entry fn go() -> i64 { return 6 * 7; }\n",
                rut_ast::parser::Mode::Impl,
            )
            .build(),
        )
        .build()
        .compile()
        .expect("the bare world composes");
    assert!(
        compiled.graph.diags.is_empty(),
        "{:?}",
        compiled
            .graph
            .diags
            .iter()
            .map(|d| &d.msg)
            .collect::<Vec<_>>()
    );
}

#[test]
fn a_dep_pair_composes_through_pkgs_and_the_reads_answer() {
    // the dep-carrying world: the root's manifest declares the use,
    // the dep rides `Pkg::builder` — then the reads answer (the root,
    // the rows in mount order, the src/children faces)
    let program = BundleBuilder::module("app", APP, rut_ast::parser::Mode::Impl)
        .manifest(rut_driver::Manifest::lib("app", &["util"]))
        .pkg(rut_driver::Pkg::builder("util", UTIL, rut_ast::parser::Mode::Impl).build())
        .build();
    assert_eq!(program.root(), "app");
    assert_eq!(program.pkgs().len(), 2, "the root, then the dep");
    assert_eq!(program.pkgs()[0].name(), "app");
    assert_eq!(program.pkgs()[0].src(), APP);
    assert_eq!(program.pkgs()[1].name(), "util");
    assert_eq!(program.pkgs()[1].src(), UTIL);
    assert_eq!(program.pkgs()[1].mode(), rut_ast::parser::Mode::Impl);
    assert!(program.missing().is_empty(), "no recorded misses yet");
    let compiled = Session::builder()
        .bundle(program)
        .build()
        .compile()
        .expect("the dep pair composes");
    assert!(
        compiled.graph.diags.is_empty(),
        "{:?}",
        compiled
            .graph
            .diags
            .iter()
            .map(|d| &d.msg)
            .collect::<Vec<_>>()
    );
}

#[test]
fn a_decl_module_mounts_as_its_own_mode() {
    // `Mode::Decl` is the surface-only dev state: the pkg's mode read
    // answers Decl and the compile keeps it a decl unit (nothing to
    // run — the program composes, the compile answers)
    let program = BundleBuilder::module(
        "host",
        "pub host fn ping(x: i32) -> i32;\n",
        rut_ast::parser::Mode::Decl,
    )
    .build();
    assert_eq!(program.pkgs()[0].mode(), rut_ast::parser::Mode::Decl);
}

#[test]
fn a_parsed_bundle_answers_the_program_reads_and_the_demand_side() {
    // the wire origin: a directory packs, the bytes parse back — the
    // frozen value answers root/pkgs and the demand-side host rows
    // (the same snapshot `declared_host_fns` spells, read off the
    // program itself)
    let base = rut_testkit::Scratch::new("program-value");
    let dir = base.join("host");
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("rut.jsonc"),
        r#"{"name": "host", "type": "host", "entry": {"type": "./mod.d.rut"}}"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("src/mod.d.rut"),
        "pub host fn ping(x: i32) -> i32;\n",
    )
    .unwrap();
    let bytes = pack_bin(&dir, &empty()).expect("pack the host pkg");
    let program = rut_driver::Bundle::parse(&bytes).expect("the decl root parses");
    assert!(program.is_host());
    assert_eq!(program.root(), "host");
    assert_eq!(program.pkgs().len(), 1);
    assert_eq!(program.pkgs()[0].name(), "host");
    assert_eq!(
        program.pkgs()[0].mode(),
        rut_ast::parser::Mode::Decl,
        "the host surface is a decl unit"
    );
    assert_eq!(
        program.pkgs()[0].src(),
        "pub host fn ping(x: i32) -> i32;\n"
    );
    let expected = program.expected_host_fns();
    assert_eq!(
        expected.len(),
        1,
        "exactly the surface's row rides the demand side: {expected:?}"
    );
    assert!(
        expected.contains_key("host::ping"),
        "the full `scope::name` spelling: {expected:?}"
    );
}

#[test]
fn the_run_chain_compiles_a_parsed_program() {
    // the wire origin through the run: pack → parse → Session — the
    // embedder's whole story, no mount vocabulary spelled
    let base = rut_testkit::Scratch::new("program-value-run");
    let dir = base.join("app");
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("rut.jsonc"), r#"{"name": "app"}"#).unwrap();
    std::fs::write(
        dir.join("src/mod.rut"),
        "entry fn go() -> i64 { return 42; }\n",
    )
    .unwrap();
    let bytes = pack_bin(&dir, &empty()).expect("pack the app");
    let compiled = Session::builder()
        .bundle(rut_driver::Bundle::parse(&bytes).expect("parse"))
        .build()
        .compile()
        .expect("the parsed program compiles");
    assert!(compiled.graph.diags.is_empty());
}
