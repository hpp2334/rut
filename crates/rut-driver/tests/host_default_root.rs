//! `src/mod.d.rut` as the host ROOT — lib-parity discovery (the
//! host-root amendment, phase 7): `src/mod.d.rut` in the package's
//! `src/` shell is the auto-discovered default root for a
//! `type = "host"` pkg, the twin of a body pkg's `src/mod.rut`. The
//! gates:
//!
//! - default-root discovery: no `entry.type`, a `mod.d.rut` root
//!   loads (flat and tree shapes), from the directory AND from a
//!   packed source zip;
//! - precedence: a spelled `entry.type` still wins when both sit in
//!   the shell (existing flat pkgs keep their `host.d.rut`-style
//!   roots byte-identically);
//! - neither present is the loud no-entry error naming BOTH doors;
//! - a `mod.rut` beside a host manifest is an inert unread file (the
//!   stray-body refusal is repealed) — a host pkg is pure surface,
//!   with or without a spelled entry;
//! - the source zip keeps the directory's surface key under `src/` —
//!   no canonical archive name exists (there is no compiled wire);
//! - the pack lane mirrors the discovery (it verifies the exact
//!   layout the reader mounts back) and refuses the both-missing dir.

mod common;

use std::collections::BTreeMap;
use std::path::Path;

use common::{empty, load_path, pack_zip, pkg_named};
use rut_core::types::{TY_BYTES, TY_I64, TY_OPAQUE, TY_STR};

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

fn scratch(tag: &str) -> rut_testkit::Scratch {
    rut_testkit::Scratch::new(&format!("host-default-root-{tag}"))
}

/// The demand-side rows of one loaded host pkg — `row name →
/// (params, ret)`, the names path-qualified under the pkg scope.
fn rows_of(
    pkg: &rut_driver::Pkg,
) -> BTreeMap<String, (Vec<rut_core::types::TypeId>, rut_core::types::TypeId)> {
    let program = rut_driver::Bundle::builder().pkg(pkg.clone()).build();
    program
        .host_pkg_ctx()
        .rows_of(pkg.name())
        .expect("a host body")
        .clone()
}

#[test]
fn the_default_root_is_discovered_without_an_entry_type() {
    // the lib-parity law: `src/mod.d.rut` in the shell is the root
    // surface — flat first
    let flat_base = scratch("flat");
    let dir = make_pkg(
        &flat_base,
        &[
            ("rut.jsonc", r#"{"name": "flat_host", "type": "host"}"#),
            ("src/mod.d.rut", "pub host fn ping() -> bool;\n"),
        ],
    );
    let loaded = load_path(&dir, &empty()).expect("loads");
    assert_eq!(loaded.pkg_name(), "flat_host");
    let flat_host = pkg_named(&loaded, "flat_host");
    assert!(flat_host.children().is_empty());
    let rows = rows_of(flat_host);
    let mut want = BTreeMap::new();
    want.insert("ping".to_string(), (vec![], rut_core::types::TY_BOOL));
    assert_eq!(rows, want, "the one flat row registers as flat_host::ping");

    // then the tree: the root declares children, the rows ride
    // path-qualified — indistinguishable from a spelled entry's mount
    let tree_base = scratch("tree");
    let dir = make_pkg(
        &tree_base,
        &[
            ("rut.jsonc", r#"{"name": "myhost", "type": "host"}"#),
            (
                "src/mod.d.rut",
                "pub mod net;\npub host fn legacy_ping() -> bool;\n",
            ),
            (
                "src/net/mod.d.rut",
                "pub host fn connect(url: str) -> opaque;\n",
            ),
        ],
    );
    let loaded = load_path(&dir, &empty()).expect("loads");
    let m = pkg_named(&loaded, "myhost");
    assert_eq!(m.children().keys().collect::<Vec<_>>(), vec!["net"]);
    let rows = rows_of(m);
    let mut want = BTreeMap::new();
    want.insert(
        "legacy_ping".to_string(),
        (vec![], rut_core::types::TY_BOOL),
    );
    want.insert("net::connect".to_string(), (vec![TY_STR], TY_OPAQUE));
    assert_eq!(rows, want, "the rows ride path-qualified: {rows:?}");
}

#[test]
fn a_spelled_entry_type_wins_over_the_default_root() {
    // both doors present: the spelled `entry.type` is the root — the
    // precedence law keeps every existing flat pkg (engine,
    // …) loading byte-identically
    let precedence_base = scratch("precedence");
    let dir = make_pkg(
        &precedence_base,
        &[
            (
                "rut.jsonc",
                r#"{"name": "duo", "type": "host", "entry": {"type": "./duo.d.rut"}}"#,
            ),
            ("src/duo.d.rut", "pub host fn spelled() -> bool;\n"),
            ("src/mod.d.rut", "pub host fn default_root() -> bool;\n"),
        ],
    );
    let loaded = load_path(&dir, &empty()).expect("loads");
    let rows = rows_of(pkg_named(&loaded, "duo"));
    let mut want = BTreeMap::new();
    want.insert("spelled".to_string(), (vec![], rut_core::types::TY_BOOL));
    assert_eq!(rows, want, "the spelled entry is the root: {rows:?}");
}

#[test]
fn neither_door_is_the_loud_no_entry_error() {
    // the both-missing refusal names BOTH spellings (the lib arm's
    // ambiguity refusal, d-flavored)
    let neither_base = scratch("neither");
    let dir = make_pkg(
        &neither_base,
        &[("rut.jsonc", r#"{"name": "h", "type": "host"}"#)],
    );
    let err = load_path(&dir, &empty()).unwrap_err().to_string();
    assert!(err.contains("host pkg with no entry"), "{err}");
    assert!(err.contains("mod.d.rut"), "{err}");

    // the pack lane mirrors the discovery and refuses the same dir —
    // the source pack walks the closure before staging
    let neither_pack_base = scratch("neither-pack");
    let dir = make_pkg(
        &neither_pack_base,
        &[("rut.jsonc", r#"{"name": "h", "type": "host"}"#)],
    );
    let err = pack_zip(&dir, &empty()).unwrap_err().to_string();
    assert!(err.contains("host pkg with no entry"), "{err}");
    assert!(err.contains("mod.d.rut"), "{err}");
}

#[test]
fn a_stray_body_beside_a_host_manifest_refuses_the_src_shell() {
    // the standing law through the pack lane: rut code rides only
    // under a `src/` shell — a `mod.rut` beside a host manifest is
    // clutter the loader would never read, and the pack refuses LOUDLY
    // (the spelled surface's tree is unaffected once the stray is gone)
    let body_base = scratch("body");
    let dir = make_pkg(
        &body_base,
        &[
            ("rut.jsonc", r#"{"name": "h", "type": "host"}"#),
            ("src/h.d.rut", "pub host fn ping() -> bool;\n"),
            ("src/mod.d.rut", "pub host fn root_row() -> bool;\n"),
            ("mod.rut", "entry fn main() {}\n"),
        ],
    );
    let err = load_path(&dir, &empty()).expect_err("the stray refuses the pack");
    assert!(
        err.to_string()
            .contains("rut code rides only under a `src/` shell"),
        "{err}"
    );
}

#[test]
fn the_default_root_packs_and_loads_back() {
    // flat: the source zip is the two-entry shape (manifest + the
    // surface file under `src/`) — no rows entry, no wire version
    let pack_flat_base = scratch("pack-flat");
    let dir = make_pkg(
        &pack_flat_base,
        &[
            ("rut.jsonc", r#"{"name": "flat_host", "type": "host"}"#),
            ("src/mod.d.rut", "pub host fn ping() -> bool;\n"),
        ],
    );
    let bytes = pack_zip(&dir, &empty()).expect("pack");
    let entries = rut_driver::bundle::read_srczip(&bytes).expect("read the zip");
    let names: Vec<&str> = entries.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(
        names,
        vec!["rut.jsonc", "src/mod.d.rut"],
        "the root rides its default key under src/"
    );
    assert_eq!(bytes, pack_zip(&dir, &empty()).unwrap(), "deterministic");
    let loaded = rut_driver::Bundle::parse(&bytes).expect("load");
    let rows = rows_of(pkg_named(&loaded, "flat_host"));
    let mut want = BTreeMap::new();
    want.insert("ping".to_string(), (vec![], rut_core::types::TY_BOOL));
    assert_eq!(rows, want, "the one flat row registers as flat_host::ping");

    // tree: the root surface and its declared child ride as the
    // directory's FILES under `src/` (file-form edges, the directory's
    // own bytes); the round trip re-lowers path-qualified from those
    // files.
    let pack_tree_base = scratch("pack-tree");
    let dir = make_pkg(
        &pack_tree_base,
        &[
            ("rut.jsonc", r#"{"name": "myhost", "type": "host"}"#),
            (
                "src/mod.d.rut",
                "pub mod net;\npub host fn legacy_ping() -> bool;\n",
            ),
            (
                "src/net/mod.d.rut",
                "pub host fn connect(url: str) -> i64;\n",
            ),
        ],
    );
    let bytes = pack_zip(&dir, &empty()).expect("pack");
    let entries = rut_driver::bundle::read_srczip(&bytes).expect("read the zip");
    let names: Vec<&str> = entries.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(
        names,
        vec!["rut.jsonc", "src/mod.d.rut", "src/net/mod.d.rut"],
        "the tree rides as source files: {names:?}"
    );
    // the root surface IS the directory's bytes — the edge stays a
    // file-form `mod` declaration, never an inline block
    let surface = entries
        .iter()
        .find(|(n, _)| n == "src/mod.d.rut")
        .map(|(_, b)| String::from_utf8_lossy(b).into_owned())
        .unwrap();
    assert_eq!(
        surface,
        "pub mod net;\npub host fn legacy_ping() -> bool;\n"
    );
    assert_eq!(bytes, pack_zip(&dir, &empty()).unwrap(), "deterministic");
    let loaded = rut_driver::Bundle::parse(&bytes).expect("load");
    let m = pkg_named(&loaded, "myhost");
    // the tree mounts from the source files
    assert_eq!(
        m.children().len(),
        1,
        "{:?}",
        m.children().keys().collect::<Vec<_>>()
    );
    let rows = rows_of(m);
    let mut want = BTreeMap::new();
    want.insert(
        "legacy_ping".to_string(),
        (vec![], rut_core::types::TY_BOOL),
    );
    want.insert("net::connect".to_string(), (vec![TY_STR], TY_I64));
    assert_eq!(rows, want, "the rows re-lower path-qualified: {rows:?}");
}

#[test]
fn a_host_source_zip_keeps_the_spelled_surface_key() {
    // A manifest spelling `entry.type` keeps the DIRECTORY key: the
    // source zip carries the surface file under `src/<spelled>`, and
    // the tree beside it. There is no canonical archive name (the
    // compiled wire is gone).
    let old_shape_base = scratch("old-shape");
    let dir = make_pkg(
        &old_shape_base,
        &[
            (
                "rut.jsonc",
                r#"{"name": "http_host", "type": "host", "entry": {"type": "./http_host.d.rut"}}"#,
            ),
            (
                "src/http_host.d.rut",
                "pub mod net;\npub host fn http_send(url: str) -> bytes;\n",
            ),
            (
                "src/net/mod.d.rut",
                "pub host fn http_status(r: opaque) -> i64;\n",
            ),
        ],
    );
    let bytes = pack_zip(&dir, &empty()).expect("pack");
    let entries = rut_driver::bundle::read_srczip(&bytes).expect("read the zip");
    let names: Vec<&str> = entries.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(
        names,
        vec!["rut.jsonc", "src/http_host.d.rut", "src/net/mod.d.rut"],
        "the spelled surface key and its tree ride as source files: {names:?}",
    );
    let loaded = rut_driver::Bundle::parse(&bytes).expect("load");
    let rows = rows_of(pkg_named(&loaded, "http_host"));
    let mut want = BTreeMap::new();
    want.insert("http_send".to_string(), (vec![TY_STR], TY_BYTES));
    want.insert("net::http_status".to_string(), (vec![TY_OPAQUE], TY_I64));
    assert_eq!(
        rows, want,
        "the source tree lowers (root row flat, child qualified)"
    );
}
