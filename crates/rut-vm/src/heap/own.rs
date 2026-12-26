//! Deep copy (`own`): value semantics per type kind — handles are shared,
//! aggregates are re-minted, and every ref-typed child is retained once.
use super::*;
use rut_ir::types::{TyKind, TypeTable};

impl Heap {
    /// Clone a value deeply (`own(x)`): shallow for handles —
    /// primitive fields copied, handle fields shared.
    pub fn own(&self, s: Slot, ty: TypeId, table: &TypeTable) -> Result<Slot, Trap> {
        match table.kind(ty).clone() {
            // handles: the slot IS the value (a future cell is shared,
            // never copied — one future, one state, one driver,
            // waiters share it)
            TyKind::Prim(_)
            | TyKind::Nil
            | TyKind::Fn { .. }
            | TyKind::Opt { .. }
            | TyKind::Future { .. }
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
                let CellData::Map {
                    key_ty,
                    val_ty,
                    table,
                } = &cell.data
                else {
                    unreachable!("own: the register holds a map (compiler-guaranteed)")
                };
                let table = table.borrow().clone_retaining(self);
                self.mint_map(ty, *key_ty, *val_ty, table)
            }
            TyKind::Str => {
                let cell = cell_of(s);
                self.alloc_str_slice(s, 0, cell.as_bytes().len() as u32)
            }
            TyKind::Bytes => {
                let cell = cell_of(s);
                let CellData::Array { items, .. } = &cell.data else {
                    unreachable!("own: the register holds bytes (compiler-guaranteed)")
                };
                let len = items.borrow().len() as u32;
                self.alloc_arr_slice(s, 0, len)
            }
            TyKind::Array { .. } => {
                let cell = cell_of(s);
                let CellData::Array { items, .. } = &cell.data else {
                    unreachable!("own: the register holds an array (compiler-guaranteed)")
                };
                let len = items.borrow().len() as u32;
                self.alloc_arr_slice(s, 0, len)
            }
            TyKind::Struct { fields } => {
                let cell = cell_of(s);
                let CellData::Record { fields: src } = &cell.data else {
                    unreachable!("own: the register holds a record (compiler-guaranteed)")
                };
                let srcb = src.borrow();
                let mut out = Vec::with_capacity(srcb.len());
                for (i, f) in fields.iter().enumerate() {
                    if let Some(it) = srcb.get(i) {
                        out.push(self.clone_slot(it, f.ty, table)?);
                    }
                }
                drop(srcb);
                self.alloc_record(ty, out)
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
                    unreachable!("own: the register holds a box (compiler-guaranteed)")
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
