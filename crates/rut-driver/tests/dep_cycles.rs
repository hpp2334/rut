//! Path-dependency cycle laws: every cycle — self, relative mutual,
//! absolute mutual — refuses with one exact diagnostic and never grows
//! a path or overflows the Rust stack.

use std::path::Path;

mod common;
use common::{empty, pack_zip};

fn scratch(tag: &str) -> rut_testkit::Scratch {
    rut_testkit::Scratch::new(&format!("dep-cycles-{tag}"))
}

fn write(dir: &Path, rel: &str, text: &str) {
    let p = dir.join(rel);
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(p, text).unwrap();
}

fn pkg(dir: &Path, name: &str, deps: &str) {
    let manifest = if deps.is_empty() {
        format!(r#"{{"name": "{name}"}}"#)
    } else {
        format!(r#"{{"name": "{name}", "deps": {{{deps}}}}}"#)
    };
    write(dir, "rut.jsonc", &manifest);
    write(
        dir,
        "src/index.rut",
        "offer function main() -> int32 { return 0; }\n",
    );
}

#[test]
fn a_self_path_cycle_refuses_with_the_exact_chain() {
    let root = scratch("self");
    let dir = root.join("self");
    pkg(&dir, "self", r#""self": {"path": "."}"#);
    let err = pack_zip(&dir, &empty())
        .map(|_| ())
        .expect_err("a self path cycle refuses");
    assert!(
        matches!(err, rut_driver::PackError::Law(_)),
        "a cycle is an input refusal: {err:?}"
    );
    let text = err.to_string();
    assert!(
        text.contains("path dependency cycle: `self` -> `self`"),
        "{text}"
    );
}

#[test]
fn a_relative_mutual_cycle_refuses_with_the_exact_chain() {
    let root = scratch("rel");
    let a = root.join("a");
    let b = root.join("b");
    pkg(&a, "a", r#""b": {"path": "../b"}"#);
    pkg(&b, "b", r#""a": {"path": "../a"}"#);
    let err = pack_zip(&a, &empty())
        .map(|_| ())
        .expect_err("a relative mutual cycle refuses");
    let text = err.to_string();
    assert!(
        text.contains("path dependency cycle: `a` -> `b` -> `a`"),
        "{text}"
    );
}

#[test]
fn an_absolute_mutual_cycle_refuses_with_the_exact_chain() {
    let root = scratch("abs");
    let a = root.join("a");
    let b = root.join("b");
    pkg(&a, "a", &format!(r#""b": {{"path": "{}"}}"#, b.display()));
    pkg(&b, "b", &format!(r#""a": {{"path": "{}"}}"#, a.display()));
    let err = pack_zip(&a, &empty())
        .map(|_| ())
        .expect_err("an absolute mutual cycle refuses");
    let text = err.to_string();
    assert!(
        text.contains("path dependency cycle: `a` -> `b` -> `a`"),
        "{text}"
    );
}
