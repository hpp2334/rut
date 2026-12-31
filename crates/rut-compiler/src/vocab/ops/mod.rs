//! Non-executable semantic operation vocabulary. The old executable
//! `Op`/table/scalar layers are gone: typed IR is the only semantic IR
//! and the compiler's wasm backend lowers it directly.

pub(crate) use nat::Nat;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Intrinsic {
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
