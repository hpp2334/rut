//! The ONE root: every package's root is `src/index.rut` — there is no
//! `entry` key and no second root file, so a package whose `src/`
//! shell carries no `src/index.rut` is the loud no-root error naming
//! that file. The gates:
//!
//! - the no-root refusal through the load lane (the directory walk);
//! - the same refusal through the pack lane (the source pack walks
//!   the closure before staging);
//! - a stale `mod.d.rut` is an ordinary file the loader never reads —
//!   the pack's undeclared-file gate names it.

mod common;

use common::{empty, load_path, pack_zip};

/// A temp module dir from a manifest + file map.
fn make_pkg(base: &rut_testkit::Scratch, files: &[(&str, &str)]) -> std::path::PathBuf {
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

#[test]
fn a_package_with_no_root_module_is_the_loud_no_root_error() {
    // the manifest alone is not a package: the walk probes
    // `src/index.rut` and refuses naming that file
    let neither_base = scratch("neither");
    let dir = make_pkg(&neither_base, &[("rut.jsonc", r#"{"name": "h"}"#)]);
    let err = load_path(&dir, &empty()).unwrap_err().to_string();
    assert!(err.contains("no entry"), "{err}");
    assert!(err.contains("src/index.rut"), "{err}");

    // the pack lane mirrors the discovery and refuses the same dir —
    // the source pack walks the closure before staging
    let neither_pack_base = scratch("neither-pack");
    let dir = make_pkg(&neither_pack_base, &[("rut.jsonc", r#"{"name": "h"}"#)]);
    let err = pack_zip(&dir, &empty()).unwrap_err().to_string();
    assert!(err.contains("no entry"), "{err}");
    assert!(err.contains("src/index.rut"), "{err}");
}

#[test]
fn a_stale_decl_root_is_an_undeclared_file_the_pack_names() {
    // a stale `mod.d.rut` is an ordinary file the loader never reads:
    // the walk refuses on the missing `src/index.rut`, and a stale
    // `src/x.d.rut` beside a real tree refuses at the pack's
    // undeclared-file gate (nothing declares it)
    let stale_base = scratch("stale");
    let dir = make_pkg(
        &stale_base,
        &[
            ("rut.jsonc", r#"{"name": "s"}"#),
            (
                "src/index.rut",
                "export function f() -> int64 { return 1; }\n",
            ),
            ("src/x.d.rut", "export host function g();\n"),
        ],
    );
    let err = pack_zip(&dir, &empty()).unwrap_err().to_string();
    assert!(err.contains("nothing imports this module"), "{err}");
    assert!(err.contains("src/x.d.rut"), "{err}");
}
