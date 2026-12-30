//! The closure walk's direct law — cycle refusal and diamond dedupe.

mod common;

use std::path::Path;

use common::{scratch, write};
use rut_cli::logic::deps::walk::{walk, UrlRows};

/// A collecting visitor — the walk's observable output.
struct Specs(Vec<(String, String)>);

impl UrlRows for Specs {
    fn url_row(&mut self, spec: &str, url: &str) -> Result<(), String> {
        self.0.push((spec.to_string(), url.to_string()));
        Ok(())
    }
}

fn specs(root: &Path) -> Result<Vec<(String, String)>, String> {
    let mut specs = Specs(Vec::new());
    walk(root, &mut specs).map(|()| specs.0)
}

/// A cyclic path-dep graph is ONE loud refusal with the shared driver
/// chain wording — the install lane included (it no longer stops
/// silently at the visited set).
#[test]
fn a_cyclic_path_graph_refuses_loudly() {
    let root = scratch("walk-cycle");
    let app = root.join("app");
    let b = root.join("b");
    write(
        &app,
        "rut.jsonc",
        r#"{"name": "app", "deps": {"b": {"path": "../b"}}}"#,
    );
    write(
        &b,
        "rut.jsonc",
        r#"{"name": "b", "deps": {"app": {"path": "../app"}}}"#,
    );

    let err = specs(&app).expect_err("a cycle refuses");
    assert_eq!(err, "path dependency cycle: `app` -> `b` -> `app`");
}

#[test]
fn a_self_path_cycle_refuses_with_the_exact_chain() {
    let root = scratch("walk-self-cycle");
    let app = root.join("app");
    write(
        &app,
        "rut.jsonc",
        r#"{"name": "app", "deps": {"app": {"path": "."}}}"#,
    );
    let err = specs(&app).expect_err("a self cycle refuses");
    assert_eq!(err, "path dependency cycle: `app` -> `app`");
}

#[test]
fn two_path_deps_naming_one_package_refuse_with_the_driver_message() {
    let root = scratch("walk-conflict");
    let app = root.join("app");
    let helper = root.join("helper");
    let a = root.join("corelib_a");
    let b = root.join("corelib_b");
    write(
        &app,
        "rut.jsonc",
        r#"{"name": "app", "deps": {"corelib": {"path": "../corelib_b"}, "helper": {"path": "../helper"}}}"#,
    );
    write(
        &helper,
        "rut.jsonc",
        r#"{"name": "helper", "deps": {"corelib": {"path": "../corelib_a"}}}"#,
    );
    write(&a, "rut.jsonc", r#"{"name": "corelib"}"#);
    write(&b, "rut.jsonc", r#"{"name": "corelib"}"#);
    let err = specs(&app).expect_err("a plain path name conflict refuses");
    assert!(
        err.starts_with("package name conflict: `corelib` is claimed by `app` (path"),
        "{err}"
    );
    assert!(err.contains("corelib_b"), "{err}");
    assert!(err.contains(") and `helper` (path"), "{err}");
    assert!(err.contains("corelib_a"), "{err}");
    assert!(
        err.contains("one program has one package per name"),
        "{err}"
    );
}

#[test]
fn two_dep_keys_naming_one_url_refuse() {
    let root = scratch("walk-two-url-names");
    let app = root.join("app");
    write(
        &app,
        "rut.jsonc",
        r#"{"name": "app", "deps": {"one": {"url": "https://x/shared.zip"}, "two": {"url": "https://x/shared.zip"}}}"#,
    );
    let err = specs(&app).expect_err("two dep keys one url refuse");
    assert!(err.contains("https://x/shared.zip"), "{err}");
    assert!(err.contains("`one`"), "{err}");
    assert!(err.contains("`two`"), "{err}");
    assert!(err.contains("one url has one package name"), "{err}");
}

#[test]
fn a_bad_manifest_error_carries_path_line_and_column() {
    let root = scratch("walk-bad-manifest");
    let app = root.join("app");
    write(
        &app,
        "rut.jsonc",
        "{\n  \"name\": \"app\",\n  \"deps\": {,}\n}\n",
    );
    let err = specs(&app).expect_err("a bad manifest refuses");
    assert!(err.contains("rut.jsonc:3:"), "{err}");
}

/// A diamond (two path rows reaching ONE shared dep) visits the
/// shared directory once: one row, first-sight order, no cycle
/// false-positive.
#[test]
fn a_diamond_visits_the_shared_dep_once() {
    let root = scratch("walk-diamond");
    let app = root.join("app");
    let b = root.join("b");
    let c = root.join("c");
    let shared = root.join("shared");
    write(
        &app,
        "rut.jsonc",
        r#"{"name": "app", "deps": {"b": {"path": "../b"}, "c": {"path": "../c"}, "z": {"url": "https://x/z.zip"}}}"#,
    );
    write(
        &b,
        "rut.jsonc",
        r#"{"name": "b", "deps": {"shared": {"path": "../shared"}}}"#,
    );
    write(
        &c,
        "rut.jsonc",
        r#"{"name": "c", "deps": {"shared": {"path": "../shared"}}}"#,
    );
    write(
        &shared,
        "rut.jsonc",
        r#"{"name": "shared", "deps": {"util": {"url": "https://x/util.zip"}}}"#,
    );

    let rows = specs(&app).expect("a diamond resolves");
    assert_eq!(
        rows,
        vec![
            ("util".to_string(), "https://x/util.zip".to_string()),
            ("z".to_string(), "https://x/z.zip".to_string()),
        ],
        "the shared dep answers once, in first-sight (manifest) order"
    );
}
