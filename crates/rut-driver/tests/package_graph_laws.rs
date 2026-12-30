//! The one package graph: plain path name conflicts refuse (used or
//! unused), the root name is a claim too, and identity directories
//! (`<name>@<fp16>`) keep their content-addressed coexistence.

use std::path::{Path, PathBuf};

mod common;
use common::{empty, load, pack_zip};

fn scratch(tag: &str) -> rut_testkit::Scratch {
    rut_testkit::Scratch::new(&format!("package-graph-{tag}"))
}

fn write(dir: &Path, rel: &str, text: &str) {
    let p = dir.join(rel);
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(p, text).unwrap();
}

fn package(dir: &Path, name: &str, deps: &str, src: &str) {
    let manifest = if deps.is_empty() {
        format!(r#"{{"name": "{name}"}}"#)
    } else {
        format!(r#"{{"name": "{name}", "deps": {{{deps}}}}}"#)
    };
    write(dir, "rut.jsonc", &manifest);
    write(dir, "src/index.rut", src);
}

const BODY: &str =
    "export function f() -> i32 { return 1; }\noffer function main() -> i32 { return f(); }\n";

#[test]
fn same_name_two_path_deps_refuse_used_or_unused() {
    for (tag, src) in [
        ("unused", "offer function main() -> i32 { return 0; }\n"),
        (
            "used",
            "import { f } from \"helper\";\noffer function main() -> i32 { return f(); }\n",
        ),
    ] {
        let root = scratch(tag);
        let app = root.join("app");
        let helper = root.join("helper");
        let corelib_a = root.join("corelib_a");
        let corelib_b = root.join("corelib_b");
        package(&corelib_a, "corelib", "", BODY);
        package(&corelib_b, "corelib", "", BODY);
        package(
            &helper,
            "helper",
            r#""corelib": {"path": "../corelib_a"}"#,
            "export function f() -> i32 { return 1; }\n",
        );
        package(
            &app,
            "app",
            r#""corelib": {"path": "../corelib_b"}, "helper": {"path": "../helper"}"#,
            src,
        );
        let err = pack_zip(&app, &empty())
            .map(|_| ())
            .expect_err("a plain path name conflict refuses");
        assert!(
            matches!(err, rut_driver::PackError::Law(_)),
            "a conflict is an input refusal: {err:?}"
        );
        let text = err.to_string();
        assert!(
            text.contains("package name conflict: `corelib` is claimed by `app` (path")
                && text.contains("corelib_b")
                && text.contains(") and `helper` (path")
                && text.contains("corelib_a")
                && text.contains("use distinct dep keys or content-addressed identity dirs"),
            "{text}"
        );
    }
}

#[test]
fn a_dep_key_colliding_with_the_root_name_refuses() {
    let root = scratch("root-name");
    let app = root.join("app");
    let other = root.join("other");
    package(&other, "app", "", BODY);
    package(&app, "app", r#""app": {"path": "../other"}"#, BODY);
    let err = pack_zip(&app, &empty())
        .map(|_| ())
        .expect_err("the root name is a claim too");
    let text = err.to_string();
    assert!(
        text.contains("package name conflict: `app` is claimed by `app` (path")
            && text.contains("other")
            && text.contains("one program has one package per name"),
        "{text}"
    );
}

fn identity_pkg(root: &Path, name: &str, tag: &str, version: i64) -> PathBuf {
    let src = format!("export function tag() -> i64 {{ return {version}; }}\n");
    let manifest_text = format!("{{\"name\": \"{name}\"}} // {tag}");
    let src_rows = vec![("src/index.rut".to_string(), src.as_bytes().to_vec())];
    let fp = rut_driver::bundle::pkg_fp(manifest_text.as_bytes(), &src_rows);
    let ident = rut_driver::bundle::identity(name, &format!("{fp:016x}"));
    let dir = root.join(&ident);
    write(&dir, "rut.jsonc", &manifest_text);
    write(&dir, "src/index.rut", &src);
    dir
}

#[test]
fn identity_directories_of_one_name_coexist() {
    let root = scratch("identity");
    let app = root.join("app");
    let a = identity_pkg(&root, "util", "one", 1);
    let b = identity_pkg(&root, "util", "two", 2);
    assert_ne!(a.file_name(), b.file_name());
    package(
        &app,
        "app",
        &format!(
            r#""util_a": {{"path": "{}"}}, "util_b": {{"path": "{}"}}"#,
            a.display(),
            b.display()
        ),
        "offer function main() -> i32 { return 0; }\n",
    );
    let packed = pack_zip(&app, &empty()).expect("identity dirs coexist");
    let names: Vec<String> = rut_driver::bundle::read_srczip(&packed)
        .unwrap()
        .into_iter()
        .map(|(n, _)| n)
        .collect();
    let a_name = a.file_name().unwrap().to_string_lossy().into_owned();
    let b_name = b.file_name().unwrap().to_string_lossy().into_owned();
    assert!(
        names
            .iter()
            .any(|n| n.starts_with(&format!("deps/{a_name}/"))),
        "{names:?}"
    );
    assert!(
        names
            .iter()
            .any(|n| n.starts_with(&format!("deps/{b_name}/"))),
        "{names:?}"
    );
    // the packed source zip reparses through the identity checks with
    // both content-addressed groups mounted side by side
    let loaded = load(&app, &empty()).expect("the identity world loads");
    let utils: Vec<_> = loaded
        .pkgs()
        .iter()
        .filter(|p| p.name() == "util")
        .map(|p| p.spec().to_string())
        .collect();
    assert_eq!(utils.len(), 2, "both identities mount: {utils:?}");
}
