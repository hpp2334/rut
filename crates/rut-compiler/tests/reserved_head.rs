//! THE PRELUDE IS THE MARKED TREE, through the public `Compiler` door.
//! The reserved bare specifier answers the package bearing the engine
//! marker — never "whatever is loaded under the name": an unmarked
//! tree named `builtin` is not the prelude (the bare specifier refuses it, and an
//! import-free program never rides it), and with no engine tree loaded
//! the head names the miss honestly — the prelude rides the toolchain,
//! never a manifest row. (The pure compiler cannot see bytes; the
//! marker is the host's assertion here, the compose door verifies the
//! bytes one crate up.)

use rut_compiler::{Compiler, Manifest, ModuleSource, Spec, StagedPkg};

fn spec(name: &str, hash: u64) -> Spec {
    Spec::of(name, hash).expect("a package name")
}

fn staged(name: &str, hash: u64, body: &str, engine: bool) -> StagedPkg {
    StagedPkg {
        spec: spec(name, hash),
        files: vec![ModuleSource::root(body.to_string())],
        manifest: Manifest::lib(name, &[]),
        declared_by: None,
        engine_builtin: engine,
    }
}

/// The two `NoPrelude` renderings — the resolver's law, spelled here so
/// the pins read it byte-for-byte.
const NOT_THE_ENGINE: &str = "cannot resolve `builtin` — a package of that name is loaded, but it is not the engine's own tree; the reserved name admits only the engine's bytes";
const NO_ENGINE_TREE: &str = "cannot resolve `builtin` — no engine tree is loaded; the prelude rides the toolchain (every linked world auto-offers it), never a manifest row";

#[test]
fn the_reserved_head_names_the_marked_tree_whatever_else_is_loaded_under_the_name() {
    let app = spec("app", 0);
    let mut compiler = Compiler::new();
    compiler.add_pkg(staged(
        "builtin",
        1,
        "export function p() -> i64 { return 1; }\n",
        true,
    ));
    // an unparsable tree of the same name — never compiled: the head
    // answers the marked tree, not the name
    compiler.add_pkg(staged("builtin", 2, "export function p( {\n", false));
    compiler.add_pkg(staged(
        "app",
        0,
        "import { p } from \"builtin\";\n\noffer function main() -> i64 { return p(); }\n",
        false,
    ));
    let out = compiler.compile(&app);
    assert!(out.diags().is_empty(), "{:?}", out.diags());
    assert!(
        out.emit_wasm().is_ok(),
        "the program links (the unmarked tree is never compiled)"
    );
}

#[test]
fn an_unmarked_tree_named_builtin_is_not_the_prelude() {
    let app = spec("app", 0);
    // (a) the head refuses: the name IS loaded, but it is not the
    // engine's own tree
    let mut compiler = Compiler::new();
    compiler.add_pkg(staged("builtin", 2, "export function p( {\n", false));
    compiler.add_pkg(staged(
        "app",
        0,
        "import { p } from \"builtin\";\n\noffer function main() -> i64 { return p(); }\n",
        false,
    ));
    let out = compiler.compile(&app);
    assert!(out.emit_wasm().is_err());
    assert!(
        out.diags().iter().any(|d| d.msg == NOT_THE_ENGINE),
        "the reserved head refuses the unmarked tree: {:?}",
        out.diags().iter().map(|d| &d.msg).collect::<Vec<_>>()
    );

    // (b) a use-free app never rides it: no virtual dep is pushed, the
    // unparsable tree never compiles
    let mut compiler = Compiler::new();
    compiler.add_pkg(staged("builtin", 2, "export function p( {\n", false));
    compiler.add_pkg(staged(
        "app",
        0,
        "offer function main() -> i64 { return 1; }\n",
        false,
    ));
    let out = compiler.compile(&app);
    assert!(out.diags().is_empty(), "{:?}", out.diags());
    assert!(out.emit_wasm().is_ok(), "the app compiles alone");
}

#[test]
fn no_engine_tree_loaded_names_the_prelude_not_a_deps_row() {
    let app = spec("app", 0);
    let mut compiler = Compiler::new();
    compiler.add_pkg(staged(
        "app",
        0,
        "import { p } from \"builtin\";\n\noffer function main() -> i64 { return p(); }\n",
        false,
    ));
    let out = compiler.compile(&app);
    assert!(out.emit_wasm().is_err());
    assert!(
        out.diags().iter().any(|d| d.msg == NO_ENGINE_TREE),
        "the head names the miss, not a deps row: {:?}",
        out.diags().iter().map(|d| &d.msg).collect::<Vec<_>>()
    );
}
