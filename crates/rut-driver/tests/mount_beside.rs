//! A child mounts BESIDE its declaring file on every lane. A
//! single-file parent `src/m/a.rut` declaring `mod b;` mounts its
//! child at the parent FILE's directory — `src/m/b.rut` (or
//! `src/m/b/index.rut`) — never under a directory named after the
//! parent's mod path (`src/m/a/b/…`). The rule has one home,
//! `rut_compiler::ModuleEdges::child_dir`; each lane's lookup reads it.
//!
//! One pin per lane: the FS walk (green — the reference), the pack
//! gate, the hand-written source-zip read, and the directory packed to
//! a source zip and parsed back. The root is always `src/index.rut`, so
//! every record is `src/`-relative — the display law has no second
//! prefix arm.

mod common;
use common as rut_vm;
use common::{empty, pack_zip};

use std::path::Path;

fn scratch(tag: &str) -> rut_testkit::Scratch {
    rut_testkit::Scratch::new(&format!("mount-beside-{tag}"))
}

fn write(dir: &Path, rel: &str, text: &str) {
    let p = dir.join(rel);
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(p, text).unwrap();
}

const ROOT: &str =
    "import * as m from \"@/m\";\noffer function main() -> int32 { return m::a::b::bf(); }\n";
const CHILD: &str = "export function bf() -> int32 { return 1; }\n";

/// The plan's shape: the single-file parent `src/m/a.rut` declaring
/// `mod b;`. `dir_form` selects the directory-form child
/// `src/m/b/index.rut` over the single-file `src/m/b.rut`.
fn proj(tag: &str, dir_form: bool) -> rut_testkit::Scratch {
    let root = scratch(tag);
    let pkg = root.join("proj");
    write(&pkg, "rut.jsonc", "{ \"name\": \"proj\" }\n");
    write(&pkg, "src/index.rut", ROOT);
    write(&pkg, "src/m/index.rut", "export * as a from \"./a\";\n");
    write(&pkg, "src/m/a.rut", "export * as b from \"./b\";\n");
    write(
        &pkg,
        if dir_form {
            "src/m/b/index.rut"
        } else {
            "src/m/b.rut"
        },
        CHILD,
    );
    root
}

/// The child's root-relative record — the file beside `src/m/a.rut`.
fn record(dir_form: bool) -> &'static str {
    if dir_form {
        "m/b/index.rut"
    } else {
        "m/b.rut"
    }
}

/// The source zip's entries for the same shape, written by hand so the
/// zip lane is tested on its own (not through the pack gate).
fn zip_entries(dir_form: bool) -> Vec<(String, Vec<u8>)> {
    let mut entries = vec![
        (
            "rut.jsonc".to_string(),
            b"{ \"name\": \"proj\" }\n".to_vec(),
        ),
        ("src/index.rut".to_string(), ROOT.as_bytes().to_vec()),
        (
            "src/m/index.rut".to_string(),
            b"export * as a from \"./a\";\n".to_vec(),
        ),
        (
            "src/m/a.rut".to_string(),
            b"export * as b from \"./b\";\n".to_vec(),
        ),
    ];
    entries.push((
        format!("src/{}", record(dir_form)),
        CHILD.as_bytes().to_vec(),
    ));
    entries
}

fn run(program: rut_driver::Bundle) -> i32 {
    let c = rut_driver::Session::builder()
        .bundle(program)
        .build()
        .compile()
        .expect("compile the walk");
    assert!(
        common::GraphOutput::from_compiled(c.clone())
            .diags
            .is_empty(),
        "{:?}",
        common::GraphOutput::from_compiled(c.clone())
            .diags
            .iter()
            .map(|d| d.message.clone())
            .collect::<Vec<_>>()
    );
    let flat = common::GraphOutput::from_compiled(c.clone())
        .program
        .expect("linked program");
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(flat))
        .limits(rut_vm::interp::Limits {
            fuel: Some(2_000_000),
            heap_limit_bytes: Some(16 * 1024 * 1024),
        })
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm");
    vm.call::<_, i32>("main", ()).expect("run main")
}

/// The mounted tree's mod path → file records.
fn records(program: &rut_driver::Bundle) -> Vec<(String, String)> {
    let pkg = program
        .pkgs()
        .iter()
        .find(|p| p.name() == "proj")
        .expect("proj mounted");
    pkg.children()
        .iter()
        .map(|(k, m)| (k.clone(), m.module_path.clone()))
        .collect()
}

#[test]
fn the_file_lane_mounts_a_child_beside_a_single_file_parent() {
    for dir_form in [false, true] {
        let root = proj(if dir_form { "file-dir" } else { "file" }, dir_form);
        let program = common::load(&root.join("proj"), &empty()).expect("load the walk");
        let recs = records(&program);
        assert!(
            recs.contains(&(record(dir_form).to_string(), record(dir_form).to_string())),
            "{recs:?}"
        );
        assert_eq!(run(program), 1, "dir_form={dir_form}");
    }
}

#[test]
fn the_pack_lane_accepts_a_child_beside_a_single_file_parent() {
    for dir_form in [false, true] {
        let root = proj(if dir_form { "pack-dir" } else { "pack" }, dir_form);
        let zip =
            pack_zip(&root.join("proj"), &empty()).expect("the pack gate accepts a mounted child");
        let entries = rut_driver::bundle::read_srczip(&zip).expect("read the packed zip");
        let want = format!("src/{}", record(dir_form));
        assert!(
            entries.iter().any(|(n, _)| *n == want),
            "the packed zip carries {want}: {entries:?}"
        );
    }
}

#[test]
fn the_source_zip_lane_mounts_a_child_beside_a_single_file_parent() {
    for dir_form in [false, true] {
        let entries = zip_entries(dir_form);
        let bytes = rut_driver::bundle::write_srczip(&entries).expect("write the zip");
        let program = rut_driver::Bundle::parse(&bytes)
            .expect("the zip lane mounts the child beside its declaring file");
        let recs = records(&program);
        assert!(
            recs.contains(&(record(dir_form).to_string(), record(dir_form).to_string())),
            "{recs:?}"
        );
        assert_eq!(run(program), 1, "dir_form={dir_form}");
    }
}

#[test]
fn the_packed_zip_lane_mounts_a_child_beside_a_single_file_parent() {
    for dir_form in [false, true] {
        let root = proj(if dir_form { "packed-dir" } else { "packed" }, dir_form);
        let bytes = pack_zip(&root.join("proj"), &empty()).expect("pack the source zip");
        let program = rut_driver::Bundle::parse(&bytes).expect("load the source zip");
        let keys: Vec<String> = common::pkg_named(&program, "proj")
            .children()
            .into_keys()
            .collect();
        let mut want = vec![
            "m/a.rut".to_string(),
            "m/index.rut".to_string(),
            record(dir_form).to_string(),
        ];
        want.sort();
        assert_eq!(keys, want, "dir_form={dir_form}");
        assert_eq!(run(program), 1, "dir_form={dir_form}");
    }
}

#[test]
fn a_child_of_a_single_file_parent_mounts_on_every_lane() {
    for dir_form in [false, true] {
        let root = proj(if dir_form { "all-dir" } else { "all" }, dir_form);
        let pkg = root.join("proj");
        // 1. the disk walk
        assert_eq!(
            run(common::load(&pkg, &empty()).expect("disk lane")),
            1,
            "disk, dir_form={dir_form}"
        );
        // 2. the pack gate, then 3. the packed source zip
        let zip = pack_zip(&pkg, &empty()).expect("pack lane");
        assert_eq!(
            run(rut_driver::Bundle::parse(&zip).expect("source-zip lane")),
            1,
            "source zip, dir_form={dir_form}"
        );
    }
}
