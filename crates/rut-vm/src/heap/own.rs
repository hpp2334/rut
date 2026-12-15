//! Deep copy (`own`): value semantics per type kind — handles are shared,
//! aggregates are re-minted, and every ref-typed child is retained once.
use super::*;
use rut_ir::types::{TyKind, TypeTable};

impl Heap {
    /// Clone a value deeply (`own(x)`): shallow for handles —
    /// primitive fields copied, handle fields shared.
    pub fn own(&self, s: Slot, ty: TypeId, table: &TypeTable) -> Result<Slot, Trap> {
        match table.kind(ty).clone() {
            // handles: the slot IS the value (the async future's frame
            // record is shared, never copied — one future, one state)
            TyKind::Prim(_)
            | TyKind::Nil
            | TyKind::Fn { .. }
            | TyKind::Opt { .. }
            | TyKind::Param { .. } => Ok(s),
            // the poison type (unreachable at runtime — nothing mints
            // `Err` yet, no value of it can exist): no cell semantics to
            // clone, the bare slot passes through
            TyKind::Err => Ok(s),
            // the keyed table copies value-semantically: the same keys
            // and births in a fresh cell, every stored `?V` box retained
            // (the Array law's depth — ref elements shared, the cell
            // fresh). A `replace` swaps a box rather than mutating it, so
            // sharing boxes is safe.
            TyKind::Map { .. } => {
                let cell = cell_of(s);
                if let CellData::Map {
                    key_ty,
                    val_ty,
                    table,
                } = &cell.data
                {
                    let table = table.borrow().clone_retaining(self);
                    self.mint_map(ty, *key_ty, *val_ty, table)
                } else {
                    Err(Trap::new(TrapKind::Invalid, "own: not a map"))
                }
            }
            TyKind::Str => {
                let cell = cell_of(s);
                self.alloc_str_bytes(cell.as_bytes().to_vec())
            }
            TyKind::Bytes => {
                let cell = cell_of(s);
                self.alloc_bytes(cell.bytes_copy())
            }
            TyKind::Array { elem } => {
                let cell = cell_of(s);
                if let CellData::Array { items, .. } = &cell.data {
                    let src = items.borrow();
                    // the primitive-optional store copies as raw bytes
                    // (payload + nil tags): it holds no handles, so the
                    // copy is a block memcpy — value semantics by law.
                    if let Some(p) = src.opt_kind() {
                        let n = src.len();
                        let src_block = src.block;
                        let w = p.width() + 1;
                        drop(src);
                        let dst = self.alloc_array_filled(elem, n, table)?;
                        if let CellData::Array { items: dout, .. } = &cell_of(dst).data {
                            let db = dout.borrow_mut();
                            if n > 0 {
                                unsafe {
                                    std::ptr::copy_nonoverlapping(src_block, db.block, n * w);
                                }
                            }
                        }
                        return Ok(dst);
                    }
                    let mut out = Vec::with_capacity(src.len());
                    for i in 0..src.len() {
                        if let Some(it) = src.get(i) {
                            out.push(self.clone_slot(it, elem, table)?);
                        }
                    }
                    drop(src);
                    self.alloc_array(elem, out, table)
                } else {
                    Err(Trap::new(TrapKind::Invalid, "own: not an array"))
                }
            }
            TyKind::Struct { fields } | TyKind::AsyncFrame { fields, .. } => {
                let cell = cell_of(s);
                if let CellData::Record { fields: src } = &cell.data {
                    let srcb = src.borrow();
                    let mut out = Vec::with_capacity(srcb.len());
                    for (i, f) in fields.iter().enumerate() {
                        if let Some(it) = srcb.get(i) {
                            out.push(self.clone_slot(it, f.ty, table)?);
                        }
                    }
                    drop(srcb);
                    self.alloc_record(ty, out)
                } else {
                    Err(Trap::new(TrapKind::Invalid, "own: not a record"))
                }
            }
            TyKind::Opaque => {
                // box once, share the inner handle. A host
                // payload box has no inner rut value to re-box:
                // own is a plain reference share — the box's identity and
                // its payload Drop timing are unchanged. A rut-value box
                // (a Rut store entry, P2) clones the inner and mints a
                // NEW entry — value semantics for the box identity, the
                // old anchor-cell law verbatim.
                let Some(entry) = store::store_entry(s) else {
                    return Err(Trap::new(TrapKind::Invalid, "own: not a box"));
                };
                match &entry.e {
                    store::OpaqueEntry::Host(_) => {
                        self.retain(s);
                        Ok(s)
                    }
                    store::OpaqueEntry::Rut(r) => {
                        let inner = self.clone_slot(r.slot, r.val_ty, table)?;
                        self.alloc_opaque(inner, r.val_ty)
                    }
                }
            }
            TyKind::Enum { .. } | TyKind::IfaceObj { .. } => {
                // singletons & trait refs alias one cell — own() must mint a
                // new identity; for enums that would break singleton `==`,
                // so enums share (values); trait objects have no
                // standalone own semantics in v1 beyond the cell handle.
                Ok(s)
            }
        }
    }

    fn clone_slot(&self, s: Slot, ty: TypeId, table: &TypeTable) -> Result<Slot, Trap> {
        if table.is_ref(ty) {
            self.retain(s);
        }
        Ok(s)
    }
}
