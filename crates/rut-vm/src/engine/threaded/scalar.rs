//! Threaded scalar bodies: the frame-local moves/consts, arithmetic,
//! bitwise, compares, conversions, branches, and the per-op fuel tick.
use super::*;

impl Vm {
    /// One op of fuel for the match path: parks at `pc` on
    /// exhaustion so `resume()` re-executes it.
    pub(in crate::engine) fn tick(&mut self, pc: u32) -> Result<(), Trap> {
        self.fuel_used += 1;
        self.since_check += 1;
        if let Some(fuel) = self.fuel {
            if fuel == 0 {
                self.cur_pc = pc;
                return Err(Trap::new(
                    TrapKind::OutOfFuel,
                    "fuel exhausted — the frame is parked; add fuel and resume()",
                ));
            }
            self.fuel = Some(fuel - 1);
        } else if self.since_check >= self.interrupt_every {
            self.since_check = 0;
        }
        Ok(())
    }
}

impl Vm {
    pub(super) unsafe fn t_mov(
        &mut self,
        op: &Op,
        regs: *mut Slot,
        pc: u32,
    ) -> Result<Flow<RootRet>, Trap> {
        let Op::Mov { dst, src } = op else {
            unreachable_op!("op_mov: unexpected op")
        };
        unsafe { *regs.add(*dst as usize) = *regs.add(*src as usize) };
        Ok(Flow::Next(pc + 1))
    }

    pub(super) unsafe fn t_constraw(
        &mut self,
        op: &Op,
        regs: *mut Slot,
        pc: u32,
    ) -> Result<Flow<RootRet>, Trap> {
        let Op::ConstRaw { dst, bits } = op else {
            unreachable_op!("op_constraw: unexpected op")
        };
        unsafe { *regs.add(*dst as usize) = Slot { i: *bits as i64 } };
        Ok(Flow::Next(pc + 1))
    }

    pub(super) unsafe fn t_not(
        &mut self,
        op: &Op,
        regs: *mut Slot,
        pc: u32,
    ) -> Result<Flow<RootRet>, Trap> {
        let Op::Not { dst, a } = op else {
            unreachable_op!("op_not: unexpected op")
        };
        let v = unsafe { !(*regs.add(*a as usize)).as_bool() };
        unsafe { *regs.add(*dst as usize) = Slot::bool(v) };
        Ok(Flow::Next(pc + 1))
    }

    int_arith!(t_addi, AddI, { IOP_ADD }, false);
    int_arith!(t_subi, SubI, { IOP_SUB }, false);
    int_arith!(t_waddi, WAddI, { IOP_ADD }, true);
    int_arith!(t_wsubi, WSubI, { IOP_SUB }, true);
    int_arith!(t_wmuli, WMulI, { IOP_MUL }, true);

    pub(super) unsafe fn t_lti(
        &mut self,
        op: &Op,
        regs: *mut Slot,
        pc: u32,
    ) -> Result<Flow<RootRet>, Trap> {
        let Op::LtI { prim, dst, a, b } = op else {
            unreachable_op!("op_lti: unexpected op")
        };
        let x = unsafe { *regs.add(*a as usize) };
        let y = unsafe { *regs.add(*b as usize) };
        let v = self.cmp_int::<{ COP_LT }>(*prim, x, y);
        unsafe { *regs.add(*dst as usize) = Slot::bool(v) };
        Ok(Flow::Next(pc + 1))
    }

    float_arith!(t_addf, AddF, { FOP_ADD });
    float_arith!(t_subf, SubF, { FOP_SUB });
    float_arith!(t_mulf, MulF, { FOP_MUL });

    int_arith!(t_muli, MulI, { IOP_MUL }, false);
    int_arith!(t_divi, DivI, { IOP_DIV }, false);
    int_arith!(t_modi, ModI, { IOP_MOD }, false);

    bitop!(t_andi, AndI, { BOP_AND });
    bitop!(t_ori, OrI, { BOP_OR });
    bitop!(t_xori, XorI, { BOP_XOR });
    bitop!(t_shli, ShlI, { BOP_SHL });
    bitop!(t_shri, ShrI, { BOP_SHR });
    bitop!(t_wrapshli, WrapShlI, { BOP_WRAPSHL });

    cmpi!(t_eqi, EqI, { COP_EQ });
    cmpi!(t_nei, NeI, { COP_NE });
    cmpi!(t_gti, GtI, { COP_GT });
    cmpi!(t_lei, LeI, { COP_LE });
    cmpi!(t_gei, GeI, { COP_GE });

    pub(super) unsafe fn t_negi(
        &mut self,
        op: &Op,
        regs: *mut Slot,
        pc: u32,
    ) -> Result<Flow<RootRet>, Trap> {
        let Op::NegI { prim, dst, a } = op else {
            unreachable_op!("op_negi: unexpected op")
        };
        let x = unsafe { *regs.add(*a as usize) };
        let v = self.neg_int(*prim, x)?;
        unsafe { *regs.add(*dst as usize) = v };
        Ok(Flow::Next(pc + 1))
    }

    float_arith!(t_divf, DivF, { FOP_DIV });
    float_arith!(t_modf, ModF, { FOP_MOD });

    pub(super) unsafe fn t_negf(
        &mut self,
        op: &Op,
        regs: *mut Slot,
        pc: u32,
    ) -> Result<Flow<RootRet>, Trap> {
        let Op::NegF { prim, dst, a } = op else {
            unreachable_op!("op_negf: unexpected op")
        };
        let x = unsafe { *regs.add(*a as usize) };
        let v = self.neg_float(*prim, x);
        unsafe { *regs.add(*dst as usize) = v };
        Ok(Flow::Next(pc + 1))
    }

    cmpf!(t_eqf, EqF, { COP_EQ });
    cmpf!(t_nef, NeF, { COP_NE });
    cmpf!(t_ltf, LtF, { COP_LT });
    cmpf!(t_gtf, GtF, { COP_GT });
    cmpf!(t_lef, LeF, { COP_LE });
    cmpf!(t_gef, GeF, { COP_GE });

    pub(super) unsafe fn t_br(
        &mut self,
        op: &Op,
        regs: *mut Slot,
        _pc: u32,
    ) -> Result<Flow<RootRet>, Trap> {
        let Op::Br {
            cond,
            then_t,
            else_t,
        } = op
        else {
            unreachable_op!("op_br: unexpected op")
        };
        let c = unsafe { (*regs.add(*cond as usize)).as_bool() };
        let target = if c { *then_t } else { *else_t };
        Ok(Flow::Next(target))
    }

    pub(super) unsafe fn t_jmp(
        &mut self,
        op: &Op,
        _regs: *mut Slot,
        _pc: u32,
    ) -> Result<Flow<RootRet>, Trap> {
        let Op::Jmp { target } = op else {
            unreachable_op!("op_jmp: unexpected op")
        };
        Ok(Flow::Next(*target))
    }

    pub(super) unsafe fn t_loophead(
        &mut self,
        _op: &Op,
        _regs: *mut Slot,
        pc: u32,
    ) -> Result<Flow<RootRet>, Trap> {
        Ok(Flow::Next(pc + 1))
    }

    pub(super) unsafe fn t_movref(
        &mut self,
        op: &Op,
        regs: *mut Slot,
        pc: u32,
    ) -> Result<Flow<RootRet>, Trap> {
        let Op::MovRef { dst, src } = op else {
            unreachable_op!("op_movref: unexpected op")
        };
        let v = unsafe { *regs.add(*src as usize) };
        self.heap.retain(v);
        let old = self.cur_regs[*dst as usize];
        self.cur_regs[*dst as usize] = v;
        self.heap.release(old);
        Ok(Flow::Next(pc + 1))
    }

    pub(super) unsafe fn t_const(
        &mut self,
        op: &Op,
        regs: *mut Slot,
        pc: u32,
    ) -> Result<Flow<RootRet>, Trap> {
        let Op::Const { dst, k } = op else {
            unreachable_op!("op_const: unexpected op")
        };
        let s = self.const_slots[*k as usize];
        let is_ref = matches!(self.prog.consts[*k as usize], ConstVal::Str(_));
        if is_ref {
            self.heap.retain(s);
        }
        let old = unsafe { *regs.add(*dst as usize) };
        unsafe { *regs.add(*dst as usize) = s };
        if is_ref {
            self.heap.release(old);
        }
        Ok(Flow::Next(pc + 1))
    }

    pub(super) unsafe fn t_strcmp(
        &mut self,
        op: &Op,
        regs: *mut Slot,
        pc: u32,
    ) -> Result<Flow<RootRet>, Trap> {
        let Op::StrCmp { eq, dst, a, b } = op else {
            unreachable_op!("op_strcmp: unexpected op")
        };
        let sa = cell_of(unsafe { *regs.add(*a as usize) }).as_bytes();
        let sb = cell_of(unsafe { *regs.add(*b as usize) }).as_bytes();
        unsafe { *regs.add(*dst as usize) = Slot::bool((sa == sb) == *eq) };
        Ok(Flow::Next(pc + 1))
    }

    pub(super) unsafe fn t_conv(
        &mut self,
        op: &Op,
        regs: *mut Slot,
        pc: u32,
    ) -> Result<Flow<RootRet>, Trap> {
        let Op::Conv { dst, src, from, to } = op else {
            unreachable_op!("op_conv: unexpected op")
        };
        let v = self.convert(unsafe { *regs.add(*src as usize) }, *from, *to)?;
        unsafe { *regs.add(*dst as usize) = v };
        Ok(Flow::Next(pc + 1))
    }

    pub(super) unsafe fn t_strcodeat(
        &mut self,
        op: &Op,
        regs: *mut Slot,
        pc: u32,
    ) -> Result<Flow<RootRet>, Trap> {
        let Op::StrCodeAt { dst, s, idx } = op else {
            unreachable_op!("op_strcodeat: unexpected op")
        };
        let str_cell = cell_of(unsafe { *regs.add(*s as usize) });
        let i = unsafe { (*regs.add(*idx as usize)).i };
        // ASCII: char index == byte index (O(1)); else decode the prefix.
        let c = if str_cell.str_ascii() {
            match str_cell.as_bytes().get(i as usize) {
                Some(b) => *b as char,
                None => {
                    return Err(Trap::new(
                        TrapKind::IndexOutOfBounds,
                        format!(
                            "string index {i} out of bounds ({} bytes)",
                            str_cell.as_bytes().len()
                        ),
                    ))
                }
            }
        } else {
            let text = str_cell.as_str();
            text.chars().nth(i as usize).ok_or_else(|| {
                Trap::new(
                    TrapKind::IndexOutOfBounds,
                    format!(
                        "string index {i} out of bounds ({} chars)",
                        text.chars().count()
                    ),
                )
            })?
        };
        // the u32 codepoint, straight into the slot (the char exorcism)
        unsafe { *regs.add(*dst as usize) = Slot::int(c as u32 as i64) };
        Ok(Flow::Next(pc + 1))
    }
}
