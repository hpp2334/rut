//! source-zip deps — the `.zip` transport end to end: the packer's
//! source lane embeds the whole closure under `deps/<name>@<fp16>/`,
//! the consumer's walk unpacks it once (content-addressed) and mounts
//! an ordinary directory package. The pin law and the pack-time tree
//! gates hold at every door. There is ONE artifact kind; no IR file
//! rides a source zip.

mod common;
use common as rut_vm;
use std::collections::BTreeMap;
use std::path::Path;

use common::{empty, load, load_packed, pack_zip, Table};
use rut_driver::Spec;
use rut_host::RutStringHandle;

// ------------------------------------------------------------------
// the fixture world

fn scratch(tag: &str) -> rut_testkit::Scratch {
    rut_testkit::Scratch::new(&format!("zip-deps-{tag}"))
}

fn write(dir: &Path, rel: &str, text: &str) {
    let p = dir.join(rel);
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(p, text).unwrap();
}

/// A lib pkg over the auto core: one pub fn the consumer calls.
fn lib_pkg(dir: &Path, name: &str) {
    write(dir, "rut.jsonc", &format!(r#"{{ "name": "{name}" }}"#));
    write(
        dir,
        "src/index.rut",
        &format!(
            "export function answer() -> int64 {{ return {name}_answer(); }}\nfunction {name}_answer() -> int64 {{ return 42; }}\n"
        ),
    );
}

/// A pkg whose own module declares host rows — an ordinary package,
/// the zip rides it exactly like any source tree.
fn host_row_pkg(dir: &Path, name: &str) {
    write(dir, "rut.jsonc", &format!(r#"{{ "name": "{name}" }}"#));
    write(
        dir,
        "src/index.rut",
        "export host function ping(x: int32) -> int32;\n",
    );
}

fn run_offer<R: rut_vm::interp::Ret>(loaded: rut_driver::Bundle, offer: &str) -> R {
    let mut program = rut_driver::Bundle::builder()
        .root(loaded.root_spec().expect("a parsed archive names its root"));
    for p in loaded.pkgs().iter().cloned() {
        program = program.pkg(p);
    }
    let g = rut_driver::Session::builder()
        .bundle(program.build())
        .build()
        .compile()
        .expect("compile the walk");
    assert!(
        common::GraphOutput::from_compiled(g.clone())
            .diags
            .is_empty(),
        "{:?}",
        common::GraphOutput::from_compiled(g.clone())
            .diags
            .iter()
            .map(|d| d.message.clone())
            .collect::<Vec<_>>()
            .join("\n")
    );
    let flat = common::GraphOutput::from_compiled(g.clone())
        .program
        .expect("linked program");
    let limits = rut_vm::interp::Limits {
        fuel: Some(2_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
    };
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(flat))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm");
    vm.call::<_, R>(offer, ()).expect("run")
}

// ------------------------------------------------------------------
// the lanes

#[test]
fn a_source_zip_dep_packs_mounts_and_runs() {
    let root = scratch("e2e");
    // the dep, packed as a source zip
    let util = root.join("util");
    lib_pkg(&util, "util");
    let zip = pack_zip(&util, &empty()).expect("pack the dep as a zip");
    // the zip's shape: the manifest + src/ + the closure under deps/
    let entries = rut_driver::bundle::read_srczip(&zip).expect("read back");
    assert!(
        entries.iter().any(|(n, _)| n == "src/index.rut"),
        "{:?}",
        entries.iter().map(|(n, _)| n).collect::<Vec<_>>()
    );
    // the consumer: the zip by url, pinned, loaded from the fetched map
    let app = root.join("app");
    let url = "https://cdn.example/std-v19/dist/std/util.zip";
    write(
        &app,
        "rut.jsonc",
        r#"{
  "name": "app",
  "deps": {
    "util": { "url": "https://cdn.example/std-v19/dist/std/util.zip" }
  }
}"#,
    );
    write(
        &app,
        "src/index.rut",
        "import { answer } from \"util\";\noffer function go() -> int64 { return answer(); }\n",
    );
    let zip_sha = rut_driver::EntryMeta::of("util", url, &zip)
        .sha256()
        .to_string();
    write(
        &app,
        "rut.lock",
        &format!(
            r#"{{ "format": "rutlock", "format_version": 2, "deps": [{{ "pkg": "util", "url": "{url}", "sha256": "{zip_sha}" }}] }}"#
        ),
    );
    let mut map = BTreeMap::new();
    map.insert(url.to_string(), zip.clone());
    let loaded = load(&app, &Table::from(map).depot()).expect("mount the zip dep");
    assert_eq!(loaded.root_spec().map(Spec::pkg), Some("app"));
    let answer: i64 = run_offer(loaded, "go");
    assert_eq!(answer, 42);
}

#[test]
fn a_packed_zip_embeds_its_path_deps_and_the_consumer_sees_them() {
    let root = scratch("embed");
    // ink's shape: a lib over a row-carrying dep, the dep a path row
    let rows = root.join("rows");
    host_row_pkg(&rows, "rows");
    let ink = root.join("ink");
    write(
        &ink,
        "rut.jsonc",
        r#"{
  // ink — the lib over its dep (a path row, the dev shape)
  "name": "ink",
  "deps": {
    "rows": { "path": "../rows" }
  }
}"#,
    );
    write(
        &ink,
        "src/index.rut",
        "export function tag() -> string { return \"ink\"; }\n",
    );
    let zip = pack_zip(&ink, &empty()).expect("pack");
    let entries = rut_driver::bundle::read_srczip(&zip).expect("read back");
    // the dep rode under its identity dir, and the rewritten
    // manifest points inside
    assert!(
        entries
            .iter()
            .any(|(n, _)| n.starts_with("deps/rows@") && n.ends_with("/src/index.rut")),
        "{:?}",
        entries.iter().map(|(n, _)| n).collect::<Vec<_>>()
    );
    let manifest = entries
        .iter()
        .find(|(n, _)| n == "rut.jsonc")
        .map(|(_, b)| String::from_utf8_lossy(b).into_owned())
        .unwrap();
    assert!(
        manifest.contains(r#""path": "deps/rows@"#),
        "the row points inside: {manifest}"
    );
    assert!(
        !manifest.contains("../rows") && !manifest.contains("\"url\""),
        "the external path and the url rows drop: {manifest}"
    );
    // the consumer runs it (the embedded host surface mounts through
    // the identity dir)
    let app = root.join("app");
    let url = "https://cdn.example/std-v19/dist/std/ink.zip";
    write(
        &app,
        "rut.jsonc",
        &format!(r#"{{ "name": "app", "deps": {{ "ink": {{ "url": "{url}" }} }} }}"#),
    );
    write(
        &app,
        "src/index.rut",
        "import { tag } from \"ink\";\noffer function go() -> string { return tag(); }\n",
    );
    let zip_sha = rut_driver::EntryMeta::of("ink", url, &zip)
        .sha256()
        .to_string();
    write(
        &app,
        "rut.lock",
        &format!(
            r#"{{ "format": "rutlock", "format_version": 2, "deps": [{{ "pkg": "ink", "url": "{url}", "sha256": "{zip_sha}" }}] }}"#
        ),
    );
    let mut map = BTreeMap::new();
    map.insert(url.to_string(), zip.clone());
    let loaded = load(&app, &Table::from(map).depot()).expect("mount");
    let tag: RutStringHandle = run_offer(loaded, "go");
    assert_eq!(tag.as_str(), "ink");
}

#[test]
fn the_same_zip_packs_byte_identically() {
    let root = scratch("det");
    let util = root.join("util");
    lib_pkg(&util, "util");
    let a = pack_zip(&util, &empty()).expect("pack");
    let b = pack_zip(&util, &empty()).expect("pack again");
    assert_eq!(a, b, "same input ⇒ byte-identical zip");
}

#[test]
fn a_stale_pin_misses_at_the_depot_door() {
    // the pin is law at the DEPOT: the fixture world primes the TRUE
    // sha (the bytes' hash); a stale lock pin names no held entry —
    // the source lane RECORDS the miss (the partial program loads; the
    // unbound use is the compile's NoModule signal — the depot's
    // vouching read is the pin gate)
    let root = scratch("pin");
    let util = root.join("util");
    lib_pkg(&util, "util");
    let zip = pack_zip(&util, &empty()).expect("pack");
    let app = root.join("app");
    let url = "https://cdn.example/dist/util.zip";
    let stale = "2f6e6a20c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e";
    write(
        &app,
        "rut.jsonc",
        &format!(r#"{{ "name": "app", "deps": {{ "util": {{ "url": "{url}" }} }} }}"#),
    );
    write(
        &app,
        "src/index.rut",
        "offer function main() -> int64 { return 1; }\n",
    );
    write(
        &app,
        "rut.lock",
        &format!(
            r#"{{ "format": "rutlock", "format_version": 2, "deps": [{{ "pkg": "util", "url": "{url}", "sha256": "{stale}" }}] }}"#
        ),
    );
    let mut map = BTreeMap::new();
    map.insert(url.to_string(), zip);
    let (_, missing) = load_packed(&app, &Table::from(map).depot())
        .expect("a stale pin names no held entry — recorded, the program loads partial");
    assert_eq!(missing.len(), 1, "{missing:?}");
    assert_eq!(missing[0].name(), "util");
    assert!(
        matches!(missing[0].why(), rut_driver::MissWhy::NoStore),
        "{:?}",
        missing[0].why()
    );
}

#[test]
fn the_pack_tree_gates_refuse_stray_and_undeclared_rut_code() {
    let root = scratch("gates");
    let util = root.join("util");
    lib_pkg(&util, "util");
    // a stray `.rut` beside the manifest — outside the src shell
    write(&util, "stray.rut", "function stray() {}\n");
    let err = pack_zip(&util, &empty()).expect_err("gate A");
    assert!(
        err.to_string()
            .contains("rut code rides only under a `src/` shell"),
        "{err}"
    );
    std::fs::remove_file(util.join("stray.rut")).unwrap();
    // an undeclared module under src/ — nothing mounts it
    write(&util, "src/orphan.rut", "function orphan() {}\n");
    let err = pack_zip(&util, &empty()).expect_err("gate B");
    assert!(
        err.to_string().contains("nothing imports this module"),
        "{err}"
    );
    std::fs::remove_file(util.join("src/orphan.rut")).unwrap();
    // clean again, the pack succeeds
    pack_zip(&util, &empty()).expect("clean tree packs");
}

#[test]
fn an_undeclared_nested_stray_refuses() {
    // gate B is the ONE `src/` rule: the root file and the mounted
    // children's records — nothing else under `src/` rides, whatever
    // its nesting or its name
    let root = scratch("nested-stray");
    let lib = root.join("libsurf");
    write(&lib, "rut.jsonc", r#"{ "name": "libsurf" }"#);
    write(&lib, "src/index.rut", "export * as tool from \"./tool\";\n");
    write(
        &lib,
        "src/tool/index.rut",
        "export function tool() -> int64 { return 1; }\n",
    );
    // the clean tree packs
    pack_zip(&lib, &empty()).expect("clean tree packs");
    // an undeclared stray — nested or flat — refuses, naming the file
    write(&lib, "src/app/tool/index.rut", "function stray() {}\n");
    let err = pack_zip(&lib, &empty()).expect_err("a stray refuses");
    assert!(
        err.to_string().contains("nothing imports this module"),
        "{err}"
    );
    // the control: a non-nested stray refuses too
    std::fs::remove_file(lib.join("src/app/tool/index.rut")).unwrap();
    std::fs::remove_dir(lib.join("src/app/tool")).unwrap();
    std::fs::remove_dir(lib.join("src/app")).unwrap();
    write(&lib, "src/modx.rut", "function stray() {}\n");
    let err = pack_zip(&lib, &empty()).expect_err("a non-nested stray refuses");
    assert!(
        err.to_string().contains("nothing imports this module"),
        "{err}"
    );
}
