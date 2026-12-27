//! THE MARKER GRANTS EVERY PRIVILEGE, through the public `Compiler`
//! door. The pure compiler cannot see bytes — [`StagedPkg::engine_builtin`]
//! is the host's assertion there — so the pins stage the same body twice:
//! once bearing the marker, once an ordinary package that merely carries
//! the reserved name. The unmarked tree may spell no `intrinsic` and
//! registers no host row under the engine's registration scope; the
//! marked tree (the engine's own tree) gains both. (The driver's compose
//! door is where a staged `builtin`'s BYTES are verified; that refusal is
//! the driver's half of the law.)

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

/// The engine-scope gate's message — the constant's text, spelled here
/// so the pin reads the LAW, not a re-derivation.
const ENGINE_SCOPE_MSG: &str =
    "`builtin` is the engine's registration scope — only the engine's own tree registers host rows under it";

#[test]
fn an_unmarked_tree_named_builtin_may_not_spell_intrinsic() {
    let spec = spec("builtin", 7);
    let mut compiler = Compiler::new();
    compiler.add_pkg(staged(
        "builtin",
        7,
        "export intrinsic function probe() -> i64;\n",
        false,
    ));
    let out = compiler.compile(&spec).graph;
    assert!(out.program.is_none(), "the unit fails");
    let diag = out
        .diags
        .iter()
        .find(|d| d.msg.contains("may spell it"))
        .unwrap_or_else(|| panic!("the intrinsic gate fires: {:?}", out.diags));
    assert_eq!(
        diag.msg,
        "`intrinsic` is the engine package's linkage — only `builtin` may spell it"
    );
    assert_eq!(diag.file.as_deref(), Some("builtin"));
}

#[test]
fn the_marked_tree_spells_intrinsic() {
    let spec = spec("builtin", 7);
    let mut compiler = Compiler::new();
    compiler.add_pkg(staged(
        "builtin",
        7,
        "export intrinsic function probe() -> i64;\n",
        true,
    ));
    let out = compiler.compile(&spec).graph;
    assert!(
        !out.diags.iter().any(|d| d.msg.contains("may spell it")),
        "the marker grants the linkage: {:?}",
        out.diags.iter().map(|d| &d.msg).collect::<Vec<_>>()
    );
}

#[test]
fn an_unmarked_tree_named_builtin_registers_no_row_under_the_engine_scope() {
    let spec = spec("builtin", 7);
    let mut compiler = Compiler::new();
    compiler.add_pkg(staged(
        "builtin",
        7,
        "export host function probe() -> i64;\n",
        false,
    ));
    let out = compiler.compile(&spec).graph;
    assert!(
        out.diags.iter().any(|d| d.msg == ENGINE_SCOPE_MSG),
        "the engine-scope gate fires: {:?}",
        out.diags.iter().map(|d| &d.msg).collect::<Vec<_>>()
    );
}

#[test]
fn an_ordinary_package_registers_its_rows() {
    let spec = spec("pkg", 7);
    let mut compiler = Compiler::new();
    compiler.add_pkg(staged(
        "pkg",
        7,
        "export host function probe() -> i64;\n",
        false,
    ));
    let out = compiler.compile(&spec).graph;
    assert!(
        out.diags.iter().all(|d| d.msg != ENGINE_SCOPE_MSG),
        "an ordinary name registers under its own: {:?}",
        out.diags.iter().map(|d| &d.msg).collect::<Vec<_>>()
    );
}

#[test]
fn the_marked_tree_may_register_under_the_engine_scope() {
    let spec = spec("builtin", 7);
    let mut compiler = Compiler::new();
    compiler.add_pkg(staged(
        "builtin",
        7,
        "export host function probe() -> i64;\n",
        true,
    ));
    let out = compiler.compile(&spec).graph;
    assert!(
        out.diags.iter().all(|d| d.msg != ENGINE_SCOPE_MSG),
        "the marker grants the scope: {:?}",
        out.diags.iter().map(|d| &d.msg).collect::<Vec<_>>()
    );
}
