//! source-zip deps — the `.zip` transport end to end: the packer's
//! source lane embeds the whole closure under `deps/<name>@<fp16>/`,
//! the consumer's walk unpacks it once (content-addressed) and mounts
//! an ordinary directory package. The pin law and the pack-time tree
//! gates hold at every door. There is ONE artifact kind; no IR file
//! rides a source zip.

mod common;

use std::collections::BTreeMap;
use std::path::Path;

use common::{empty, load, load_packed, pack_zip, Table};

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
        "src/mod.rut",
        &format!(
            "pub fn answer() -> i64 {{ return {name}_answer(); }}\nfn {name}_answer() -> i64 {{ return 42; }}\n"
        ),
    );
}

/// A host pkg (a pure `.d.rut` surface) — the zip rides it without a
/// `src/mod.rut`.
fn host_pkg(dir: &Path, name: &str) {
    write(
        dir,
        "rut.jsonc",
        &format!(
            r#"{{ "name": "{name}", "type": "host", "entry": {{ "type": "./{name}.d.rut" }} }}"#
        ),
    );
    write(
        dir,
        &format!("src/{name}.d.rut"),
        "pub host fn ping(x: i32) -> i32;\n",
    );
}

fn run_entry<R: rut_vm::interp::Ret>(loaded: rut_driver::Bundle, entry: &str) -> R {
    let mut program = rut_driver::Bundle::builder();
    for p in loaded.pkgs().iter().cloned() {
        program = program.pkg(p);
    }
    let root = loaded.pkg_name().to_string();
    let g = rut_driver::Session::builder()
        .bundle(program.build())
        .entrypoint(&root)
        .build()
        .compile()
        .expect("compile the walk");
    assert!(
        g.graph.diags.is_empty(),
        "{:?}",
        g.graph
            .diags
            .iter()
            .map(|d| d.msg.clone())
            .collect::<Vec<_>>()
            .join("\n")
    );
    let flat = rut_core::link::flatten(g.graph.program.expect("linked program"));
    rut_vm::verify::verify(&flat).expect("verify");
    let limits = rut_vm::interp::Limits {
        fuel: Some(2_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
        interrupt_every: 1024,
    };
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(flat))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm");
    vm.call::<_, R>(entry, ()).expect("run")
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
        entries.iter().any(|(n, _)| n == "src/mod.rut"),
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
        "src/mod.rut",
        "use util::{answer};\nentry fn go() -> i64 { return answer(); }\n",
    );
    let zip_sha = rut_driver::EntryMeta::of("util", url, &zip)
        .sha256()
        .to_string();
    write(
        &app,
        "rut.lock",
        &format!(
            r#"{{ "format": "rutlock", "format_version": 1, "deps": [{{ "pkg": "util", "url": "{url}", "sha256": "{zip_sha}" }}] }}"#
        ),
    );
    let mut map = BTreeMap::new();
    map.insert(url.to_string(), zip.clone());
    let loaded = load(&app, &Table::from(map).depot()).expect("mount the zip dep");
    assert_eq!(loaded.pkg_name(), "app");
    let answer: i64 = run_entry(loaded, "go");
    assert_eq!(answer, 42);
}

#[test]
fn a_packed_zip_embeds_its_path_deps_and_the_consumer_sees_them() {
    let root = scratch("embed");
    // ink's shape: a lib over a host surface, the host a path dep
    let host = root.join("ink_host");
    host_pkg(&host, "ink_host");
    let ink = root.join("ink");
    write(
        &ink,
        "rut.jsonc",
        r#"{
  // ink — the lib over the host surface (a path dep, the dev shape)
  "name": "ink",
  "deps": {
    "ink_host": { "path": "../ink_host" }
  }
}"#,
    );
    write(
        &ink,
        "src/mod.rut",
        "pub fn tag() -> str { return \"ink\"; }\n",
    );
    let zip = pack_zip(&ink, &empty()).expect("pack");
    let entries = rut_driver::bundle::read_srczip(&zip).expect("read back");
    // the host dep rode under its identity dir, and the rewritten
    // manifest points inside
    assert!(
        entries
            .iter()
            .any(|(n, _)| n.starts_with("deps/ink_host@") && n.ends_with("/src/ink_host.d.rut")),
        "{:?}",
        entries.iter().map(|(n, _)| n).collect::<Vec<_>>()
    );
    let manifest = entries
        .iter()
        .find(|(n, _)| n == "rut.jsonc")
        .map(|(_, b)| String::from_utf8_lossy(b).into_owned())
        .unwrap();
    assert!(
        manifest.contains(r#""path": "deps/ink_host@"#),
        "the row points inside: {manifest}"
    );
    assert!(
        !manifest.contains("../ink_host") && !manifest.contains("\"url\""),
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
        "src/mod.rut",
        "use ink::{tag};\nentry fn go() -> str { return tag(); }\n",
    );
    let zip_sha = rut_driver::EntryMeta::of("ink", url, &zip)
        .sha256()
        .to_string();
    write(
        &app,
        "rut.lock",
        &format!(
            r#"{{ "format": "rutlock", "format_version": 1, "deps": [{{ "pkg": "ink", "url": "{url}", "sha256": "{zip_sha}" }}] }}"#
        ),
    );
    let mut map = BTreeMap::new();
    map.insert(url.to_string(), zip.clone());
    let loaded = load(&app, &Table::from(map).depot()).expect("mount");
    let tag: String = run_entry(loaded, "go");
    assert_eq!(tag, "ink");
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
        "src/mod.rut",
        "entry fn main() -> i64 { return 1; }\n",
    );
    write(
        &app,
        "rut.lock",
        &format!(
            r#"{{ "format": "rutlock", "format_version": 1, "deps": [{{ "pkg": "util", "url": "{url}", "sha256": "{stale}" }}] }}"#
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
    write(&util, "stray.rut", "fn stray() {}\n");
    let err = pack_zip(&util, &empty()).expect_err("gate A");
    assert!(
        err.to_string()
            .contains("rut code rides only under a `src/` shell"),
        "{err}"
    );
    std::fs::remove_file(util.join("stray.rut")).unwrap();
    // an undeclared module under src/ — nothing mounts it
    write(&util, "src/orphan.rut", "fn orphan() {}\n");
    let err = pack_zip(&util, &empty()).expect_err("gate B");
    assert!(
        err.to_string().contains("nothing declares this module"),
        "{err}"
    );
    std::fs::remove_file(util.join("src/orphan.rut")).unwrap();
    // clean again, the pack succeeds
    pack_zip(&util, &empty()).expect("clean tree packs");
}

#[test]
fn a_nested_custom_root_packs_its_declared_children() {
    // F54: a host root spelled `./app/mod.d.rut` records its children
    // relative to the ROOT FILE's directory (`tool/mod.d.rut`), while
    // the gate compares against the `src/`-relative path
    // (`app/tool/mod.d.rut`). The legal layout must pack.
    let root = scratch("nested-root");
    let hh = root.join("hh");
    write(
        &hh,
        "rut.jsonc",
        r#"{ "name": "hh", "type": "host", "entry": { "type": "./app/mod.d.rut" } }"#,
    );
    write(&hh, "src/app/mod.d.rut", "pub mod tool;\n");
    write(
        &hh,
        "src/app/tool/mod.d.rut",
        "pub host fn helper() -> i32;\n",
    );
    let zip = pack_zip(&hh, &empty()).expect("a nested custom root is a legal layout");
    let entries = rut_driver::bundle::read_srczip(&zip).expect("read back");
    assert!(
        entries.iter().any(|(n, _)| n == "src/app/tool/mod.d.rut"),
        "{:?}",
        entries.iter().map(|(n, _)| n).collect::<Vec<_>>()
    );
}

#[test]
fn a_lib_documentation_surface_never_declares_a_colliding_stray() {
    // F54, law 7: the prefix arm reads the MOUNT's own root — always
    // `src/mod.rut` for a lib pkg — never the manifest's documentation
    // surface. A lib's nested `entry.type` must not whitelist a stray
    // whose path collides with a real child's record under it.
    let root = scratch("lib-surface-stray");
    let lib = root.join("libsurf");
    write(
        &lib,
        "rut.jsonc",
        r#"{ "name": "libsurf", "type": "lib", "entry": { "type": "./app/out.d.rut" } }"#,
    );
    write(&lib, "src/mod.rut", "pub mod tool;\n");
    write(
        &lib,
        "src/tool/mod.rut",
        "pub fn tool() -> i64 { return 1; }\n",
    );
    write(
        &lib,
        "src/app/out.d.rut",
        "/// documented surface, no body yet.\n",
    );
    // the clean tree (the documentation surface + the real child)
    // packs — the surface file itself stays declared
    pack_zip(&lib, &empty()).expect("clean lib tree packs");
    // the colliding stray: the child record `tool/mod.rut` must NOT
    // gain the documentation surface's `app/` prefix
    write(&lib, "src/app/tool/mod.rut", "fn stray() {}\n");
    let err = pack_zip(&lib, &empty()).expect_err("a colliding stray refuses");
    assert!(
        err.to_string().contains("nothing declares this module"),
        "{err}"
    );
    // the control: a non-colliding stray refuses too
    std::fs::remove_file(lib.join("src/app/tool/mod.rut")).unwrap();
    write(&lib, "src/app/tool/modx.rut", "fn stray() {}\n");
    let err = pack_zip(&lib, &empty()).expect_err("a non-colliding stray refuses");
    assert!(
        err.to_string().contains("nothing declares this module"),
        "{err}"
    );
}
