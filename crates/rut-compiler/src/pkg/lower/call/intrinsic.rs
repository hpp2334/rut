//! Numeric primitive intrinsic method lowering.

use rut_ir::ops::*;

use super::super::*;
use crate::keyed::{NativeId, NativeShape, NativeTable};
use crate::pkg::state::TypeComposing;
use rut_ir::sym;
use rut_ir::IdentId;

mod utf8;

fn int_bounds(p: PrimTy) -> (i128, i128) {
    match p {
        PrimTy::U8 => (0, u8::MAX as i128),
        PrimTy::U16 => (0, u16::MAX as i128),
        PrimTy::U32 => (0, u32::MAX as i128),
        PrimTy::U64 => (0, u64::MAX as i128),
        PrimTy::I8 => (i8::MIN as i128, i8::MAX as i128),
        PrimTy::I16 => (i16::MIN as i128, i16::MAX as i128),
        PrimTy::I32 => (i32::MIN as i128, i32::MAX as i128),
        PrimTy::I64 => (i64::MIN as i128, i64::MAX as i128),
        _ => (0, 0),
    }
}
fn int_bits(p: PrimTy) -> i128 {
    match p {
        PrimTy::U8 | PrimTy::I8 => 8,
        PrimTy::U16 | PrimTy::I16 => 16,
        PrimTy::U32 | PrimTy::I32 => 32,
        PrimTy::U64 | PrimTy::I64 => 64,
        _ => 64,
    }
}

impl<'a, 'b> Lowerer<'a, 'b> {
    pub(crate) fn lower_numeric_method(
        &mut self,
        i: Intrinsic,
        recv_ty: TypeId,
        recv_reg: u16,
        rhs_reg: u16,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let prim = match self.compile.types.table().kind(recv_ty) {
            TyKind::Prim(p) if p.is_int() => *p,
            _ => return Err(()),
        };
        let (ty, a, b) = (recv_ty, recv_reg, rhs_reg);
        match i {
            Intrinsic::WrappingAdd | Intrinsic::WrappingSub | Intrinsic::WrappingMul => {
                let op = Self::arith_of(i);
                let dst = self.new_reg(ty);
                self.emit(wrap_arith(op, prim, dst, a, b), sp);
                Ok(ty)
            }
            Intrinsic::WrappingShl => {
                let dst = self.new_reg(ty);
                self.emit(bitop(BitOp::WrapShl, prim, dst, a, b), sp);
                Ok(ty)
            }
            Intrinsic::SaturatingAdd | Intrinsic::SaturatingSub | Intrinsic::SaturatingMul => {
                self.saturating_arith(i, ty, prim, a, b, sp)
            }
            Intrinsic::CheckedAdd | Intrinsic::CheckedSub | Intrinsic::CheckedMul => {
                self.checked_arith(i, ty, prim, a, b, sp)
            }
        }
    }

    // ---- shared helpers ----

    /// A fresh register holding the raw scalar `v` of an integer primitive.
    fn int_const(&mut self, ty: TypeId, prim: PrimTy, v: i128, sp: ModuleFileSpan) -> u16 {
        let bits = if prim.is_unsigned() {
            v as u64
        } else {
            (v as i64) as u64
        };
        let r = self.new_reg(ty);
        self.emit(Op::ConstRaw { dst: r, bits }, sp);
        r
    }

    /// `x >> (bits-1)` — the sign mask (all ones when negative, zero when
    /// not), used branchlessly for saturating clamps.
    fn sign_mask(&mut self, ty: TypeId, prim: PrimTy, x: u16, sp: ModuleFileSpan) -> u16 {
        let sh = self.int_const(ty, prim, int_bits(prim) - 1, sp);
        let r = self.new_reg(ty);
        self.emit(bitop(BitOp::Shr, prim, r, x, sh), sp);
        r
    }

    fn cmp(&mut self, op: CmpOp, prim: PrimTy, a: u16, b: u16, sp: ModuleFileSpan) -> u16 {
        let r = self.new_reg(TY_BOOL);
        self.emit(cmpop(op, prim, r, a, b), sp);
        r
    }

    // ---- overflow test on the wrapping result ----

    /// `(r, ovf)`: `r = wrap(a op b)`; `ovf` is a bool register that is true
    /// exactly when the mathematical result escapes the primitive's range.
    fn wrap_and_overflow(
        &mut self,
        op: ArithOp,
        prim: PrimTy,
        ty: TypeId,
        a: u16,
        b: u16,
        sp: ModuleFileSpan,
    ) -> (u16, u16) {
        let r = self.new_reg(ty);
        self.emit(wrap_arith(op, prim, r, a, b), sp);
        let ovf = match op {
            ArithOp::Add if prim.is_unsigned() => self.cmp(CmpOp::Lt, prim, r, a, sp),
            ArithOp::Add => {
                // overflow iff the addends share a sign with each other but
                // not with the result: ((a ^ r) & (b ^ r)) < 0
                let x1 = self.new_reg(ty);
                self.emit(
                    Op::XorI {
                        prim,
                        dst: x1,
                        a,
                        b: r,
                    },
                    sp,
                );
                let x2 = self.new_reg(ty);
                self.emit(
                    Op::XorI {
                        prim,
                        dst: x2,
                        a: b,
                        b: r,
                    },
                    sp,
                );
                let x3 = self.new_reg(ty);
                self.emit(
                    Op::AndI {
                        prim,
                        dst: x3,
                        a: x1,
                        b: x2,
                    },
                    sp,
                );
                let zero = self.int_const(ty, prim, 0, sp);
                self.cmp(CmpOp::Lt, prim, x3, zero, sp)
            }
            ArithOp::Sub if prim.is_unsigned() => self.cmp(CmpOp::Gt, prim, r, a, sp),
            ArithOp::Sub => {
                // ((a ^ b) & (a ^ r)) < 0
                let x1 = self.new_reg(ty);
                self.emit(
                    Op::XorI {
                        prim,
                        dst: x1,
                        a,
                        b,
                    },
                    sp,
                );
                let x2 = self.new_reg(ty);
                self.emit(
                    Op::XorI {
                        prim,
                        dst: x2,
                        a,
                        b: r,
                    },
                    sp,
                );
                let x3 = self.new_reg(ty);
                self.emit(
                    Op::AndI {
                        prim,
                        dst: x3,
                        a: x1,
                        b: x2,
                    },
                    sp,
                );
                let zero = self.int_const(ty, prim, 0, sp);
                self.cmp(CmpOp::Lt, prim, x3, zero, sp)
            }
            ArithOp::Mul => self.mul_overflow(prim, ty, a, b, r, sp),
            _ => unreachable!("wrap_and_overflow: bad arith op"),
        };
        (r, ovf)
    }

    /// Multiplication overflow, guarded so the division test never divides
    /// by zero (and never evaluates `MIN / -1`).
    fn mul_overflow(
        &mut self,
        prim: PrimTy,
        ty: TypeId,
        a: u16,
        b: u16,
        r: u16,
        sp: ModuleFileSpan,
    ) -> u16 {
        let zero = self.int_const(ty, prim, 0, sp);
        let ovf = self.new_reg(TY_BOOL);
        let l_zero = self.new_label();
        let l_nonzero = self.new_label();
        let l_end = self.new_label();

        let a_zero = self.cmp(CmpOp::Eq, prim, a, zero, sp);
        self.br(a_zero, l_zero, l_nonzero);
        self.bind(l_zero);
        self.emit(Op::ConstRaw { dst: ovf, bits: 0 }, sp);
        self.jmp(l_end);

        self.bind(l_nonzero);
        if prim.is_unsigned() {
            let q = self.new_reg(ty);
            self.emit(arith(ArithOp::Div, prim, q, r, a), sp);
            let neq = self.cmp(CmpOp::Ne, prim, q, b, sp);
            self.emit(Op::Mov { dst: ovf, src: neq }, sp);
        } else {
            // signed: `a == -1` needs its own case (`r / a` would overflow
            // on `MIN / -1`); there overflow is exactly `b == MIN`
            let minus1 = self.int_const(ty, prim, -1, sp);
            let a_m1 = self.cmp(CmpOp::Eq, prim, a, minus1, sp);
            let l_m1 = self.new_label();
            let l_calc = self.new_label();
            self.br(a_m1, l_m1, l_calc);
            self.bind(l_m1);
            let (imin, _) = int_bounds(prim);
            let minv = self.int_const(ty, prim, imin, sp);
            let is_min = self.cmp(CmpOp::Eq, prim, b, minv, sp);
            self.emit(
                Op::Mov {
                    dst: ovf,
                    src: is_min,
                },
                sp,
            );
            self.jmp(l_end);

            self.bind(l_calc);
            let q = self.new_reg(ty);
            self.emit(arith(ArithOp::Div, prim, q, r, a), sp);
            let neq = self.cmp(CmpOp::Ne, prim, q, b, sp);
            self.emit(Op::Mov { dst: ovf, src: neq }, sp);
        }
        self.bind(l_end);
        ovf
    }

    /// The saturated value on overflow: `MAX`/`MIN` chosen branchlessly.
    fn saturating_clamp(
        &mut self,
        op: ArithOp,
        prim: PrimTy,
        ty: TypeId,
        a: u16,
        b: u16,
        sp: ModuleFileSpan,
    ) -> u16 {
        let (imin, imax) = int_bounds(prim);
        match op {
            ArithOp::Add if prim.is_unsigned() => self.int_const(ty, prim, imax, sp),
            ArithOp::Add => {
                // positive overflow iff `a > 0`; MAX when positive else MIN
                let maxr = self.int_const(ty, prim, imax, sp);
                let mask = self.sign_mask(ty, prim, a, sp);
                let r = self.new_reg(ty);
                self.emit(
                    Op::XorI {
                        prim,
                        dst: r,
                        a: maxr,
                        b: mask,
                    },
                    sp,
                );
                r
            }
            ArithOp::Sub if prim.is_unsigned() => self.int_const(ty, prim, 0, sp),
            ArithOp::Sub => {
                // `a - b` underflows toward MIN when `b > 0`, toward MAX when
                // `b < 0`; clamp = MIN ^ (b >> w-1)
                let minr = self.int_const(ty, prim, imin, sp);
                let mask = self.sign_mask(ty, prim, b, sp);
                let r = self.new_reg(ty);
                self.emit(
                    Op::XorI {
                        prim,
                        dst: r,
                        a: minr,
                        b: mask,
                    },
                    sp,
                );
                r
            }
            ArithOp::Mul if prim.is_unsigned() => self.int_const(ty, prim, imax, sp),
            ArithOp::Mul => {
                // the product's sign comes from the operands: same sign ->
                // MAX, opposite -> MIN; s = 0 when same, ~0 when opposite
                let maxr = self.int_const(ty, prim, imax, sp);
                let ma = self.sign_mask(ty, prim, a, sp);
                let mb = self.sign_mask(ty, prim, b, sp);
                let s = self.new_reg(ty);
                self.emit(
                    Op::XorI {
                        prim,
                        dst: s,
                        a: ma,
                        b: mb,
                    },
                    sp,
                );
                let r = self.new_reg(ty);
                self.emit(
                    Op::XorI {
                        prim,
                        dst: r,
                        a: maxr,
                        b: s,
                    },
                    sp,
                );
                r
            }
            _ => unreachable!("saturating_clamp: bad arith op"),
        }
    }

    // ---- saturating / checked ----

    fn arith_of(i: Intrinsic) -> ArithOp {
        use Intrinsic::*;
        match i {
            WrappingAdd | SaturatingAdd | CheckedAdd => ArithOp::Add,
            WrappingSub | SaturatingSub | CheckedSub => ArithOp::Sub,
            _ => ArithOp::Mul,
        }
    }

    fn saturating_arith(
        &mut self,
        i: Intrinsic,
        ty: TypeId,
        prim: PrimTy,
        a: u16,
        b: u16,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let op = Self::arith_of(i);
        let (r, ovf) = self.wrap_and_overflow(op, prim, ty, a, b, sp);
        let clamp = self.saturating_clamp(op, prim, ty, a, b, sp);
        let dst = self.new_reg(ty);
        let l_sat = self.new_label();
        let l_ok = self.new_label();
        let l_end = self.new_label();
        self.br(ovf, l_sat, l_ok);
        self.bind(l_sat);
        self.emit(Op::Mov { dst, src: clamp }, sp);
        self.jmp(l_end);
        self.bind(l_ok);
        self.emit(Op::Mov { dst, src: r }, sp);
        self.bind(l_end);
        self.code.set_last_reg(dst);
        Ok(ty)
    }

    fn checked_arith(
        &mut self,
        i: Intrinsic,
        ty: TypeId,
        prim: PrimTy,
        a: u16,
        b: u16,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let op = Self::arith_of(i);
        let (r, ovf) = self.wrap_and_overflow(op, prim, ty, a, b, sp);
        // v1.1: the tuple convention — `(wrapped, ok)`, false on overflow
        let no = self.new_reg(TY_BOOL);
        self.emit(Op::ConstRaw { dst: no, bits: 0 }, sp);
        let ok = self.cmp(CmpOp::Eq, PrimTy::Bool, ovf, no, sp);
        let tty = TypeComposing::tuple(vec![ty, TY_BOOL])
            .intern(&mut self.compile.types, &mut self.compile.names);
        let dst = self.new_reg(tty);
        {
            let (argv_off, argc) = self.pool_args(&[r, ok]);
            self.emit(
                Op::MakeRecord {
                    dst,
                    ty: tty,
                    argv_off,
                    argc,
                },
                sp,
            );
        }
        self.code.set_last_reg(dst);
        Ok(tty)
    }
    #[allow(clippy::too_many_arguments)] // the call site's whole shape
    pub(crate) fn lower_engine_native(
        &mut self,
        id: NativeId,
        member: &crate::keyed::NodeKey,
        recv_reg: Option<u16>,
        args: &[u16],
        arg_tys: &[TypeId],
        ret_key: &TypeKey,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let e = NativeTable::get().entry(id).ok_or(())?;
        let fid = self.synth_engine_native(id, member, sp)?;
        let ret_ty = self.ty(ret_key)?;
        let ptys = arg_tys;
        match e.shape {
            NativeShape::SlotHost => {
                let recv = recv_reg.ok_or(())?;
                let slot = self.intrinsic_slot(recv, sp);
                let mut hp = vec![TY_OPAQUE];
                hp.extend_from_slice(ptys);
                let mut ha = vec![slot];
                ha.extend_from_slice(args);
                let out = self.intrinsic_host_call(fid, ret_ty, &ha, sp);
                self.code.set_last_reg(out);
                Ok(ret_ty)
            }
            NativeShape::Mint => {
                let payload = self.intrinsic_host_call(fid, TY_OPAQUE, &[], sp);
                let dst = self.intrinsic_mint(ret_ty, payload, sp);
                self.code.set_last_reg(dst);
                Ok(ret_ty)
            }
            NativeShape::MintFromArg => {
                let src = *args.first().ok_or(())?;
                let pty = ptys.first().copied().unwrap_or(TY_OPAQUE);
                let boxed = self.new_reg(TY_OPAQUE);
                self.emit(
                    Op::Box {
                        dst: boxed,
                        val: src,
                        ty: pty,
                    },
                    sp,
                );
                let payload = self.intrinsic_host_call(fid, TY_OPAQUE, &[boxed], sp);
                let dst = self.intrinsic_mint(ret_ty, payload, sp);
                let null = self.emit_null(sp);
                self.emit(
                    Op::MovRef {
                        dst: src,
                        src: null,
                    },
                    sp,
                );
                self.emit(
                    Op::MovRef {
                        dst: boxed,
                        src: null,
                    },
                    sp,
                );
                self.code.set_last_reg(dst);
                Ok(ret_ty)
            }
            NativeShape::SlotDowncast => {
                let recv = recv_reg.ok_or(())?;
                let slot = self.intrinsic_slot(recv, sp);
                let opt = self.intrinsic_host_call(fid, TY_OPT_OPAQUE, &[slot], sp);
                let elem = match *self.compile.types.table().kind(ret_ty) {
                    TyKind::Opt { elem } => elem,
                    _ => TY_OPAQUE,
                };
                let result = self.new_reg(ret_ty);
                let l_some = self.code.new_lab();
                let l_none = self.code.new_lab();
                let l_end = self.code.new_lab();
                let nul = self.emit_null(sp);
                let some = self.new_reg(TY_BOOL);
                self.emit(
                    Op::RefEq {
                        eq: false,
                        dst: some,
                        a: opt,
                        b: nul,
                    },
                    sp,
                );
                self.br(some, l_some, l_none);
                self.code.bind_lab(l_some);
                let boxed = self.new_reg(TY_OPAQUE);
                self.emit(
                    Op::GetF {
                        dst: boxed,
                        obj: opt,
                        field: 0,
                        repr: self.compile.types.table().repr_of(TY_OPAQUE),
                    },
                    sp,
                );
                let _ = self.lower_opaque_downcast(elem, boxed, sp)?;
                let recovered = self.code.last_reg();
                self.emit(
                    Op::MovRef {
                        dst: result,
                        src: recovered,
                    },
                    sp,
                );
                self.jmp(l_end);
                self.code.bind_lab(l_none);
                self.emit(
                    Op::ConstRaw {
                        dst: result,
                        bits: 0,
                    },
                    sp,
                );
                self.code.bind_lab(l_end);
                self.code.set_last_reg(result);
                Ok(ret_ty)
            }
            NativeShape::Free => Err(()),
        }
    }

    fn intrinsic_host_call(
        &mut self,
        fid: u32,
        ret: TypeId,
        args: &[u16],
        sp: ModuleFileSpan,
    ) -> u16 {
        let dst = self.new_reg(ret);
        let (argv_off, argc) = self.pool_args(args);
        self.emit(
            Op::Call {
                func: fid,
                argv_off,
                argc,
                dst,
            },
            sp,
        );
        dst
    }

    fn intrinsic_mint(&mut self, ty: TypeId, payload: u16, sp: ModuleFileSpan) -> u16 {
        let dst = self.new_reg(ty);
        self.emit(Op::NewCell { dst, ty }, sp);
        self.emit(
            Op::SetF {
                obj: dst,
                field: 0,
                val: payload,
                repr: Repr::Ref,
            },
            sp,
        );
        dst
    }

    fn intrinsic_slot(&mut self, recv: u16, sp: ModuleFileSpan) -> u16 {
        let dst = self.new_reg(TY_OPAQUE);
        self.emit(
            Op::GetF {
                dst,
                obj: recv,
                field: 0,
                repr: self.compile.types.table().repr_of(TY_OPAQUE),
            },
            sp,
        );
        dst
    }

    pub(crate) fn lower_intrinsic_free_id(
        &mut self,
        id: NativeId,
        type_args: &[TypeKey],
        args: &[u16],
        node_ty: &TypeKey,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let e = NativeTable::get().entry(id).ok_or(())?;
        if matches!(e.class, crate::keyed::IntrinsicClass::HostBacked) {
            return Err(());
        }
        self.lower_intrinsic_free_native(e.id, e.name, type_args, args, node_ty, sp)
    }

    fn lower_intrinsic_free_native(
        &mut self,
        _id: NativeId,
        name: IdentId,
        type_args: &[TypeKey],
        args: &[u16],
        _node_ty: &TypeKey,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let emit_nat = |this: &mut Self,
                        nat: Nat,
                        recv: u16,
                        extra: &[u16],
                        dst_ty: TypeId,
                        dst: bool,
                        sp: ModuleFileSpan|
         -> u16 {
            if dst {
                let d = this.new_reg(dst_ty);
                let (argv_off, argc) = this.pool_args(extra);
                this.emit(
                    Op::CallNat {
                        nat,
                        recv,
                        argv_off,
                        argc,
                        dst: d,
                    },
                    sp,
                );
                this.code.set_last_reg(d);
                d
            } else {
                let (argv_off, argc) = this.pool_args(extra);
                this.emit(
                    Op::CallNat {
                        nat,
                        recv,
                        argv_off,
                        argc,
                        dst: NOREG,
                    },
                    sp,
                );
                NOREG
            }
        };
        if name == sym::LAUNCH {
            let f = *args.first().ok_or(())?;
            let _ = emit_nat(self, Nat::FutureLaunch, f, &[], TY_NIL, false, sp);
            Ok(TY_NIL)
        } else if name == sym::ABORT {
            let f = *args.first().ok_or(())?;
            let _ = emit_nat(self, Nat::FutureAbort, f, &[], TY_BOOL, true, sp);
            Ok(TY_BOOL)
        } else if name == sym::SLEEP {
            let ms = *args.first().ok_or(())?;
            let fut = self.ty(&TypeKey::Future(Box::new(self.key(TY_NIL))))?;
            let _ = emit_nat(self, Nat::Sleep, ms, &[], fut, true, sp);
            Ok(fut)
        } else if name == sym::RACE2 {
            let a = *args.first().ok_or(())?;
            let b = *args.get(1).ok_or(())?;
            let fut = self.ty(&TypeKey::Future(Box::new(self.key(TY_U32))))?;
            let _ = emit_nat(self, Nat::Race2, a, &[b], fut, true, sp);
            Ok(fut)
        } else if name == sym::RACE_ALL {
            let cohort = *args.first().ok_or(())?;
            let fut = self.ty(&TypeKey::Future(Box::new(self.key(TY_U32))))?;
            let _ = emit_nat(self, Nat::RaceAll, cohort, &[], fut, true, sp);
            Ok(fut)
        } else if name == sym::COMPLETER {
            let elem = self.ty(type_args.first().ok_or(())?)?;
            let fut = self.ty(&TypeKey::Future(Box::new(self.key(elem))))?;
            let _ = emit_nat(self, Nat::CompleterNew, NOREG, &[], fut, true, sp);
            Ok(fut)
        } else if name == sym::RESOLVE {
            let f = *args.first().ok_or(())?;
            let v = *args.get(1).ok_or(())?;
            let _ = emit_nat(self, Nat::CompleterResolve, f, &[v], TY_BOOL, true, sp);
            Ok(TY_BOOL)
        } else if name == sym::PANIC {
            let msg = *args.first().ok_or(())?;
            self.emit(Op::Panic { msg }, sp);
            self.flow.set_terminated(true);
            Ok(TY_NIL)
        } else if name == sym::ENCODE_UTF8 {
            let src = *args.first().ok_or(())?;
            let dst = self.emit_string_encode(src, sp);
            self.code.set_last_reg(dst);
            Ok(TY_BYTES)
        } else if name == sym::DECODE_UTF8 {
            let src = *args.first().ok_or(())?;
            let os = self.ty(&TypeKey::Opt(Box::new(self.key(TY_STR))))?;
            let tty = self.ty(&TypeKey::Tuple(vec![self.key(os), self.key(os)]))?;
            let dst = self.new_reg(tty);
            self.emit(Op::DecodeUtf8 { dst, src, ty: tty }, sp);
            self.code.set_last_reg(dst);
            Ok(tty)
        } else if name == sym::DECODE_UTF8_LOSSY {
            let src = *args.first().ok_or(())?;
            let dst = self.new_reg(TY_STR);
            let (argv_off, argc) = self.pool_args(&[]);
            self.emit(
                Op::CallNat {
                    nat: Nat::DecodeUtf8Lossy,
                    recv: src,
                    argv_off,
                    argc,
                    dst,
                },
                sp,
            );
            Ok(TY_STR)
        } else {
            Err(())
        }
    }
}
