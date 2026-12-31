//! The program value's compose door — the contract's journey shapes,
//! pinned through the doors embedders spell: [`BundleBuilder`]
//! (`module`/`manifest`/`pkg`/`build`), [`PkgBuilder`]
//! (`children`/`manifest`/`build`), and `Session::builder()`
//! (`bundle`/`host`/`entrypoint`/`build` → `compile`).

mod common;
use common::{empty, pack_zip};

use rut_driver::Spec;
use rut_driver::{Bundle, BundleBuilder, Session};
use std::collections::BTreeMap;

const APP: &str =
    "import { twice } from \"util\";\n\noffer function go() -> int64 {\n    return twice(21);\n}\n";
const UTIL: &str = "export function twice(v: int64) -> int64 {\n    return v * 2;\n}\n";

#[test]
fn a_bare_module_composes_and_compiles() {
    // the bare single-module world: `BundleBuilder::module` is the
    // whole program, its name the root — the core prelude auto-rides
    let compiled = Session::builder()
        .bundle(
            BundleBuilder::module("app", "offer function go() -> int64 { return 6 * 7; }\n")
                .build(),
        )
        .build()
        .compile()
        .expect("the bare world composes");
    assert!(
        common::GraphOutput::from_compiled(compiled.clone())
            .diags
            .is_empty(),
        "{:?}",
        compiled
            .diags()
            .iter()
            .map(|d| &d.message)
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
        common::GraphOutput::from_compiled(compiled.clone())
            .diags
            .is_empty(),
        "{:?}",
        compiled
            .diags()
            .iter()
            .map(|d| &d.message)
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
            rut_driver::DepDescriptor {
                path: Some(path.to_string()),
                ..Default::default()
            },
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
            rut_driver::bundle::ModuleText {
                text: "export function x() -> int64 { return 1; }\n".to_string(),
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
        BundleBuilder::module("host", "export host function ping(x: int32) -> int32;\n").build();
    let app = BundleBuilder::module(
        "app",
        "import { ping } from \"host\";\noffer function main() -> int32 { return ping(1); }\n",
    )
    .manifest(rut_driver::Manifest::lib("app", &["host"]))
    .build();
    let host_pkg = program.pkgs().first().expect("host pkg").clone();
    let mut program = Bundle::builder().root("app").pkg(host_pkg);
    for p in app.pkgs() {
        program = program.pkg(p.clone());
    }
    let compiled = Session::builder()
        .bundle(program.build())
        .build()
        .compile()
        .expect("the host world compiles");
    let rows = compiled.emitted().expect("emitted").host_demands.clone();
    assert_eq!(
        rows.len(),
        1,
        "the called row rides the demand side: {rows:?}"
    );
    assert_eq!(rows[0].leaf, "ping");
    assert_eq!(rows[0].module_path, "index.rut");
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
        "export host function ping(x: int32) -> int32;\n",
    )
    .unwrap();
    let bytes = pack_zip(&dir, &empty()).expect("pack the pkg");
    let program = rut_driver::Bundle::parse(&bytes).expect("the root parses");
    assert_eq!(program.root_spec().map(Spec::pkg), Some("host"));
    assert_eq!(program.pkgs().len(), 1);
    assert_eq!(program.pkgs()[0].name(), "host");
    assert_eq!(
        program.pkgs()[0].src(),
        "export host function ping(x: int32) -> int32;\n"
    );
    let app = BundleBuilder::module(
        "app",
        "import { ping } from \"host\";\noffer function main() -> int32 { return ping(1); }\n",
    )
    .manifest(rut_driver::Manifest::lib("app", &["host"]))
    .build();
    let host_pkg = program.pkgs()[0].clone();
    let mut world = Bundle::builder().root("app").pkg(host_pkg);
    for p in app.pkgs() {
        world = world.pkg(p.clone());
    }
    let compiled = Session::builder()
        .bundle(world.build())
        .build()
        .compile()
        .expect("the host world compiles");
    let rows = compiled.emitted().expect("emitted").host_demands.clone();
    assert_eq!(
        rows.len(),
        1,
        "exactly the called row rides the demand side: {rows:?}"
    );
    assert_eq!(rows[0].leaf, "ping");
    assert_eq!(rows[0].module_path, "index.rut");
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
        "offer function go() -> int64 { return 42; }\n",
    )
    .unwrap();
    let bytes = pack_zip(&dir, &empty()).expect("pack the app");
    let compiled = Session::builder()
        .bundle(rut_driver::Bundle::parse(&bytes).expect("parse"))
        .build()
        .compile()
        .expect("the parsed program compiles");
    assert!(common::GraphOutput::from_compiled(compiled.clone())
        .diags
        .is_empty());
}

// ---- PkgBuilder / BundleBuilder provider_files validation ------------

const PROVIDER_MANIFEST: &str = r#"{
  "name": "pkg",
  "host": {
    "providers": [
      { "kind": "web-wasm", "target": "wasm32-unknown-unknown",
        "artifact": "host/web-wasm/p.web.wasm", "abi": 1 }
    ]
  }
}"#;

fn provider_record(bytes: &[u8]) -> rut_driver::ProviderFileRecord {
    rut_driver::ProviderFileRecord {
        path: "host/web-wasm/p.web.wasm".to_string(),
        bytes: bytes.to_vec(),
    }
}

#[test]
fn pkg_builder_accepts_declared_provider_files_and_hashes_them() {
    let manifest = || rut_driver::parse_manifest(PROVIDER_MANIFEST).unwrap();
    let a = rut_driver::Pkg::builder("pkg", "export host function f();\n")
        .manifest(manifest())
        .provider_files(vec![provider_record(b"one")])
        .build();
    let b = rut_driver::Pkg::builder("pkg", "export host function f();\n")
        .manifest(manifest())
        .provider_files(vec![provider_record(b"two")])
        .build();
    assert_eq!(a.providers().len(), 1);
    assert_eq!(a.providers()[0].bytes, b"one");
    assert_ne!(a.spec(), b.spec(), "provider bytes enter the package Spec");
}

#[test]
#[should_panic(expected = "no provider file record supplies it")]
fn pkg_builder_refuses_a_missing_provider_file() {
    let manifest = rut_driver::parse_manifest(PROVIDER_MANIFEST).unwrap();
    let _ = rut_driver::Pkg::builder("pkg", "export host function f();\n")
        .manifest(manifest)
        .build();
}

#[test]
#[should_panic(expected = "is not declared in manifest host.providers")]
fn pkg_builder_refuses_an_undeclared_provider_file() {
    let manifest = rut_driver::parse_manifest(r#"{"name": "pkg"}"#).unwrap();
    let _ = rut_driver::Pkg::builder("pkg", "export host function f();\n")
        .manifest(manifest)
        .provider_files(vec![provider_record(b"one")])
        .build();
}

#[test]
#[should_panic(expected = "duplicate provider file record")]
fn pkg_builder_refuses_duplicate_provider_records() {
    let manifest = rut_driver::parse_manifest(PROVIDER_MANIFEST).unwrap();
    let _ = rut_driver::Pkg::builder("pkg", "export host function f();\n")
        .manifest(manifest)
        .provider_files(vec![provider_record(b"one"), provider_record(b"two")])
        .build();
}

fn provider_zip(bytes: &[u8]) -> rut_driver::Bundle {
    let zip = rut_driver::bundle::write_srczip(&[
        (
            "rut.jsonc".to_string(),
            PROVIDER_MANIFEST.as_bytes().to_vec(),
        ),
        (
            "src/index.rut".to_string(),
            b"export host function f();\n".to_vec(),
        ),
        ("host/web-wasm/p.web.wasm".to_string(), bytes.to_vec()),
    ])
    .expect("zip writes");
    rut_driver::Bundle::parse(&zip).expect("zip parses")
}

#[test]
fn bundle_builder_provider_files_replaces_validated_records() {
    let parsed = provider_zip(b"one");
    let pkg = parsed.pkgs()[0].clone();
    let old_spec = pkg.spec().clone();
    let bundle = rut_driver::Bundle::builder()
        .pkg(pkg)
        .provider_files("pkg", vec![provider_record(b"two")])
        .root("pkg")
        .build();
    let pkg = bundle.pkgs().first().expect("pkg");
    assert_eq!(pkg.providers()[0].bytes, b"two");
    assert_ne!(pkg.spec(), &old_spec);
}

#[test]
#[should_panic(expected = "no provider file record supplies it")]
fn bundle_builder_provider_files_validates_against_the_manifest() {
    let parsed = provider_zip(b"one");
    let pkg = parsed.pkgs()[0].clone();
    let _ = rut_driver::Bundle::builder()
        .pkg(pkg)
        .provider_files("pkg", vec![])
        .build();
}

#[test]
#[should_panic(expected = "is not an added pkg")]
fn bundle_builder_provider_files_names_an_absent_package() {
    let parsed = provider_zip(b"one");
    let pkg = parsed.pkgs()[0].clone();
    let _ = rut_driver::Bundle::builder()
        .pkg(pkg)
        .provider_files("absent", vec![provider_record(b"two")]);
}

#[test]
#[should_panic(expected = "not a canonical channel path")]
fn pkg_builder_refuses_a_hand_built_manifest_outside_its_channel() {
    let mut manifest = rut_driver::Manifest::lib("pkg", &[]);
    manifest.host.providers.push(rut_driver::ProviderDecl {
        kind: rut_driver::ProviderKind::Wasi,
        target: "wasm32-wasip3".to_string(),
        artifact: "host/web-wasm/p.web.wasm".to_string(),
        abi: 1,
        imports: Vec::new(),
    });
    let _ = rut_driver::Pkg::builder("pkg", "export host function f();\n")
        .manifest(manifest)
        .provider_files(vec![rut_driver::ProviderFileRecord {
            path: "host/web-wasm/p.web.wasm".to_string(),
            bytes: b"one".to_vec(),
        }])
        .build();
}

#[test]
fn session_bundle_offers_of_one_provider_pkg_are_idempotent() {
    let parsed = provider_zip(b"one");
    let pkg = parsed.pkgs()[0].clone();
    let first = rut_driver::Bundle::builder()
        .pkg(pkg.clone())
        .root("pkg")
        .build();
    let second = rut_driver::Bundle::builder().pkg(pkg).root("pkg").build();
    let compiled = Session::builder()
        .bundle(first)
        .bundle(second)
        .build()
        .compile()
        .expect("repeated bundle offers compose");
    assert!(compiled.diags().is_empty(), "{:?}", compiled.diags());
    assert_eq!(compiled.provider_targets().len(), 1);
}
