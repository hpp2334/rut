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

/// A cyclic path-dep graph is ONE loud refusal naming the directory
/// being rescanned — the install lane included (it no longer stops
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
    assert!(err.starts_with("cyclic import: `"), "{err}");
    assert!(
        err.contains("is already being scanned for url deps"),
        "{err}"
    );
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
