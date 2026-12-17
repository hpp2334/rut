//! The bytes natives: `bytes.concat(a, b)` — the fresh owned join.
//! Every other cell
//! type shares on binding; concat is the ONE explicit materializer
//! (the ambient-vocabulary flip retired the `b.clone()` member with
//! it — bytes is immutable in the language, so the copy escape was
//! meaningless). Concat reads through windows (a view's octets copy
//! out, views flatten to owned).
use super::*;

impl Vm {
    /// `bytes.concat(a, b)` — the fresh owned join: concatenation
    /// materializes, both operands' window bytes copy out (views
    /// flatten to owned). recv = the first operand, args = [the
    /// second], dst = the fresh buffer.
    pub(in crate::engine) fn nat_bytes_concat(
        &mut self,
        recv: Option<Reg>,
        args: &[Reg],
        dst: Option<Reg>,
    ) -> Result<(), Trap> {
        let a = cell_of(self.reg(recv.unwrap()));
        let b = cell_of(self.reg(args[0]));
        // both registers are the `bytes` spelling (the gate's
        // `BytesConcat` row) — an owned u8 array or a window over one;
        // the copy reads through both
        let mut out = a.bytes_copy();
        out.extend_from_slice(&b.bytes_copy());
        let c = self.heap().alloc_bytes(out)?;
        self.store_result(dst, c)?;
        Ok(())
    }

    /// `decode_utf8_lossy(b) -> str` — the lossy decode: invalid octets
    /// yield U+FFFD (the old `bytes.decode` member's behavior under the
    /// explicit, import-gated name; the strict decode rides
    /// `Op::DecodeUtf8`, which needs the error channel a nat cannot
    /// carry). recv = the bytes, no args.
    pub(in crate::engine) fn nat_decode_utf8_lossy(
        &mut self,
        recv: Option<Reg>,
        dst: Option<Reg>,
    ) -> Result<(), Trap> {
        let cell = cell_of(self.reg(recv.unwrap()));
        // the receiver is the `bytes` spelling (the gate's
        // `DecodeUtf8Lossy` row) — the copy reads through windows
        let src = cell.bytes_copy();
        let c = self
            .heap()
            .alloc_str(String::from_utf8_lossy(&src).into_owned())?;
        self.store_result(dst, c)?;
        Ok(())
    }
}
