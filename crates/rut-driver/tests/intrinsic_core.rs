//! The intrinsic type law, the exports linkage flag, and the lowering
//! table, proven on a small engine surface.
//!
//! `tests/data/intrinsic_core/src/index.rut` is a hand-built `builtin`
//! package mounted straight into the pure compiler
//! (`rut_compiler::Compiler`) with the engine marker asserted by the
//! host (`StagedPkg::engine_builtin` — the pure compiler cannot see
//! bytes, so the marker is the host's assertion there). It is NOT the
//! embedded tree: the driver's compose door verifies the reserved
//! name's bytes and would refuse this fixture, so the driver
//! `Session` is not its door. It declares
//! `pub intrinsic struct StackTrace { pub fn len(self) -> i32; }`.
//! The pins:
//!
//! - the compiled type carries exactly one PRIVATE `opaque` slot (the
//!   hidden-layout law; the source declared none);
//! - a consumer's `t.len()` lowers to `GetF 0` + the engine's
//!   `builtin::trace_len` host row (the one-home lowering law);
//! - a source literal of the intrinsic type is refused everywhere;
//! - an intrinsic row binds and lowers (the old export row's
//!   `Intrinsic` linkage flag, asserted through its behavior);

use rut_compiler::{Compiler, Manifest, ModuleSource, Spec, StagedPkg};
use rut_ir::ops::Op;
use rut_ir::types::{FieldVis, TyKind, TY_OPAQUE};

const CONSUMER: &str = "\
import { StackTrace } from \"builtin\";\n\
function probe(t: StackTrace) -> i32 {\n\
    return t.len();\n\
}\n\
offer function main() -> i32 { return 0; }\n";

/// The fixture engine tree (the small engine surface) — the prelude by
/// the host's assertion, never a user manifest: `builtin` is the
/// reserved name, and the pure compiler's door is where a host may
/// assert the marker (the compose door verifies bytes, and this
/// fixture is not the embedded tree).
fn engine() -> StagedPkg {
    StagedPkg {
        spec: Spec::of("builtin", 7).expect("a package name"),
        files: vec![ModuleSource::root(
            include_str!("data/intrinsic_core/src/index.rut").to_string(),
        )],
        manifest: Manifest::lib("builtin", &[]),
        declared_by: None,
        engine_builtin: true,
    }
}

/// The consumer app — an ordinary package beside the fixture engine
/// tree (the prelude rides it as the virtual dep; its `use builtin`
/// head needs no row).
fn app(src: &str) -> StagedPkg {
    StagedPkg {
        spec: Spec::of("app", 7).expect("a package name"),
        files: vec![ModuleSource::root(src.to_string())],
        manifest: Manifest::lib("app", &[]),
        declared_by: None,
        engine_builtin: false,
    }
}

/// Compile the consumer over the fixture engine tree.
fn compiled(src: &str) -> rut_compiler::GraphOutput {
    let mut compiler = Compiler::new();
    compiler.add_pkg(engine());
    compiler.add_pkg(app(src));
    compiler
        .compile(&Spec::of("app", 7).expect("a package name"))
        .graph
}

/// Compile the fixture engine tree alone — the linkage-flag source.
fn builtin_program() -> rut_ir::program::Program {
    let mut compiler = Compiler::new();
    compiler.add_pkg(engine());
    let out = compiler
        .compile(&Spec::of("builtin", 7).expect("a package name"))
        .graph;
    assert!(
        out.diags.is_empty(),
        "the fixture builtin compiles clean: {:?}",
        out.diags.iter().map(|d| &d.msg).collect::<Vec<_>>()
    );
    out.program.expect("linked program")
}

#[test]
fn the_compiled_intrinsic_type_carries_one_private_opaque_slot() {
    let p = builtin_program();
    let row = p
        .types
        .rows
        .iter()
        .find(|row| row.name.text.as_ref() == "StackTrace")
        .expect("the compiled StackTrace row");
    let TyKind::Struct { fields } = &row.kind else {
        panic!("StackTrace is a data row: {:?}", row.kind);
    };
    assert_eq!(fields.len(), 1, "exactly one synthesized slot");
    assert_eq!(fields[0].name.text.as_ref(), "h");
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
        .find(|f| f.name() == "probe")
        .expect("the consumer's probe compiled");
    assert!(
        probe
            .code()
            .iter()
            .any(|op| matches!(op, Op::GetF { field: 0, .. })),
        "the hidden slot read is `GetF 0`: {:?}",
        probe.code()
    );
    let host_called = probe.code().iter().any(|op| {
        let Op::Call { func, .. } = op else {
            return false;
        };
        p.funcs
            .get(*func as usize)
            .and_then(|f| f.as_host().map(|h| h.label.as_ref()))
            .is_some_and(|id| id == "builtin:trace_len")
    });
    assert!(
        host_called,
        "the host row call rides the IR: {:?}",
        probe.code()
    );
}

#[test]
fn a_source_literal_of_an_intrinsic_type_is_refused() {
    let out = compiled(
        "import { StackTrace } from \"builtin\";\n\
         function bad() -> StackTrace {\n\
             return StackTrace { };\n\
         }\n\
         offer function main() -> i32 { return 0; }\n",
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
fn an_intrinsic_row_binds_and_lowers() {
    // the export row's Intrinsic linkage flag died with the exports'
    // read — its law is asserted through the behavior the flag stood
    // for: a consumer's `use builtin::{ StackTrace }` binds the row
    // (it is in the one table, typed as declared) and the member call
    // lowers to the engine's host row.
    let out = compiled(CONSUMER);
    assert!(
        out.diags.is_empty(),
        "the consumer compiles clean: {:?}",
        out.diags.iter().map(|d| &d.msg).collect::<Vec<_>>()
    );
    let p = out.program.expect("linked program");
    let stack_trace = p
        .types
        .rows
        .iter()
        .find(|row| row.name.text.as_ref() == "StackTrace")
        .expect("the intrinsic row binds: StackTrace is in the table");
    let TyKind::Struct { fields } = &stack_trace.kind else {
        panic!("StackTrace is a data row: {:?}", stack_trace.kind);
    };
    assert_eq!(fields.len(), 1, "the declared hidden-slot shape");
    let probe = p
        .funcs
        .iter()
        .find(|f| f.name() == "probe")
        .expect("the consumer's probe compiled");
    assert!(
        probe
            .code()
            .iter()
            .any(|op| matches!(op, Op::GetF { field: 0, .. })),
        "the intrinsic member lowers to the engine's slot read: {:?}",
        probe.code()
    );
    assert!(
        probe.code().iter().any(|op| {
            let Op::Call { func, .. } = op else {
                return false;
            };
            p.funcs
                .get(*func as usize)
                .and_then(|f| f.as_host().map(|h| h.label.as_ref()))
                .is_some_and(|id| id == "builtin:trace_len")
        }),
        "the member call lowers to the engine's host row: {:?}",
        probe.code()
    );
}
