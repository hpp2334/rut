//! THE PRELUDE IS THE MARKED TREE, through the public `Compiler` door.
//! The reserved bare specifier answers the package bearing the engine
//! marker — never "whatever is loaded under the name": an unmarked
//! tree named `builtin` is not the prelude (the bare specifier refuses it, and an
//! import-free program never rides it), and with no engine tree loaded
//! the head names the miss honestly — the prelude rides the toolchain,
//! never a manifest row. (The pure compiler cannot see bytes; the
//! marker is the host's assertion here, the compose door verifies the
//! bytes one crate up.)

mod common;
use common::TestPkg;
use rut_compiler::Spec;

fn spec(name: &str, hash: u64) -> Spec {
    Spec::new(name, hash)
}

fn staged(name: &str, hash: u64, body: &str, engine: bool) -> TestPkg {
    TestPkg::new(name, hash, body).with_engine(engine)
}

/// The two `NoPrelude` renderings — the resolver's law, spelled here so
/// the pins read it byte-for-byte.
const NOT_THE_ENGINE: &str = "cannot resolve `builtin` — a package of that name is loaded, but it is not the engine's own tree; the reserved name admits only the engine's bytes";
const NO_ENGINE_TREE: &str = "cannot resolve `builtin` — no engine tree is loaded; the prelude rides the toolchain (every linked world auto-offers it), never a manifest row";

#[test]
fn the_reserved_head_names_the_marked_tree_whatever_else_is_loaded_under_the_name() {
    let app = spec("app", 0);
    // an unparsable tree of the same name — never compiled: the head
    // answers the marked tree, not the name
    let pkgs = vec![
        staged(
            "builtin",
            1,
            "export function p() -> int64 { return 1; }\n",
            true,
        ),
        staged("builtin", 2, "export function p( {\n", false),
        staged(
            "app",
            0,
            "import { p } from \"builtin\";\n\noffer function main() -> int64 { return p(); }\n",
            false,
        ),
    ];
    let out = common::compile(&pkgs, &app);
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
    let pkgs = vec![
        staged("builtin", 2, "export function p( {\n", false),
        staged(
            "app",
            0,
            "import { p } from \"builtin\";\n\noffer function main() -> int64 { return p(); }\n",
            false,
        ),
    ];
    let out = common::compile(&pkgs, &app);
    assert!(out.emit_wasm().is_err());
    assert!(
        out.diags().iter().any(|d| d.message == NOT_THE_ENGINE),
        "the reserved head refuses the unmarked tree: {:?}",
        out.diags().iter().map(|d| &d.message).collect::<Vec<_>>()
    );

    // (b) a use-free app never rides it: no virtual dep is pushed, the
    // unparsable tree never compiles
    let pkgs = vec![
        staged("builtin", 2, "export function p( {\n", false),
        staged(
            "app",
            0,
            "offer function main() -> int64 { return 1; }\n",
            false,
        ),
    ];
    let out = common::compile(&pkgs, &app);
    assert!(out.diags().is_empty(), "{:?}", out.diags());
    assert!(out.emit_wasm().is_ok(), "the app compiles alone");
}

#[test]
fn no_engine_tree_loaded_names_the_prelude_not_a_deps_row() {
    let app = spec("app", 0);
    let pkgs = vec![staged(
        "app",
        0,
        "import { p } from \"builtin\";\n\noffer function main() -> int64 { return p(); }\n",
        false,
    )];
    let out = common::compile(&pkgs, &app);
    assert!(out.emit_wasm().is_err());
    assert!(
        out.diags().iter().any(|d| d.message == NO_ENGINE_TREE),
        "the head names the miss, not a deps row: {:?}",
        out.diags().iter().map(|d| &d.message).collect::<Vec<_>>()
    );
}
