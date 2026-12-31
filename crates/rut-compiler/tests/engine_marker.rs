//! THE MARKER GRANTS EVERY PRIVILEGE, through the public `Compiler`
//! door. The pure compiler cannot see bytes — [`StagedPkg::engine_builtin`]
//! is the host's assertion there — so the pins stage the same body twice:
//! once bearing the marker, once an ordinary package that merely carries
//! the reserved name. The unmarked tree may spell no `intrinsic` and
//! registers no host row under the engine's registration scope; the
//! marked tree (the engine's own tree) gains both. (The driver's compose
//! door is where a staged `builtin`'s BYTES are verified; that refusal is
//! the driver's half of the law.)

mod common;
use common::TestPkg;
use rut_compiler::Spec;

fn spec(name: &str, hash: u64) -> Spec {
    Spec::new(name, hash)
}

fn staged(name: &str, hash: u64, body: &str, engine: bool) -> TestPkg {
    TestPkg::new(name, hash, body).with_engine(engine)
}

/// The engine-scope gate's message — the constant's text, spelled here
/// so the pin reads the LAW, not a re-derivation.
const ENGINE_SCOPE_MSG: &str =
    "`builtin` is the engine's registration scope — only the engine's own tree registers host rows under it";

#[test]
fn an_unmarked_tree_named_builtin_may_not_spell_intrinsic() {
    let spec = spec("builtin", 7);
    let pkgs = vec![staged(
        "builtin",
        7,
        "export intrinsic function probe() -> int64;\n",
        false,
    )];
    let out = common::compile(&pkgs, &spec);
    assert!(out.emit_wasm().is_err(), "the unit fails");
    let diag = out
        .diags()
        .iter()
        .find(|d| d.message.contains("may spell it"))
        .unwrap_or_else(|| panic!("the intrinsic gate fires: {:?}", out.diags()));
    assert_eq!(
        diag.message,
        "`intrinsic` is the engine package's linkage — only `builtin` may spell it"
    );
    assert_eq!(diag.file.as_str(), "builtin");
}

#[test]
fn the_marked_tree_spells_intrinsic() {
    let spec = spec("builtin", 7);
    let pkgs = vec![staged(
        "builtin",
        7,
        "export intrinsic function probe() -> int64;\n",
        true,
    )];
    let out = common::compile(&pkgs, &spec);
    assert!(
        !out.diags()
            .iter()
            .any(|d| d.message.contains("may spell it")),
        "the marker grants the linkage: {:?}",
        out.diags().iter().map(|d| &d.message).collect::<Vec<_>>()
    );
}

#[test]
fn an_unmarked_tree_named_builtin_registers_no_row_under_the_engine_scope() {
    let spec = spec("builtin", 7);
    let pkgs = vec![staged(
        "builtin",
        7,
        "export host function probe() -> int64;\n",
        false,
    )];
    let out = common::compile(&pkgs, &spec);
    assert!(
        out.diags().iter().any(|d| d.message == ENGINE_SCOPE_MSG),
        "the engine-scope gate fires: {:?}",
        out.diags().iter().map(|d| &d.message).collect::<Vec<_>>()
    );
}

#[test]
fn an_ordinary_package_registers_its_rows() {
    let spec = spec("pkg", 7);
    let pkgs = vec![staged(
        "pkg",
        7,
        "export host function probe() -> int64;\n",
        false,
    )];
    let out = common::compile(&pkgs, &spec);
    assert!(
        out.diags().iter().all(|d| d.message != ENGINE_SCOPE_MSG),
        "an ordinary name registers under its own: {:?}",
        out.diags().iter().map(|d| &d.message).collect::<Vec<_>>()
    );
}

#[test]
fn the_marked_tree_may_register_under_the_engine_scope() {
    let spec = spec("builtin", 7);
    let pkgs = vec![staged(
        "builtin",
        7,
        "export host function probe() -> int64;\n",
        true,
    )];
    let out = common::compile(&pkgs, &spec);
    assert!(
        out.diags().iter().all(|d| d.message != ENGINE_SCOPE_MSG),
        "the marker grants the scope: {:?}",
        out.diags().iter().map(|d| &d.message).collect::<Vec<_>>()
    );
}
