//! The bytes natives: `b.clone()` — a materializing copy — and
//! `bytes.concat(a, b)` — the fresh owned join. Every other cell type
//! shares on binding; these two are the explicit copy escapes, and
//! both read through windows (a view's octets copy out, views
//! flatten to owned).
use super::*;

/// Is this cell a `bytes` payload — an owned `u8` array or a window
/// over one (the view read-through law)?
fn is_bytes_cell(c: &CellVal) -> bool {
    use crate::heap::ArrKind;
    match &c.data {
        CellData::Array { items, .. } => items.borrow().kind == ArrKind::U8,
        CellData::ArrView { parent, .. } => match &cell_of(*parent).data {
            CellData::Array { items, .. } => items.borrow().kind == ArrKind::U8,
            _ => false,
        },
        _ => false,
    }
}

impl Vm {
    pub(in crate::interp) fn nat_bytes_clone(
        &mut self,
        recv: Option<Reg>,
        dst: Option<Reg>,
    ) -> Result<(), Trap> {
        let cell = cell_of(self.reg(recv.unwrap()));
        if !is_bytes_cell(cell) {
            return Err(Trap::new(TrapKind::Invalid, "clone on non-bytes"));
        }
        let src = cell.bytes_copy();
        let c = self.heap.alloc_bytes(src)?;
        self.store_result(dst, c)?;
        Ok(())
    }

    /// `bytes.concat(a, b)` — the fresh owned join: concatenation
    /// materializes, both operands' window bytes copy out (views
    /// flatten to owned). recv = the first operand, args = [the
    /// second], dst = the fresh buffer.
    pub(in crate::interp) fn nat_bytes_concat(
        &mut self,
        recv: Option<Reg>,
        args: &[Reg],
        dst: Option<Reg>,
    ) -> Result<(), Trap> {
        let a = cell_of(self.reg(recv.unwrap()));
        let b = cell_of(self.reg(args[0]));
        if !is_bytes_cell(a) || !is_bytes_cell(b) {
            return Err(Trap::new(TrapKind::Invalid, "concat on non-bytes"));
        }
        // the materializing join: both cells' window octets copy out
        // (the same read-through the host crossing runs)
        let mut out = a.bytes_copy();
        out.extend_from_slice(&b.bytes_copy());
        let c = self.heap.alloc_bytes(out)?;
        self.store_result(dst, c)?;
        Ok(())
    }

    /// `decode_utf8_lossy(b) -> str` — the lossy decode: invalid octets
    /// yield U+FFFD (the old `bytes.decode` member's behavior under the
    /// explicit, import-gated name; the strict decode rides
    /// `Op::DecodeUtf8`, which needs the error channel a nat cannot
    /// carry). recv = the bytes, no args.
    pub(in crate::interp) fn nat_decode_utf8_lossy(
        &mut self,
        recv: Option<Reg>,
        dst: Option<Reg>,
    ) -> Result<(), Trap> {
        let cell = cell_of(self.reg(recv.unwrap()));
        if !is_bytes_cell(cell) {
            return Err(Trap::new(TrapKind::Invalid, "decode on non-bytes"));
        }
        let src = cell.bytes_copy();
        let c = self
            .heap
            .alloc_str(String::from_utf8_lossy(&src).into_owned())?;
        self.store_result(dst, c)?;
        Ok(())
    }
}
