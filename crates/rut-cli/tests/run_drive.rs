use rut_cli::logic::run::{run_offer, RunError};
use rut_ir::program::{FuncCode, Program};
use rut_ir::types::{TypeTable, TY_NIL};
use rut_ir::IdentId;

/// The builder's gate refusal keeps the CLI's own class — the
/// verifier's message surfaces under `verify:`.
#[test]
fn a_gate_refusal_is_the_verify_class() {
    let types = TypeTable::boot();
    // the probe: an id whose scope the boot-only table never
    // mounted — the unmounted-scope falsifier (the load gate
    // refuses it by name)
    let unmounted = rut_ir::types::TypeId::pack(9, 0);
    let prog = Program {
        types,
        funcs: vec![FuncCode {
            name: IdentId(0),
            params: Vec::new(),
            ret: TY_NIL,
            n_captures: 0,
            regs: vec![unmounted],
            argv: Vec::new(),
            labels: Vec::new(),
            code: Vec::new(),
            spans: Vec::new(),
            pos: Vec::new(),
            host_id: None,
        }],
        ..Program::default()
    };
    let compiled = rut_driver::Compiled {
        graph: rut_compiler::GraphOutput {
            diags: Vec::new(),
            program: Some(prog),
        },
        hosts: rut_vm::interp::HostRegistry::new(),
    };
    match run_offer(compiled, "main", None) {
        Err(RunError::Verify(msg)) => {
            assert!(msg.contains("names no mounted row"), "{msg}")
        }
        other => panic!("a gate refusal must be RunError::Verify, got {other:?}"),
    }
}
