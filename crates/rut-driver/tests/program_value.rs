//! The program value's compose door — the contract's journey shapes,
//! pinned through the doors embedders spell: [`BundleBuilder`]
//! (`module`/`manifest`/`pkg`/`build`), [`PkgBuilder`]
//! (`children`/`manifest`/`build`), and `Session::builder()`
//! (`bundle`/`host`/`entrypoint`/`build` → `compile`).

mod common;
use common::{empty, pack_zip};

use rut_driver::bundle::Spec;
use rut_driver::{BundleBuilder, Session};
use std::collections::BTreeMap;

const APP: &str =
    "import { twice } from \"util\";\n\noffer function go() -> i64 {\n    return twice(21);\n}\n";
const UTIL: &str = "export function twice(v: i64) -> i64 {\n    return v * 2;\n}\n";

#[test]
fn a_bare_module_composes_and_compiles() {
    // the bare single-module world: `BundleBuilder::module` is the
    // whole program, its name the root — the core prelude auto-rides
    let compiled = Session::builder()
        .bundle(
            BundleBuilder::module("app", "offer function go() -> i64 { return 6 * 7; }\n").build(),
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
    let program = BundleBuilder::module("app", APP)
        .manifest(rut_driver::Manifest::lib("app", &["util"]))
        .pkg(rut_driver::Pkg::builder("util", UTIL).build())
        .build();
    assert_eq!(program.root_spec().map(Spec::pkg), Some("app"));
    assert_eq!(program.pkgs().len(), 2, "the root, then the dep");
    assert_eq!(program.pkgs()[0].name(), "app");
    assert_eq!(program.pkgs()[0].src(), APP);
    assert_eq!(program.pkgs()[1].name(), "util");
    assert_eq!(program.pkgs()[1].src(), UTIL);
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
fn a_restamped_package_is_rooted_by_its_name() {
    // a structural manifest restamp moves the package's fingerprint;
    // the restamped package answers to its NEW key and its bare name
    let pkg = rut_driver::Pkg::builder("app", APP).build();
    let old_key = pkg.spec().to_string();
    let restamped = pkg.with_manifest(rut_driver::Manifest::lib("app", &["util"]));
    assert_ne!(restamped.spec().to_string(), old_key);
    let program = rut_driver::Bundle::builder()
        .pkg(restamped.clone())
        .root(restamped.name())
        .build();
    assert_eq!(program.root_spec(), Some(restamped.spec()));
    assert_eq!(program.manifest().name.as_deref(), Some("app"));
}

#[test]
#[should_panic(expected = "names no added pkg")]
fn a_stale_key_spelling_is_the_loud_panic() {
    // a key spelling names exactly that key; the old hash after a
    // restamp names no added package (root by NAME instead)
    let pkg = rut_driver::Pkg::builder("app", APP).build();
    let old_key = pkg.spec().to_string();
    let restamped = pkg.with_manifest(rut_driver::Manifest::lib("app", &["util"]));
    assert_ne!(restamped.spec().to_string(), old_key);
    let _ = rut_driver::Bundle::builder()
        .pkg(restamped)
        .root(old_key)
        .build();
}

#[test]
fn hand_built_path_descriptor_spellings_share_one_key() {
    // canonical riding set (A1): a path descriptor's spelling is build
    // metadata — the row key and every other descriptor still enter
    let manifest_with_path = |path: &str| {
        let mut m = rut_driver::Manifest::lib("app", &[]);
        m.deps.insert(
            "util".to_string(),
            BTreeMap::from([("path".to_string(), path.to_string())]),
        );
        m
    };
    let source_path = rut_driver::Pkg::builder("app", APP)
        .manifest(manifest_with_path("../util"))
        .build();
    let archive_path = rut_driver::Pkg::builder("app", APP)
        .manifest(manifest_with_path("deps/util@0000000000000000"))
        .build();
    assert_eq!(source_path.spec(), archive_path.spec());
}

#[test]
fn hand_built_child_records_name_the_same_child_file() {
    // canonical riding set (A1): a bare directory-form `index.rut` child
    // record rides at `src/<mod path>/index.rut`, the record the archive
    // and directory lanes carry
    let child = |key: &str, file: &str| {
        BTreeMap::from([(
            key.to_string(),
            rut_compiler::ModuleSource {
                text: "export function x() -> i64 { return 1; }\n".to_string(),
                module_path: file.to_string(),
            },
        )])
    };
    let qualified = rut_driver::Pkg::builder("app", APP)
        .children(child("store/index.rut", "store/index.rut"))
        .build();
    let keyed_alias = rut_driver::Pkg::builder("app", APP)
        .children(child("alias", "store/index.rut"))
        .build();
    assert_eq!(qualified.spec(), keyed_alias.spec());
}

#[test]
fn a_host_row_pkg_composes_and_answers_the_demand_side() {
    // a host row rides any pkg's source: the compose door takes the
    // text, the demand side derives the row from it
    let program =
        BundleBuilder::module("host", "export host function ping(x: i32) -> i32;\n").build();
    let plan = program.host_plan();
    let expected = plan.expected();
    assert_eq!(
        expected.len(),
        1,
        "the declared row rides the demand side: {expected:?}"
    );
    assert!(expected.contains_key(
        &plan
            .binding_id("host", "index.rut", "ping")
            .expect("host ping")
    ));
}

#[test]
fn a_parsed_bundle_answers_the_program_reads_and_the_demand_side() {
    // the source-zip origin: a directory packs, the bytes parse back —
    // the frozen value answers root/pkgs and the demand-side host rows
    // (the demand side's own snapshot, read off the program itself)
    let base = rut_testkit::Scratch::new("program-value");
    let dir = base.join("host");
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("rut.jsonc"), r#"{"name": "host"}"#).unwrap();
    std::fs::write(
        dir.join("src/index.rut"),
        "export host function ping(x: i32) -> i32;\n",
    )
    .unwrap();
    let bytes = pack_zip(&dir, &empty()).expect("pack the pkg");
    let program = rut_driver::Bundle::parse(&bytes).expect("the root parses");
    assert_eq!(program.root_spec().map(Spec::pkg), Some("host"));
    assert_eq!(program.pkgs().len(), 1);
    assert_eq!(program.pkgs()[0].name(), "host");
    assert_eq!(
        program.pkgs()[0].src(),
        "export host function ping(x: i32) -> i32;\n"
    );
    let plan = program.host_plan();
    let expected = plan.expected();
    assert_eq!(
        expected.len(),
        1,
        "exactly the exports' row rides the demand side: {expected:?}"
    );
    assert!(
        expected.contains_key(
            &plan
                .binding_id("host", "index.rut", "ping")
                .expect("host ping")
        ),
        "the row binds under its structured locator: {expected:?}"
    );
}

#[test]
fn the_run_chain_compiles_a_parsed_program() {
    // the source-zip origin through the run: pack → parse → Session —
    // the embedder's whole story, no mount vocabulary spelled
    let base = rut_testkit::Scratch::new("program-value-run");
    let dir = base.join("app");
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("rut.jsonc"), r#"{"name": "app"}"#).unwrap();
    std::fs::write(
        dir.join("src/index.rut"),
        "offer function go() -> i64 { return 42; }\n",
    )
    .unwrap();
    let bytes = pack_zip(&dir, &empty()).expect("pack the app");
    let compiled = Session::builder()
        .bundle(rut_driver::Bundle::parse(&bytes).expect("parse"))
        .build()
        .compile()
        .expect("the parsed program compiles");
    assert!(compiled.graph.diags.is_empty());
}
