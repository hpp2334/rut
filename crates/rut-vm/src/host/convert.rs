//! The host boundary's conversion: a raw slot ↔ the tagged [`Value`], and
//! a [`Value`] → slot under a callee's declared type.
//!
//! `slot_to_value` is the decode (the positional read `Ret for Value` and
//! the host call doors share); `value_in` is the encode — the one place a
//! host-shaped value is marshaled onto the heap under a declared type, so a
//! kind mismatch is a trap naming both sides (the rut module's signatures
//! were already checked against the crossing rule at compile time, so this
//! only fires when the EMBEDDER passes the wrong shape).

use super::Value;
use crate::engine::{fits, opt_payload, Vm};
use crate::heap::{cell_of, CellData, Heap, Slot};
use rut_ir::program::Program;
use rut_ir::types::{PrimTy, TyKind, TypeId};

pub fn slot_to_value(v: Slot, ty: TypeId, prog: &Program, heap: &Heap) -> Value {
    match prog.types.kind(ty) {
        TyKind::Prim(PrimTy::F32) | TyKind::Prim(PrimTy::F64) => Value::F64(unsafe { v.f }),
        TyKind::Prim(PrimTy::Bool) => Value::Bool(v.as_bool()),
        TyKind::Prim(_) | TyKind::Nil => Value::I64(unsafe { v.i }),
        TyKind::Str => Value::Str(cell_of(v).as_str().to_string()),
        // bytes is the one sequence that crosses
        TyKind::Bytes => Value::Bytes(cell_of(v).bytes_copy()),
        // an `opaque` box crosses as its handle: the handle owns a fresh
        // arena reference; the pending slot reference is released by the
        // caller
        TyKind::Opaque => {
            let p = unsafe { v.r };
            debug_assert!(!p.is_null(), "opaque slot without a cell");
            Value::Opaque(heap.opaque_handle(p))
        }
        // `?T` crosses NIL-FLATTENED:
        // the null slot IS absence (`Value::Nil` — nil is the one absence,
        // the zero value for a nullable is `ConstRaw 0`), and a
        // some-slot decodes its payload as T through the ONE reader
        // (`opt_payload`, L4b — the downcast alias answers its held
        // slot, a one-field record its field 0). A
        // legitimately-absent value and a soft failure are told apart by
        // the err channel beside them, never by a second nil.
        TyKind::Opt { elem } => {
            if unsafe { v.r.is_null() } {
                Value::Nil
            } else {
                slot_to_value(
                    opt_payload(v).unwrap_or_else(|_| {
                        unreachable!("opt slot without a payload box (verifier)")
                    }),
                    *elem,
                    prog,
                    heap,
                )
            }
        }
        // tuples cross field-by-field
        TyKind::Struct { fields } => {
            let cell = cell_of(v);
            let mut out = Vec::with_capacity(fields.len());
            if let CellData::Record { fields: slots } = &cell.data {
                let sb = slots.borrow();
                for (i, f) in fields.iter().enumerate() {
                    if let Some(sv) = sb.get(i) {
                        out.push(slot_to_value(sv, f.ty, prog, heap));
                    }
                }
            }
            Value::Tuple(out)
        }
        // an async frame is engine machinery, never host surface — the
        // crossing rule refuses it at the join, so the engine never
        // decodes one here (the conservative fallback, never a tuple
        // decode of engine state)
        TyKind::AsyncFrame { .. } => {
            debug_assert!(false, "an engine frame never crosses the host boundary");
            Value::I64(unsafe { v.i })
        }
        _ => Value::I64(unsafe { v.i }),
    }
}

fn value_kind_name(v: &Value) -> &'static str {
    v.kind_name()
}

/// Host [`Value`] → slot under the callee's declared param type —
/// always a declared row (`Vm::call` reads the offer's own param rows;
/// there is no untyped parameter left).
pub fn value_in(vm: &mut Vm, v: &Value, ty: TypeId) -> Result<Slot, String> {
    Ok(match (v, vm.program().types.kind(ty).clone()) {
        (Value::Nil, TyKind::Nil)
        | (Value::I64(0), TyKind::Nil) // `return;` crosses as a zero word
        | (Value::Nil, TyKind::Prim(_)) => Slot::int(0),
        // nil binds a `?T` parameter as the null slot (the flat
        // representation; the zero — there is no `Value::Opt`,
        // so nil is the one shape the flat arm needs).
        (Value::Nil, TyKind::Opt { .. }) => Slot::null(),
        // a non-nil payload re-enters BOXED under `?T` (the host-side
        // `T → ?T` funnel): the host's payload value arrives unboxed, and
        // `alloc_opt_value` makes the slot honest again.
        (v, TyKind::Opt { elem }) => {
            let inner = value_in(vm, v, elem).map_err(|m| format!("payload: {m}"))?;
            vm.heap().alloc_opt_value(ty, inner).map_err(|t| t.msg)?
        }
        (Value::I64(n), TyKind::Prim(p)) => {
            if !fits(*n, p) {
                return Err(format!("`{n}` does not fit `{}`", vm.program().type_name(ty)));
            }
            Slot::int(*n)
        }
        (Value::F64(f), TyKind::Prim(PrimTy::F32)) => Slot::float(*f as f32 as f64),
        (Value::F64(f), TyKind::Prim(PrimTy::F64)) => Slot::float(*f),
        (Value::Bool(b), TyKind::Prim(PrimTy::Bool)) => Slot::bool(*b),
        (Value::Tuple(parts), TyKind::Struct { fields }) => {
            if parts.len() != fields.len() {
                return Err(format!(
                    "tuple arity {}: {} fields expected",
                    parts.len(),
                    fields.len()
                ));
            }
            let mut slots = Vec::with_capacity(parts.len());
            for (i, p) in parts.iter().enumerate() {
                let fty = fields[i].ty;
                slots.push(value_in(vm, p, fty).map_err(|m| format!("field {i}: {m}"))?);
            }
            let c = vm
                .heap()
                .alloc_record_zeroed(ty, fields.len())
                .map_err(|t| t.msg)?;
            if let CellData::Record { fields: fs } = &cell_of(c).data {
                for (i, sv) in slots.iter().enumerate() {
                    fs.borrow_mut().set(i, *sv);
                }
            }
            c
        }
        (Value::Str(s), TyKind::Str) => vm.heap().alloc_str(s.clone()).map_err(|t| t.msg)?,
        (Value::Bytes(b), TyKind::Bytes) => {
            vm.heap().alloc_bytes(b.clone()).map_err(|t| t.msg)?
        }
        (Value::Opaque(h), TyKind::Opaque) => {
            // the handle's word IS a store slot (the tagged entry
            // pointer, nmap-hostvals P2) — the retain routes to the
            // entry's rc, the parameter register owns its reference
            let s = Slot { r: h.ptr() };
            debug_assert!(
                crate::heap::store::is_entry(s),
                "Value::Opaque carrying a non-store word"
            );
            vm.heap().retain(s); // the parameter register owns its reference
            s
        }
        // an async frame is engine machinery, never host surface — the
        // record-cell law's refuse side (frames never cross)
        (_, TyKind::AsyncFrame { .. }) => {
            return Err(format!(
                "`{}` is an engine frame — frames never cross the host boundary",
                vm.program().type_name(ty)
            ))
        }
        (v, _) => {
            return Err(format!(
                "is `{}`, `{}` expected",
                value_kind_name(v),
                vm.program().type_name(ty)
            ))
        }
    })
}
