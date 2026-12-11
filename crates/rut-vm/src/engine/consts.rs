//! The scalar op codes and the untyped sentinel the op bodies share.
//!
//! Const-generic op codes for the scalar op bodies: the opcode is
//! the operation, so each specialized `addi`/`andi`/`lti`/... instantiates a
//! monomorphic body and the `match OP` folds without relying on inlining.
//! (Enums can't be const generic params on stable, hence the `i32` codes.)

use rut_core::types::TypeId;

pub(super) const IOP_ADD: i32 = 0;
pub(super) const IOP_SUB: i32 = 1;
pub(super) const IOP_MUL: i32 = 2;
pub(super) const IOP_DIV: i32 = 3;
pub(super) const IOP_MOD: i32 = 4;

pub(super) const BOP_AND: i32 = 0;
pub(super) const BOP_OR: i32 = 1;
pub(super) const BOP_XOR: i32 = 2;
pub(super) const BOP_SHL: i32 = 3;
pub(super) const BOP_SHR: i32 = 4;
pub(super) const BOP_WRAPSHL: i32 = 5;

/// Compare codes are shared by the int and float bodies (the operation is the
/// same, only the operand interpretation differs).
pub(super) const COP_EQ: i32 = 0;
pub(super) const COP_NE: i32 = 1;
pub(super) const COP_LT: i32 = 2;
pub(super) const COP_GT: i32 = 3;
pub(super) const COP_LE: i32 = 4;
pub(super) const COP_GE: i32 = 5;

pub(super) const FOP_ADD: i32 = 0;
pub(super) const FOP_SUB: i32 = 1;
pub(super) const FOP_MUL: i32 = 2;
pub(super) const FOP_DIV: i32 = 3;
pub(super) const FOP_MOD: i32 = 4;

pub(super) const TY_ANY: TypeId = u32::MAX;
