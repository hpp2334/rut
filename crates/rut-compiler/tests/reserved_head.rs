//! THE PRELUDE IS THE MARKED TREE, through the public `Compiler` door.
//! The reserved `use` head answers the package bearing the engine
//! marker — never "whatever is mounted under the name": an unmarked
//! tree named `builtin` is not the prelude (the head refuses it, and a
//! use-free program never rides it), and with no engine tree mounted
//! the head names the miss honestly — the prelude rides the toolchain,
//! never a manifest row. (The pure compiler cannot see bytes; the
//! marker is the host's assertion here, the compose door verifies the
//! bytes one crate up.)

use std::collections::BTreeMap;

use rut_compiler::{Compiler, Manifest, Mounted, Spec};

fn spec(name: &str, hash: u64) -> Spec {
    Spec::of(name, hash).expect("a package name")
}

fn mounted(name: &str, hash: u64, body: &str, engine: bool) -> Mounted {
    Mounted {
        spec: spec(name, hash),
        body: body.to_string(),
        mods: BTreeMap::new(),
        manifest: Manifest::lib(name, &[]),
        mounted_by: None,
        engine_builtin: engine,
    }
}

/// The two `NoPrelude` renderings — the resolver's law, spelled here so
/// the pins read it byte-for-byte.
const NOT_THE_ENGINE: &str = "cannot resolve `builtin` — a package of that name is mounted, but it is not the engine's own tree; the reserved name admits only the engine's bytes";
const NO_ENGINE_TREE: &str = "cannot resolve `builtin` — no engine tree is mounted; the prelude rides the toolchain (every composed world auto-offers it), never a manifest row";

#[test]
fn the_reserved_head_names_the_marked_tree_whatever_else_is_mounted_under_the_name() {
    let app = spec("app", 0);
    let mut compiler = Compiler::new();
    compiler.mount(mounted(
        "builtin",
        1,
        "pub fn p() -> i64 { return 1; }\n",
        true,
    ));
    // an unparsable tree of the same name — never compiled: the head
    // answers the marked tree, not the name
    compiler.mount(mounted("builtin", 2, "pub fn p( {\n", false));
    compiler.mount(mounted(
        "app",
        0,
        "use builtin::{ p };\n\noffer fn main() -> i64 { return p(); }\n",
        false,
    ));
    let out = compiler.compile(&app);
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    assert!(
        out.program.is_some(),
        "the program links (the unmarked tree is never compiled)"
    );
}

#[test]
fn an_unmarked_tree_named_builtin_is_not_the_prelude() {
    let app = spec("app", 0);
    // (a) the head refuses: the name IS mounted, but it is not the
    // engine's own tree
    let mut compiler = Compiler::new();
    compiler.mount(mounted("builtin", 2, "pub fn p( {\n", false));
    compiler.mount(mounted(
        "app",
        0,
        "use builtin::{ p };\n\noffer fn main() -> i64 { return p(); }\n",
        false,
    ));
    let out = compiler.compile(&app);
    assert!(out.program.is_none());
    assert!(
        out.diags.iter().any(|d| d.msg == NOT_THE_ENGINE),
        "the reserved head refuses the unmarked tree: {:?}",
        out.diags.iter().map(|d| &d.msg).collect::<Vec<_>>()
    );

    // (b) a use-free app never rides it: no virtual dep is pushed, the
    // unparsable tree never compiles
    let mut compiler = Compiler::new();
    compiler.mount(mounted("builtin", 2, "pub fn p( {\n", false));
    compiler.mount(mounted(
        "app",
        0,
        "offer fn main() -> i64 { return 1; }\n",
        false,
    ));
    let out = compiler.compile(&app);
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    assert!(out.program.is_some(), "the app compiles alone");
}

#[test]
fn no_engine_tree_mounted_names_the_prelude_not_a_deps_row() {
    let app = spec("app", 0);
    let mut compiler = Compiler::new();
    compiler.mount(mounted(
        "app",
        0,
        "use builtin::{ p };\n\noffer fn main() -> i64 { return p(); }\n",
        false,
    ));
    let out = compiler.compile(&app);
    assert!(out.program.is_none());
    assert!(
        out.diags.iter().any(|d| d.msg == NO_ENGINE_TREE),
        "the head names the miss, not a deps row: {:?}",
        out.diags.iter().map(|d| &d.msg).collect::<Vec<_>>()
    );
}
