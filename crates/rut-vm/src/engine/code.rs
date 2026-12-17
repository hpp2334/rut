//! The boot-frozen code capsule: the linked program, its verified image,
//! the materialized const slots, and the threaded handler table. Boot
//! builds it once; every later read crosses its doors.

use std::rc::Rc;

use rut_ir::program::{ConstVal, Program};
use rut_ir::types::TypeId;

use crate::heap::{Heap, Slot, Trap, TrapKind};
use crate::image::Image;

use super::Vm;

pub(in crate::engine) struct Code {
    prog: Rc<Program>,
    image: Image,
    const_slots: Vec<Slot>,
    thread_table: rut_vm_threaded::Table<Vm>,
}

/// A const-pool string materialized into a heap slot at load (immortal:
/// the module keeps the Slot alive for the program's lifetime).
fn const_to_slot(c: &ConstVal, heap: &Heap) -> Result<Slot, String> {
    Ok(match c {
        ConstVal::I64(v) => Slot::int(*v),
        ConstVal::F64(v) => Slot::float(*v),
        ConstVal::Bool(v) => Slot::bool(*v),
        ConstVal::Str(s) => heap
            .alloc_str(s.clone())
            .map_err(|t| format!("load: {}", t.msg))?,
        ConstVal::TypeId(t) => Slot::int(t.as_bits() as i64),
    })
}

impl Code {
    pub(in crate::engine) fn new(
        program: Rc<Program>,
        image: Image,
        heap: &Heap,
    ) -> Result<Code, Trap> {
        let mut const_slots = Vec::with_capacity(program.consts.len());
        for c in &program.consts {
            let s = const_to_slot(c, heap).map_err(|m| Trap::new(TrapKind::Invalid, m))?;
            const_slots.push(s);
        }
        let thread_table = rut_vm_threaded::build_table::<Vm>();
        Ok(Code {
            prog: program,
            image,
            const_slots,
            thread_table,
        })
    }

    pub(in crate::engine) fn program(&self) -> &Program {
        &self.prog
    }

    pub(in crate::engine) fn program_rc(&self) -> Rc<Program> {
        Rc::clone(&self.prog)
    }

    pub(in crate::engine) fn const_slot(&self, k: u32) -> (Slot, bool) {
        let s = self.const_slots[k as usize];
        let is_ref = matches!(self.prog.consts[k as usize], ConstVal::Str(_));
        (s, is_ref)
    }

    pub(in crate::engine) fn regs_len(&self, func: u32) -> usize {
        self.prog.funcs[func as usize].regs.len()
    }

    pub(in crate::engine) fn ret_ty(&self, func: u32) -> TypeId {
        self.prog.funcs[func as usize].ret
    }

    pub(in crate::engine) fn param_ty(&self, func: u32, i: usize) -> TypeId {
        self.prog.funcs[func as usize].params[i]
    }

    pub(in crate::engine) fn reg_ty(&self, func: u32, r: u16) -> TypeId {
        self.prog.funcs[func as usize].regs[r as usize]
    }

    pub(in crate::engine) fn is_ref(&self, ty: TypeId) -> bool {
        self.image.is_ref(ty)
    }

    pub(in crate::engine) fn ref_regs(&self, func: u32) -> &[u16] {
        self.image.ref_regs(func)
    }

    pub(in crate::engine) fn data_ref_fields(&self, ty: TypeId) -> &[u16] {
        self.image.data_ref_fields(ty)
    }

    pub(in crate::engine) fn op_tags(&self, func: u32) -> *const u8 {
        self.image.op_tags(func).as_ptr()
    }

    pub(in crate::engine) fn yield_slot(&self, ty: TypeId) -> Option<u32> {
        self.image.yield_slot(ty)
    }

    pub(in crate::engine) fn thread_table(&self) -> rut_vm_threaded::Table<Vm> {
        self.thread_table
    }
}
