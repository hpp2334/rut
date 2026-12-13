//! The intrinsic type law, the exports linkage flag, and the lowering
//! table, proven on a small engine surface.
//!
//! `tests/data/intrinsic_core/src/mod.rut` is a hand-built `builtin`
//! package offered to a test `Session` (a package record, never a user
//! manifest — the reserved name refuses manifests). It declares
//! `pub intrinsic struct RunContext { pub fn checkpoint(self) -> u32; }`.
//! The pins:
//!
//! - the compiled type carries exactly one PRIVATE `opaque` slot (the
//!   hidden-layout law; the source declared none);
//! - a consumer's `cx.checkpoint()` lowers to `GetF 0` + the engine's
//!   `builtin::run_checkpoint` host row (the one-home lowering law);
//! - a source literal of the intrinsic type is refused everywhere;
//! - the export-row linkage byte round-trips `Intrinsic` (v36);
//! - a v35 artifact is refused at the version gate.

use rut_ast::parser::Mode;
use rut_ir::binary::VERSION;
use rut_ir::ops::Op;
use rut_ir::types::{FieldVis, TyKind, TY_OPAQUE};

const CONSUMER: &str = "\
use builtin::{ RunContext };\n\
fn probe(cx: RunContext) -> u32 {\n\
    return cx.checkpoint();\n\
}\n\
entry fn main() -> i32 { return 0; }\n";

/// The fixture `builtin` pkg (the small engine surface) — a hand-built
/// package: `builtin` is reserved against user manifests, so the fixture
/// rides the compose lane, never the walk.
fn builtin_pkg() -> rut_driver::Pkg {
    rut_driver::Pkg::builder(
        "builtin",
        include_str!("data/intrinsic_core/src/mod.rut"),
        Mode::Impl,
    )
    .build()
}

fn graph_of(c: Result<rut_driver::Compiled, rut_driver::RunError>) -> rut_compiler::GraphOutput {
    match c {
        Ok(c) => c.graph,
        Err(e) => rut_compiler::GraphOutput {
            diags: vec![rut_ast::lexer::diag::Diag::new(
                rut_ast::lexer::span::Span::new(0, 0),
                e.msg,
            )],
            program: None,
        },
    }
}

/// Compile the consumer over the fixture builtin.
fn compiled(src: &str) -> rut_compiler::GraphOutput {
    let bundle = rut_driver::BundleBuilder::module("app", src, Mode::Impl)
        .pkg(builtin_pkg())
        .build();
    graph_of(
        rut_driver::Session::builder()
            .bundle(bundle)
            .build()
            .compile(),
    )
}

/// Compile the fixture builtin alone — the linkage-flag round-trip source.
fn builtin_program() -> rut_ir::program::Program {
    let bundle = rut_driver::Bundle::builder()
        .pkg(builtin_pkg())
        .root("builtin")
        .build();
    let out = graph_of(
        rut_driver::Session::builder()
            .bundle(bundle)
            .build()
            .compile(),
    );
    assert!(
        out.diags.is_empty(),
        "the fixture builtin compiles clean: {:?}",
        out.diags.iter().map(|d| &d.msg).collect::<Vec<_>>()
    );
    out.program.expect("linked program")
}

fn name_of(p: &rut_ir::program::Program, id: rut_ir::IdentId) -> String {
    p.interner.name(id).to_string()
}

#[test]
fn the_compiled_intrinsic_type_carries_one_private_opaque_slot() {
    let p = builtin_program();
    let row = p
        .types
        .blocks
        .iter()
        .flatten()
        .flat_map(|b| b.rows.iter())
        .find(|row| name_of(&p, row.name) == "RunContext")
        .expect("the compiled RunContext row");
    let TyKind::Struct { fields } = &row.kind else {
        panic!("RunContext is a data row: {:?}", row.kind);
    };
    assert_eq!(fields.len(), 1, "exactly one synthesized slot");
    assert_eq!(name_of(&p, fields[0].name), "h");
    assert_eq!(fields[0].ty, TY_OPAQUE);
    assert_eq!(fields[0].vis, FieldVis::Private);
    assert!(!fields[0].is_const);
}

#[test]
fn a_consumer_call_lowers_to_slot_zero_plus_the_host_row() {
    let out = compiled(CONSUMER);
    assert!(
        out.diags.is_empty(),
        "the consumer compiles clean: {:?}",
        out.diags.iter().map(|d| &d.msg).collect::<Vec<_>>()
    );
    let p = out.program.expect("linked program");
    let probe = p
        .funcs
        .iter()
        .find(|f| name_of(&p, f.name) == "probe")
        .expect("the consumer's probe compiled");
    assert!(
        probe
            .code
            .iter()
            .any(|op| matches!(op, Op::GetF { field: 0, .. })),
        "the hidden slot read is `GetF 0`: {:?}",
        probe.code
    );
    let host_called = probe.code.iter().any(|op| {
        let Op::Call { func, .. } = op else {
            return false;
        };
        p.funcs
            .get(*func as usize)
            .and_then(|f| f.host_id)
            .is_some_and(|id| name_of(&p, id) == "builtin::run_checkpoint")
    });
    assert!(
        host_called,
        "the host row call rides the IR: {:?}",
        probe.code
    );
}

#[test]
fn a_source_literal_of_an_intrinsic_type_is_refused() {
    let out = compiled(
        "use builtin::{ RunContext };\n\
         fn bad() -> RunContext {\n\
             return RunContext { };\n\
         }\n\
         entry fn main() -> i32 { return 0; }\n",
    );
    let joined = out
        .diags
        .iter()
        .map(|d| d.msg.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        joined.contains("an intrinsic type is minted by the engine — no source literal"),
        "the literal ban fires: {joined}"
    );
}

#[test]
fn the_exports_linkage_flag_round_trips_and_v35_is_refused() {
    let p = builtin_program();
    let bytes = rut_ir::binary::encode(&p);
    let decoded = rut_ir::binary::decode(&bytes).expect("decode");
    let row = decoded
        .exports
        .type_exports
        .iter()
        .find(|t| decoded.exports.names.name(t.name) == "RunContext")
        .expect("the RunContext export row");
    assert_eq!(row.linkage, rut_ir::program::Linkage::Intrinsic);

    // a v35 artifact (the pre-flag wire) is refused at the version gate
    let mut stale = bytes.clone();
    stale[4..8].copy_from_slice(&35u32.to_le_bytes());
    let err = rut_ir::binary::decode(&stale).expect_err("v35 is refused");
    assert!(
        err.contains(&format!("this toolchain reads {VERSION} only")),
        "{err}"
    );
}
