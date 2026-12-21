//! The one-op-body law's semantic pin: `SetF` on a null record receiver
//! traps `NilDeref` with the `"nil dereference"` message through the
//! single threaded body — the old match body's guard, kept at the one
//! surviving home instead of drifting behind the threaded path.

use std::rc::Rc;

use rut_ir::ops::Op;
use rut_ir::program::{FuncCode, Program};
use rut_ir::types::{FieldInfo, FieldVis, Repr, RutType, TyKind, TypeTable, TY_NIL, TY_OPAQUE};
use rut_ir::{sym, IdentId, Name};

use rut_vm::interp::{HostRegistry, Vm};
use rut_vm::TrapKind;

/// A minimal machine: `main` (func 0) holds two null-initialized
/// reference registers and executes one `SetF` with the null receiver in
/// `obj`.
fn vm_with_null_setf() -> Vm {
    let mut types = TypeTable::boot();
    let rec_ty = types.intern_own(RutType {
        name: Name::new(sym::MAP, "Rec"),
        inst: None,
        kind: TyKind::Struct {
            fields: vec![FieldInfo {
                name: Name::new(IdentId(0), "f"),
                ty: TY_OPAQUE,
                vis: FieldVis::Pub,
                is_const: false,
            }],
        },
    });
    let mut prog = Program {
        name: "unit".to_string(),
        types,
        ..Program::default()
    };
    prog.funcs.push(FuncCode {
        name: "main".into(),
        params: vec![],
        ret: TY_NIL,
        n_captures: 0,
        regs: vec![rec_ty, TY_OPAQUE],
        argv: vec![],
        labels: vec![],
        code: vec![
            Op::SetF {
                obj: 0,
                field: 0,
                val: 1,
                repr: Repr::Ref,
            },
            Op::Ret { val: None },
        ],
        spans: vec![(0, 0, 0); 2],
        pos: vec![(0, 0); 2],
        host: None,
    });
    prog.offers.push(("main".into(), 0));
    prog.finish();
    Vm::builder()
        .program(Rc::new(prog))
        .hosts(HostRegistry::new())
        .build()
        .expect("test fixture boots")
}

#[test]
fn setf_on_a_null_receiver_traps_nil_deref_through_the_one_body() {
    let mut vm = vm_with_null_setf();
    let err = match vm.call::<_, ()>("main", ()) {
        Ok(_) => panic!("SetF on a null receiver must trap"),
        Err(t) => t,
    };
    assert_eq!(err.kind, TrapKind::NilDeref, "{}", err.msg);
    assert_eq!(err.msg, "nil dereference");
}
