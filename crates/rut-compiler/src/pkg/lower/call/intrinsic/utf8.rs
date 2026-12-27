//! `encode_utf8` lowered as a composition of
//! LIR ops — the inline two-pass walker. `str` is a `CellData::Str`
//! (a Rust `String`, UTF-8); the codepoint rides a plain u32 register
//! end-to-end (the char exorcism: no char intermediates, no Conv pairs).
//!
//! The walker is the codec family's encode side: the gated free function
//! `encode_utf8` (`pkg/body/call/mod.rs`) rides `emit_string_encode` — the
//! ambient-vocabulary flip retired the `str.encode` member, and this
//! module is the ONE lowering that survives it. The decode side never
//! walks: the strict `decode_utf8` and the lossy
//! `decode_utf8_lossy` answer through VM machinery (`Op::DecodeUtf8` /
//! `Nat::DecodeUtf8Lossy`) — the old inline `emit_bytes_decode` lossy
//! walker died with the `bytes.decode` member.

use super::super::super::*;
use rut_ir::ops::*;

impl<'a, 'b> Lowerer<'a, 'b> {
    // ---- immediate/register helpers ----

    fn imm_i32(&mut self, v: i64, sp: ModuleFileSpan) -> u16 {
        let d = self.new_reg(TY_I32);
        self.emit(
            Op::ConstRaw {
                dst: d,
                bits: v as u64,
            },
            sp,
        );
        d
    }
    fn imm_u32(&mut self, v: u32, sp: ModuleFileSpan) -> u16 {
        let d = self.new_reg(TY_U32);
        self.emit(
            Op::ConstRaw {
                dst: d,
                bits: v as u64,
            },
            sp,
        );
        d
    }
    fn u32_cmp(&mut self, op: CmpOp, a: u16, b: u16, sp: ModuleFileSpan) -> u16 {
        let d = self.new_reg(TY_BOOL);
        self.emit(cmpop(op, PrimTy::U32, d, a, b), sp);
        d
    }
    fn i32_cmp(&mut self, op: CmpOp, a: u16, b: u16, sp: ModuleFileSpan) -> u16 {
        let d = self.new_reg(TY_BOOL);
        self.emit(cmpop(op, PrimTy::I32, d, a, b), sp);
        d
    }
    fn u32_binop(&mut self, op: BitOp, a: u16, b: u16, sp: ModuleFileSpan) -> u16 {
        let d = self.new_reg(TY_U32);
        self.emit(bitop(op, PrimTy::U32, d, a, b), sp);
        d
    }
    fn u32_shr(&mut self, a: u16, n: u32, sp: ModuleFileSpan) -> u16 {
        let k = self.imm_u32(n, sp);
        self.u32_binop(BitOp::Shr, a, k, sp)
    }
    fn u32_and_imm(&mut self, a: u16, n: u32, sp: ModuleFileSpan) -> u16 {
        let k = self.imm_u32(n, sp);
        self.u32_binop(BitOp::And, a, k, sp)
    }
    fn u32_or_imm(&mut self, a: u16, n: u32, sp: ModuleFileSpan) -> u16 {
        let k = self.imm_u32(n, sp);
        self.u32_binop(BitOp::Or, a, k, sp)
    }
    fn inc_i32(&mut self, dst: u16, sp: ModuleFileSpan) {
        let one = self.imm_i32(1, sp);
        self.emit(arith(ArithOp::Add, PrimTy::I32, dst, dst, one), sp);
    }
    fn arr_set_u8(&mut self, arr: u16, idx: u16, val: u16, sp: ModuleFileSpan) {
        self.emit(
            Op::ArrSet {
                arr,
                idx,
                val,
                repr: self.compile.types.table().elem_of(TY_U8),
            },
            sp,
        );
    }
    fn str_code_at(&mut self, s: u16, idx: u16, sp: ModuleFileSpan) -> u16 {
        let d = self.new_reg(TY_U32);
        self.emit(Op::StrCodeAt { dst: d, s, idx }, sp);
        d
    }
    /// Write `val` at `w`, then advance `w` by one.
    fn store_byte(&mut self, out: u16, w: u16, val: u16, sp: ModuleFileSpan) {
        self.arr_set_u8(out, w, val, sp);
        self.inc_i32(w, sp);
    }

    // ---- string_encode ----

    /// `string_encode(s) -> bytes` — UTF-8 encode. Pass 1 sums the encoded
    /// length, `ArrNew` the `bytes`, pass 2 writes the octets.
    pub(crate) fn emit_string_encode(&mut self, src: u16, sp: ModuleFileSpan) -> u16 {
        let n = self.new_reg(TY_I32);
        {
            let (argv_off, argc) = self.pool_args(&[]);
            self.emit(
                Op::CallNat {
                    nat: Nat::StrLen,
                    recv: src,
                    argv_off,
                    argc,
                    dst: n,
                },
                sp,
            );
        }

        // ---- pass 1: total byte length ----
        let total = self.imm_i32(0, sp);
        let i = self.imm_i32(0, sp);
        let l_head = self.new_label();
        let l_body = self.new_label();
        let l_end = self.new_label();
        self.bind(l_head);
        let cond = self.i32_cmp(CmpOp::Lt, i, n, sp);
        self.br(cond, l_body, l_end);
        self.bind(l_body);
        let cp = self.str_code_at(src, i, sp);
        let len = self.imm_i32(1, sp);
        self.add_if_gt_u32(cp, 0x7F, len, sp);
        self.add_if_gt_u32(cp, 0x7FF, len, sp);
        self.add_if_gt_u32(cp, 0xFFFF, len, sp);
        self.emit(arith(ArithOp::Add, PrimTy::I32, total, total, len), sp);
        self.inc_i32(i, sp);
        self.jmp(l_head);
        self.bind(l_end);

        let out = self.new_reg(TY_BYTES);
        self.emit(
            Op::ArrNew {
                dst: out,
                ty: TY_BYTES,
                len: total,
            },
            sp,
        );

        // ---- pass 2: write ----
        let i2 = self.imm_i32(0, sp);
        let w = self.imm_i32(0, sp);
        let l_head2 = self.new_label();
        let l_body2 = self.new_label();
        let l_end2 = self.new_label();
        self.bind(l_head2);
        let cond2 = self.i32_cmp(CmpOp::Lt, i2, n, sp);
        self.br(cond2, l_body2, l_end2);
        self.bind(l_body2);
        let cp2 = self.str_code_at(src, i2, sp);
        self.emit_utf8_write(cp2, out, w, sp);
        self.inc_i32(i2, sp);
        self.jmp(l_head2);
        self.bind(l_end2);

        out
    }

    /// `if cp > imm { dst += 1 }` (unsigned `cp`).
    fn add_if_gt_u32(&mut self, cp: u16, imm: u32, dst: u16, sp: ModuleFileSpan) {
        let k = self.imm_u32(imm, sp);
        let gt = self.u32_cmp(CmpOp::Gt, cp, k, sp);
        let l_add = self.new_label();
        let l_skip = self.new_label();
        self.br(gt, l_add, l_skip);
        self.bind(l_add);
        self.inc_i32(dst, sp);
        self.bind(l_skip);
    }

    /// The 1–4 UTF-8 octets for scalar `cp`, written at `out[w]`, advancing
    /// `w`.
    fn emit_utf8_write(&mut self, cp: u16, out: u16, w: u16, sp: ModuleFileSpan) {
        let l_ascii = self.new_label();
        let l_check2 = self.new_label();
        let l_two = self.new_label();
        let l_check3 = self.new_label();
        let l_three = self.new_label();
        let l_four = self.new_label();
        let l_done = self.new_label();

        let k80 = self.imm_u32(0x80, sp);
        let c1 = self.u32_cmp(CmpOp::Lt, cp, k80, sp);
        self.br(c1, l_ascii, l_check2);

        self.bind(l_ascii);
        self.store_byte(out, w, cp, sp);
        self.jmp(l_done);

        self.bind(l_check2);
        let k800 = self.imm_u32(0x800, sp);
        let c2 = self.u32_cmp(CmpOp::Lt, cp, k800, sp);
        self.br(c2, l_two, l_check3);

        self.bind(l_two);
        let b0 = {
            let s = self.u32_shr(cp, 6, sp);
            self.u32_or_imm(s, 0xC0, sp)
        };
        self.store_byte(out, w, b0, sp);
        let b1 = {
            let m = self.u32_and_imm(cp, 0x3F, sp);
            self.u32_or_imm(m, 0x80, sp)
        };
        self.store_byte(out, w, b1, sp);
        self.jmp(l_done);

        self.bind(l_check3);
        let k10000 = self.imm_u32(0x10000, sp);
        let c3 = self.u32_cmp(CmpOp::Lt, cp, k10000, sp);
        self.br(c3, l_three, l_four);

        self.bind(l_three);
        let b0 = {
            let s = self.u32_shr(cp, 12, sp);
            self.u32_or_imm(s, 0xE0, sp)
        };
        self.store_byte(out, w, b0, sp);
        let b1 = {
            let s = self.u32_shr(cp, 6, sp);
            let m = self.u32_and_imm(s, 0x3F, sp);
            self.u32_or_imm(m, 0x80, sp)
        };
        self.store_byte(out, w, b1, sp);
        let b2 = {
            let m = self.u32_and_imm(cp, 0x3F, sp);
            self.u32_or_imm(m, 0x80, sp)
        };
        self.store_byte(out, w, b2, sp);
        self.jmp(l_done);

        self.bind(l_four);
        let b0 = {
            let s = self.u32_shr(cp, 18, sp);
            self.u32_or_imm(s, 0xF0, sp)
        };
        self.store_byte(out, w, b0, sp);
        let b1 = {
            let s = self.u32_shr(cp, 12, sp);
            let m = self.u32_and_imm(s, 0x3F, sp);
            self.u32_or_imm(m, 0x80, sp)
        };
        self.store_byte(out, w, b1, sp);
        let b2 = {
            let s = self.u32_shr(cp, 6, sp);
            let m = self.u32_and_imm(s, 0x3F, sp);
            self.u32_or_imm(m, 0x80, sp)
        };
        self.store_byte(out, w, b2, sp);
        let b3 = {
            let m = self.u32_and_imm(cp, 0x3F, sp);
            self.u32_or_imm(m, 0x80, sp)
        };
        self.store_byte(out, w, b3, sp);

        self.bind(l_done);
    }
}
