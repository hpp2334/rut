//! Typed bytecode ops. Registers are u16 indices into a
//! per-frame `Vec<Slot>`; every register has a static type in the function
//! signature; the compiler keeps every op inside its signature.
//!
//! ## Operand pools
//!
//! Ops are exactly 24 bytes (a deliberate pin — see `Op::Pad`): no
//! variant owns a heap allocation, and the stride stays off the pow2
//! collision path in the dispatch loop. The
//! variadic operand lists — call arguments, record/array/capture element
//! registers, branch tables — live in **per-function pools**
//! (`FuncCode::argv` for `Reg` lists, `FuncCode::labels` for `Label`
//! tables); the op carries an `(off, argc)` span into its owning
//! function's pool. Pools are append-only and deduplicated at build
//! time, so repeated argument shapes share one entry, and the empty
//! list is always the span `(0, 0)` (never stored). `argc` is u16
//! because a list can name at most as many registers as the u16
//! register file holds; the emitter rejects literals beyond that.
//!
//! Scalar operations are one opcode *per operation*, with the kind (int vs
//! float) in the opcode and the width in the `prim` operand — `addf`/`addi`,
//! not a generic `arith{op, ty}` the VM has to switch on. The frontend
//! resolves `prim`, so there is no `specialize` pass and no runtime `op`
//! selector ("the opcode selects the type").

pub type Reg = u16;
pub type Label = u32;

/// Sentinel for "no register" in optional operands (call `dst`, native
/// `recv`): a function's register file can never reach index u16::MAX
/// (the emitter caps it), so the value is unambiguous. Mandatory
/// operands never carry it — the compiler guarantees every mandatory
/// register index names a real register (`NOREG` names none).
pub const NOREG: Reg = u16::MAX;

/// `Option<Reg>` → sentinel (for building ops).
pub fn opt_reg(o: Option<Reg>) -> Reg {
    o.unwrap_or(NOREG)
}

/// Sentinel → `Option<Reg>` (for consuming ops).
pub fn reg_opt(r: Reg) -> Option<Reg> {
    if r == NOREG {
        None
    } else {
        Some(r)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArithOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CmpOp {
    Eq,
    Ne,
    Lt,
    Gt,
    Le,
    Ge,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BitOp {
    And,
    Or,
    Xor,
    Shl,
    Shr,
    /// wrapping `calc::wrapping_shl`: left shift
    /// truncated to the operand width — never traps, unlike `Shl`
    WrapShl,
}

/// Compiler-lowered native methods: the operations
/// the integer primitives' own `primitive` bodies declare and the frontend expands
/// inline at the method call (`x.wrapping_add(y)`) instead of calling —
/// wrapping, saturating and checked integer arithmetic. The id travels in
/// the module surface (no `FuncCode`); `rut-compiler` owns the lowering,
/// keyed off the receiver's primitive width.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Intrinsic {
    WrappingAdd,
    WrappingSub,
    WrappingMul,
    WrappingShl,
    SaturatingAdd,
    SaturatingSub,
    SaturatingMul,
    CheckedAdd,
    CheckedSub,
    CheckedMul,
}

mod nat;
mod op;
mod scalar;
mod table;
pub use nat::Nat;
pub use op::Op;
pub use scalar::{arith, bitop, cmpop, negop, wrap_arith};
pub use table::*;
