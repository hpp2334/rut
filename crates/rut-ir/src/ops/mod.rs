//! Typed bytecode ops. Registers are u16 indices into a
//! per-frame `Vec<Slot>`; every register has a static type in the function
//! signature; the verifier re-checks at load.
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

mod nat;
mod op;
mod scalar;

pub use nat::{Intrinsic, Nat};
pub use op::Op;
pub use scalar::{arith, bitop, cmpop, negop, wrap_arith, ArithOp, BitOp, CmpOp};

pub type Reg = u16;
pub type Label = u32;

/// Sentinel for "no register" in optional operands (call `dst`, native
/// `recv`): a function's register file can never reach index u16::MAX
/// (the emitter caps it), so the value is unambiguous. Mandatory
/// operands never carry it — the load verifier rejects any register
/// index ≥ the file size, which `NOREG` always is.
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
