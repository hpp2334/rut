//! `CallNat` natives, split by domain: `str.rs` holds
//! the string/formatting natives, `array.rs` the sequence
//! length/window/push/pop, `bytes.rs` the buffer copy + join. The trace
//! snapshot and the engine's built-in host rows now live with their host
//! ring homes (`engine::trace`, `host::builtin`).
use super::*;

mod array;
mod bytes;
mod float;
mod future;
pub(crate) mod map;
mod str;

impl Vm {
    // ---- natives (named things are natives, not ops) ----

    pub(super) fn call_nat(
        &mut self,
        nat: Nat,
        recv: Reg,
        argv_off: u32,
        argc: u16,
        dst: Reg,
    ) -> Result<(), Trap> {
        let prog = self.code().program_rc();
        let args = self.cur_argv(&prog, argv_off, argc);
        let (recv, dst) = (reg_opt(recv), reg_opt(dst));
        match nat {
            Nat::ArrLen => self.nat_arr_len(recv, dst),
            Nat::ArrPush => self.nat_arr_push(recv, args, dst),
            Nat::ArrPop => self.nat_arr_pop(recv, dst),
            Nat::Str
            | Nat::StrFromCode
            | Nat::Concat
            | Nat::StrLen
            | Nat::StrJoin
            | Nat::StrSlice
            | Nat::StrStartsWith => self.call_str_nat(nat, recv, args, dst),
            Nat::ArrSlice => self.nat_arr_slice(recv, args, dst),
            Nat::BytesConcat => self.nat_bytes_concat(recv, args, dst),
            Nat::DecodeUtf8Lossy => self.nat_decode_utf8_lossy(recv, dst),
            Nat::TablePut | Nat::TableGet | Nat::TableHas | Nat::TableRemove | Nat::TableLen => {
                self.call_map_nat(nat, recv, args, dst)
            }
            // the future vocabulary — the launcher rows' lowerings
            // (launch, abort, sleep, race2, race_all, completer, resolve)
            Nat::FutureLaunch
            | Nat::FutureAbort
            | Nat::Sleep
            | Nat::Race2
            | Nat::RaceAll
            | Nat::CompleterNew
            | Nat::CompleterResolve => self.call_future_nat(nat, recv, args, dst),
            // the float math surface — the f64 rows and their f32 twins
            // (the float primitives' own member surface; the width
            // rides the nat)
            Nat::F64Sqrt
            | Nat::F64Floor
            | Nat::F64Ceil
            | Nat::F64Round
            | Nat::F64Trunc
            | Nat::F64Exp
            | Nat::F64Ln
            | Nat::F64Log2
            | Nat::F64Log10
            | Nat::F64Sin
            | Nat::F64Cos
            | Nat::F64Tan
            | Nat::F64Asin
            | Nat::F64Acos
            | Nat::F64Atan
            | Nat::F64Sinh
            | Nat::F64Cosh
            | Nat::F64Tanh
            | Nat::F64Pow
            | Nat::F64Atan2
            | Nat::F64Hypot
            | Nat::F64Copysign
            | Nat::F64Fma
            | Nat::F64Abs
            | Nat::F64Min
            | Nat::F64Max
            | Nat::F64Signum
            | Nat::F32Sqrt
            | Nat::F32Floor
            | Nat::F32Ceil
            | Nat::F32Round
            | Nat::F32Trunc
            | Nat::F32Exp
            | Nat::F32Ln
            | Nat::F32Log2
            | Nat::F32Log10
            | Nat::F32Sin
            | Nat::F32Cos
            | Nat::F32Tan
            | Nat::F32Asin
            | Nat::F32Acos
            | Nat::F32Atan
            | Nat::F32Sinh
            | Nat::F32Cosh
            | Nat::F32Tanh
            | Nat::F32Pow
            | Nat::F32Atan2
            | Nat::F32Hypot
            | Nat::F32Copysign
            | Nat::F32Fma
            | Nat::F32Abs
            | Nat::F32Min
            | Nat::F32Max
            | Nat::F32Signum => self.call_float_nat(nat, recv, args, dst),
            // The trace family moved behind the engine's `builtin` rows:
            // the compiler emits the host call, never a native — the
            // compiler's native gate refuses the vocabulary, so no
            // compiled program dispatches here. The variants stay in the
            // enum only because nat tags are positional (`as u8` is the
            // wire encoding; v19's shift law).
            Nat::CaptureTrace
            | Nat::TraceLen
            | Nat::TraceName
            | Nat::TraceLine
            | Nat::TraceCol
            | Nat::TraceRender => unreachable!(
                "the trace natives are `builtin` rows — the native gate refuses them (compiler-guaranteed)"
            ),
        }
    }
}
