//! The builder's load-gate pin: a corrupt program is refused at build, and
//! no machine exists to run it.

use std::rc::Rc;

use rut_ir::program::{FuncCode, Program};
use rut_ir::types::{TypeId, TypeTable, TY_NIL};
use rut_ir::IdentId;

use rut_vm::interp::{Vm, VmErrorKind};

/// The load gate is the image's: a program a hand edit corrupted
/// (a register whose type id names no mounted row — here an id into
/// scope 9, a scope the table never mounted) is refused at build, and
/// no `Vm` exists to run it.
#[test]
fn a_corrupt_program_is_refused_at_build() {
    let out_of_range = TypeId::pack(9, 0);
    let f = FuncCode {
        name: IdentId(0),
        params: Vec::new(),
        ret: TY_NIL,
        n_captures: 0,
        regs: vec![out_of_range],
        argv: Vec::new(),
        labels: Vec::new(),
        code: Vec::new(),
        spans: Vec::new(),
        pos: Vec::new(),
        host_id: None,
    };
    let prog = Program {
        types: TypeTable::boot(),
        funcs: vec![f],
        ..Program::default()
    };
    let err = match Vm::builder().program(Rc::new(prog)).build() {
        Ok(_) => panic!("the gate must refuse a corrupt program"),
        Err(e) => e,
    };
    assert_eq!(err.kind, VmErrorKind::Verify, "{}", err.msg);
}
