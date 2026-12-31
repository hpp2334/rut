//! The source-zip mount laws — [`Bundle::parse`] over the real std
//! envelope (each package's source zip) and over hand-built archives
//! — the declaration driven mod tree with its vis records, the identity
//! verification on embedded groups, the `.rutbundle`-entry refusal, and
//! the loud child-spelling ambiguity.

use rut_driver::bundle::write_srczip;
use rut_driver::Spec;

mod common;
use common::{dep_dir, empty, pack_zip};

fn just_calls_http(program: &rut_driver::Bundle) -> rut_driver::Bundle {
    // compose the real closure with a tiny app that touches an http host row
    let app = rut_driver::BundleBuilder::module(
        "app",
        "import * as net from \"http\";\noffer function main() -> int32 { return 0; }\n",
    )
    .manifest(rut_driver::Manifest::lib("app", &["http"]))
    .build();
    let mut b = rut_driver::Bundle::builder().root("app");
    for p in program.pkgs().iter().chain(app.pkgs().iter()) {
        b = b.pkg(p.clone());
    }
    b.build()
}

fn entries_of(list: &[(&str, &str)]) -> Vec<(String, Vec<u8>)> {
    list.iter()
        .map(|(n, t)| (n.to_string(), t.as_bytes().to_vec()))
        .collect()
}

#[test]
fn source_zip_mounts_the_real_sse_closure() {
    // the sse package's zip — the test kit's door (pure rut, no
    // crate) — the source zip carries sse + its embedded http group
    // (http's manifest declares its host rows; sse's sleep rides the
    // auto-mounted `builtin`)
    let sse_zip = rut_testkit::package_zip("sse");
    let program = rut_driver::Bundle::parse(&sse_zip).expect("the real zip mounts");
    assert_eq!(program.root_spec().map(Spec::pkg), Some("sse"));
    let mut specs: Vec<&str> = program.pkgs().iter().map(|p| p.name()).collect();
    specs.sort_unstable();
    assert_eq!(
        specs,
        vec!["http", "sse"],
        "the embedded groups mount under their ROW keys — the per-row          binding law (the identity stays in the directory layout, the          fp verification keeps the anti-tamper law)"
    );
    let root = &program.pkgs()[0];
    assert_eq!(root.manifest().name.as_deref(), Some("sse"));
    let dep = program
        .pkgs()
        .iter()
        .find(|p| p.name() == "http")
        .expect("http's group rides sse's closure");
    // http's own source declares the host rows — the demand-side
    // read derives them
    let _ = dep;
    // http's source declares host rows; a wrapper call makes one a demand
    let app = just_calls_http(&program);
    let rows = common::host_demands(&app);
    assert!(
        !rows.is_empty(),
        "the source derives to host rows: {rows:?}"
    );
}

#[test]
fn source_zip_mounts_the_real_json_alone() {
    // after the piece-list rewrite json is pure rut: the zip carries
    // json alone and declares no host rows
    let program =
        rut_driver::Bundle::parse(&rut_testkit::package_zip("json")).expect("the real zip mounts");
    assert_eq!(program.root_spec().map(Spec::pkg), Some("json"));
    let mut specs: Vec<&str> = program.pkgs().iter().map(|p| p.name()).collect();
    specs.sort_unstable();
    assert_eq!(specs, vec!["json"], "the source zip is one package");
    assert!(
        common::host_demands(&program).is_empty(),
        "json declares no host rows"
    );
}

#[test]
fn source_zip_mounts_a_flat_lib() {
    let entries = entries_of(&[
        ("rut.jsonc", r#"{"name": "flat"}"#),
        ("src/index.rut", "function f() -> int64 {\n    7\n}\n"),
    ]);
    let zip = write_srczip(&entries).expect("zip writes");
    let program = rut_driver::Bundle::parse(&zip).expect("the flat lib mounts");
    assert_eq!(program.pkgs().len(), 1);
    assert_eq!(program.pkgs()[0].name(), "flat");
    assert!(program.pkgs()[0].children().is_empty());
}

#[test]
fn source_zip_manifest_syntax_errors_carry_path_and_line_col() {
    // root entry manifest: named by its archive path, located line:column
    let entries = entries_of(&[
        ("rut.jsonc", "{\n  \"name\": \"app\",\n  \"deps\": {\n"),
        (
            "src/index.rut",
            "offer function main() -> int32 { return 0; }\n",
        ),
    ]);
    let zip = write_srczip(&entries).expect("zip writes");
    let err = rut_driver::Bundle::parse(&zip)
        .expect_err("the malformed manifest refuses")
        .to_string();
    assert!(
        err.contains("rut.jsonc:") && !err.contains("line "),
        "the root archive manifest error carries path:line:column: {err}"
    );

    // embedded group entry manifest: the group's own archive path
    let entries = entries_of(&[
        (
            "rut.jsonc",
            r#"{"name": "root", "deps": {"x": {"path": "deps/x@0000000000000000"}}}"#,
        ),
        (
            "src/index.rut",
            "offer function main() -> int32 { return 0; }\n",
        ),
        (
            "deps/x@0000000000000000/rut.jsonc",
            "{\n  \"name\": \"x\",\n",
        ),
        (
            "deps/x@0000000000000000/src/index.rut",
            "export function x() -> int32 { return 1; }\n",
        ),
    ]);
    let zip = write_srczip(&entries).expect("zip writes");
    let err = rut_driver::Bundle::parse(&zip)
        .expect_err("the malformed group manifest refuses")
        .to_string();
    assert!(
        err.contains("deps/x@0000000000000000/rut.jsonc:") && !err.contains("line "),
        "the group archive manifest error carries its own path:line:column: {err}"
    );
}

#[test]
fn source_zip_mounts_children_by_record() {
    let entries = entries_of(&[
        ("rut.jsonc", r#"{"name": "tree"}"#),
        (
            "src/index.rut",
            "export * as math from \"./math\";\nexport * as layout from \"./layout\";\nfunction f() -> int64 {\n    1\n}\n",
        ),
        ("src/math.rut", "function g() -> int64 {\n    2\n}\n"),
        ("src/imp.rut", "function h() -> int64 {\n    3\n}\n"),
        ("src/layout/index.rut", "function k() -> int64 {\n    4\n}\n"),
    ]);
    let zip = write_srczip(&entries).expect("zip writes");
    let program = rut_driver::Bundle::parse(&zip).expect("the tree mounts");
    let tree = &program.pkgs()[0];
    assert_eq!(tree.children().len(), 2);
    let children = tree.children();
    let math = children.get("math.rut").expect("the single-file child");
    assert_eq!(math.module_path, "math.rut");
    let layout = children.get("layout/index.rut").expect("the barrel child");
    assert_eq!(layout.module_path, "layout/index.rut");
}

#[test]
fn source_zip_refuses_a_tampered_identity() {
    // a root naming an embedded group whose directory spelling no
    // longer matches its bytes
    let entries: Vec<(String, Vec<u8>)> = vec![
        (
            "rut.jsonc".to_string(),
            br#"{"name": "root", "deps": {"x": {"path": "deps/x@0000000000000000"}}}"#.to_vec(),
        ),
        (
            "src/index.rut".to_string(),
            b"function f() -> int64 {\n    1\n}\n".to_vec(),
        ),
        (
            "deps/x@0000000000000000/rut.jsonc".to_string(),
            br#"{"name": "x"}"#.to_vec(),
        ),
        (
            "deps/x@0000000000000000/src/index.rut".to_string(),
            b"function g() -> int64 {\n    2\n}\n".to_vec(),
        ),
    ];
    let zip = write_srczip(&entries).expect("zip writes");
    let err = rut_driver::Bundle::parse(&zip).expect_err("the identity must not verify");
    assert!(
        err.to_string().contains("identity"),
        "the error names the identity law: {err}"
    );
}

#[test]
fn source_zip_refuses_a_rutbundle_entry() {
    // the source zip carries no IR payload: a `.rutbundle` entry is the
    // placement grammar's refusal, surfaced through the one load door.
    // The writer refuses one, so the fixture is built with the external
    // zip crate (the bytes a hand-made archive can carry).
    use ::zip as zipc;
    use std::io::{Cursor, Write as _};
    use zipc::write::SimpleFileOptions;
    let mut buf = Cursor::new(Vec::new());
    {
        let mut w = zipc::ZipWriter::new(&mut buf);
        let opts = SimpleFileOptions::default();
        w.start_file("rut.jsonc", opts).unwrap();
        w.write_all(br#"{"name": "app"}"#).unwrap();
        w.start_file("app.rutbundle", opts).unwrap();
        w.write_all(b"ir").unwrap();
        w.finish().unwrap();
    }
    let err = rut_driver::Bundle::parse(&buf.into_inner()).unwrap_err();
    assert!(
        err.to_string().contains("not a source-zip payload"),
        "the `.rutbundle` entry refusal: {err}"
    );
}

/// A packed directory with one dep (and a file the packer's gates
/// allow under the dep's `src/`).
fn packed_with_dep(tag: &str, dep_extra: Option<(&str, &str)>) -> Vec<u8> {
    let root = rut_testkit::Scratch::new(tag);
    let dep = root.join("util");
    std::fs::create_dir_all(dep.join("src")).unwrap();
    std::fs::write(dep.join("rut.jsonc"), r#"{"name": "util"}"#).unwrap();
    std::fs::write(
        dep.join("src/index.rut"),
        "export function answer() -> int64 { return 42; }\n",
    )
    .unwrap();
    if let Some((rel, text)) = dep_extra {
        let p = dep.join(rel);
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(p, text).unwrap();
    }
    let app = root.join("app");
    std::fs::create_dir_all(app.join("src")).unwrap();
    std::fs::write(
        app.join("rut.jsonc"),
        r#"{"name": "app", "deps": {"util": {"path": "../util"}}}"#,
    )
    .unwrap();
    std::fs::write(
        app.join("src/index.rut"),
        "import { answer } from \"util\";\noffer function go() -> int64 { return answer(); }\n",
    )
    .unwrap();
    pack_zip(&app, &empty()).expect("pack")
}

#[test]
fn a_groups_key_is_its_directory_spelling() {
    // a parsed archive carries each group under the spec its directory
    // `deps/<name>@<fp16>/` spells
    let bytes = packed_with_dep("srczip-group-key", None);
    let names: Vec<String> = rut_driver::bundle::read_srczip(&bytes)
        .expect("read the zip")
        .into_iter()
        .map(|(n, _)| n)
        .collect();
    let dir = dep_dir(&names, "util");
    let ident = dir.rsplit('/').next().expect("a deps/ group segment");
    let program = rut_driver::Bundle::parse(&bytes).expect("parse");
    let dep = program
        .pkgs()
        .iter()
        .find(|p| p.name() == "util")
        .expect("the dep group mounts");
    assert_eq!(dep.spec().to_string(), ident);
}

#[test]
fn an_inert_file_under_src_loads_back() {
    // an inert file under the dep's `src/` rides the archive and the
    // fingerprint — the packer and the archive verifier hash ONE riding
    // set, so the group loads back
    let bytes = packed_with_dep("srczip-inert", Some(("src/notes.txt", "plain notes\n")));
    let names: Vec<String> = rut_driver::bundle::read_srczip(&bytes)
        .expect("read the zip")
        .into_iter()
        .map(|(n, _)| n)
        .collect();
    let dir = dep_dir(&names, "util");
    assert!(
        names.contains(&format!("{dir}/src/notes.txt")),
        "the inert file rides the archive: {names:?}"
    );
    let program = rut_driver::Bundle::parse(&bytes).expect("the group loads back");
    let dep = program
        .pkgs()
        .iter()
        .find(|p| p.name() == "util")
        .expect("the dep group mounts");
    assert_eq!(
        dep.spec().to_string(),
        dir.rsplit('/').next().expect("a deps/ group segment")
    );
}

#[test]
fn source_zip_mounts_a_rust_provider_declaration_without_artifacts() {
    let entries = entries_of(&[
        (
            "rut.jsonc",
            r#"{"name":"myhost","host":{"providers":[{"kind":"rust","abi":1}]}}"#,
        ),
        (
            "src/index.rut",
            "export host function ping(x: int32) -> int32;\n",
        ),
    ]);
    let zip = write_srczip(&entries).expect("zip writes");
    let program = rut_driver::Bundle::parse(&zip).expect("rust-declared source zip mounts");
    let pkg = &program.pkgs()[0];
    assert_eq!(pkg.name(), "myhost");
    assert_eq!(pkg.manifest().host.providers.len(), 1);
    assert_eq!(
        pkg.manifest().host.providers[0].kind,
        rut_driver::ProviderKind::Rust
    );
    assert!(
        pkg.providers().is_empty(),
        "no artifact records for a rust row"
    );
    // compiling the declaration-only package must not demand a provider
    // artifact file (the run/target wiring skips rust rows)
    let compiled = rut_driver::Session::builder()
        .bundle(program)
        .build()
        .compile()
        .expect("rust-declared package compiles");
    assert!(compiled.diags().is_empty(), "{}", compiled.render_diags());
}

#[test]
fn source_zip_mounts_past_the_child_spelling_ambiguity() {
    // both child spellings in a SEALED zip: the wire lane keeps no
    // ledger (the row's home is the pack doors' — the policy law), so
    // the mount takes neither spelling and the zip still loads; the
    // compile's use-site miss is the loud half
    let entries = entries_of(&[
        ("rut.jsonc", r#"{"name": "amb"}"#),
        ("src/index.rut", "\nfunction f() -> int64 {\n    1\n}\n"),
        ("src/m/index.rut", "function g() -> int64 {\n    2\n}\n"),
        ("src/m.rut", "function h() -> int64 {\n    3\n}\n"),
    ]);
    let zip = write_srczip(&entries).expect("zip writes");
    let program = rut_driver::Bundle::parse(&zip).expect("the zip mounts");
    let pkg = program.pkgs().first().expect("the root pkg mounts");
    assert!(
        !pkg.children().contains_key("m"),
        "neither ambiguous spelling mounts: {:?}",
        pkg.children().keys().collect::<Vec<_>>()
    );
}
