//! The source-zip mount laws — [`Bundle::parse`] over the real std
//! envelope (the committed fixture) and over hand-built archives — the
//! declaration driven mod tree with its vis records, the identity
//! verification on embedded groups, the `.rutbundle`-entry refusal, and
//! the loud child-spelling ambiguity.

use std::path::PathBuf;

use rut_ast::Vis;

use rut_driver::bundle::{write_srczip, Spec};

mod common;
use common::{dep_dir, empty, pack_zip};

fn entries_of(list: &[(&str, &str)]) -> Vec<(String, Vec<u8>)> {
    list.iter()
        .map(|(n, t)| (n.to_string(), t.as_bytes().to_vec()))
        .collect()
}

#[test]
fn source_zip_mounts_the_real_std_json() {
    // the live json tree packed fresh through the one packer — the
    // source zip carries json + its embedded strbuild closure
    let tree = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../rut/json"));
    let fs = rut_native::Disk::new();
    let depot = rut_native::MemDepot::new();
    let bytes = rut_driver::Packer::builder(&fs, &depot)
        .build()
        .pack(&tree.to_string_lossy())
        .expect("pack rut/json")
        .bytes()
        .to_vec();
    let program = rut_driver::Bundle::parse(&bytes).expect("the real zip mounts");
    assert_eq!(program.root_spec().map(Spec::pkg), Some("json"));
    let mut specs: Vec<&str> = program.pkgs().iter().map(|p| p.name()).collect();
    specs.sort_unstable();
    assert_eq!(
        specs,
        vec!["json", "strbuild"],
        "the embedded groups mount under their ROW keys — the per-row          binding law (the identity stays in the directory layout, the          fp verification keeps the anti-tamper law)"
    );
    let root = &program.pkgs()[0];
    assert_eq!(root.manifest().name.as_deref(), Some("json"));
    let dep = program
        .pkgs()
        .iter()
        .find(|p| p.name() == "strbuild")
        .expect("strbuild's group rides json's closure");
    // strbuild's own source declares the host rows — the demand-side
    // read derives them
    let rows = rut_driver::Bundle::builder()
        .pkg(dep.clone())
        .build()
        .expected_host_fns();
    assert!(
        !rows.is_empty(),
        "the source derives to host rows: {rows:?}"
    );
}

#[test]
fn source_zip_mounts_a_flat_lib() {
    let entries = entries_of(&[
        ("rut.jsonc", r#"{"name": "flat"}"#),
        ("src/mod.rut", "fn f() -> i64 {\n    7\n}\n"),
    ]);
    let zip = write_srczip(&entries).expect("zip writes");
    let program = rut_driver::Bundle::parse(&zip).expect("the flat lib mounts");
    assert_eq!(program.pkgs().len(), 1);
    assert_eq!(program.pkgs()[0].name(), "flat");
    assert!(program.pkgs()[0].children().is_empty());
}

#[test]
fn source_zip_mounts_children_by_declaration_with_vis() {
    let entries = entries_of(&[
        ("rut.jsonc", r#"{"name": "tree"}"#),
        (
            "src/mod.rut",
            "pub mod math;\nmod imp;\npub mod layout;\nfn f() -> i64 {\n    1\n}\n",
        ),
        ("src/math.rut", "fn g() -> i64 {\n    2\n}\n"),
        ("src/imp.rut", "fn h() -> i64 {\n    3\n}\n"),
        ("src/layout/mod.rut", "fn k() -> i64 {\n    4\n}\n"),
    ]);
    let zip = write_srczip(&entries).expect("zip writes");
    let program = rut_driver::Bundle::parse(&zip).expect("the tree mounts");
    let tree = &program.pkgs()[0];
    assert_eq!(tree.children().len(), 3);
    let math = tree.children().get("math").expect("the single-file child");
    assert_eq!(math.vis, Vis::Pub);
    assert_eq!(math.file, "math.rut");
    let imp = tree.children().get("imp").expect("the private child");
    assert_eq!(imp.vis, Vis::Self_);
    let layout = tree
        .children()
        .get("layout")
        .expect("the directory-form child");
    assert_eq!(layout.file, "layout/mod.rut");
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
            "src/mod.rut".to_string(),
            b"fn f() -> i64 {\n    1\n}\n".to_vec(),
        ),
        (
            "deps/x@0000000000000000/rut.jsonc".to_string(),
            br#"{"name": "x"}"#.to_vec(),
        ),
        (
            "deps/x@0000000000000000/src/mod.rut".to_string(),
            b"fn g() -> i64 {\n    2\n}\n".to_vec(),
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
        dep.join("src/mod.rut"),
        "pub fn answer() -> i64 { return 42; }\n",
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
        app.join("src/mod.rut"),
        "use util::{answer};\noffer fn go() -> i64 { return answer(); }\n",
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
fn source_zip_mounts_past_the_child_spelling_ambiguity() {
    // both child spellings in a SEALED zip: the wire lane keeps no
    // ledger (the row's home is the pack doors' — the policy law), so
    // the mount takes neither spelling and the zip still loads; the
    // compile's use-site miss is the loud half
    let entries = entries_of(&[
        ("rut.jsonc", r#"{"name": "amb"}"#),
        ("src/mod.rut", "mod m;\nfn f() -> i64 {\n    1\n}\n"),
        ("src/m/mod.rut", "fn g() -> i64 {\n    2\n}\n"),
        ("src/m.rut", "fn h() -> i64 {\n    3\n}\n"),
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
