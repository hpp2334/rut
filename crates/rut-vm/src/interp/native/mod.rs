//! `CallNat` natives, split by domain: `str.rs` holds
//! the string/formatting natives, `array.rs` the sequence
//! length/window/push/pop, `bytes.rs` the buffer copy + join, and
//! `core_host.rs` the engine's built-in host package (`core`'s stateful
//! surface: the trace snapshot, the weak side cell, the cx token, the
//! disposal token).
use super::*;

mod array;
mod bytes;
pub(super) mod core_host;
mod map;
mod str;
mod trace;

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
        let prog = std::rc::Rc::clone(&self.prog);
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
            Nat::TableNew
            | Nat::TablePut
            | Nat::TableGet
            | Nat::TableHas
            | Nat::TableRemove
            | Nat::TableLen
            | Nat::TableEntries => self.call_map_nat(nat, recv, args, dst),
            // The trace family moved behind the `core_host` rows (the
            // engine is a host pkg): the compiler emits the host call,
            // never a native. These arms are unreachable vocabulary
            // retained only until the op table drops them.
            Nat::CaptureTrace
            | Nat::TraceLen
            | Nat::TraceName
            | Nat::TraceLine
            | Nat::TraceCol
            | Nat::TraceRender => Err(Trap::new(
                TrapKind::Invalid,
                "the trace natives are `core_host` rows now — the compiler emits the host call",
            )),
        }
    }

    /// Read operand register `i` (the natives take `&self` for this).
    pub(super) fn reg(&self, i: Reg) -> Slot {
        self.cur_regs[i as usize]
    }
}
