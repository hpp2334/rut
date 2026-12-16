//! Data-shape checks: record field access, array element ops/literals, enum
//! members, fused record construction, the record/array/opt mints, the map
//! mint and pair snapshot, the strict utf8 pair decode, and the deep copy's
//! spelling law.
use rut_ir::ops::Op;
use rut_ir::program::{FuncCode, Program};
use rut_ir::types::{Repr, TyKind, TY_U8};

use super::super::operands::{elem_repr_ok, spelling_same};

pub(super) fn check(prog: &Program, f: &FuncCode, op: &Op) -> Result<(), String> {
    match op {
        Op::EnumNew { ty, member, .. } => {
            if let TyKind::Enum { members } = prog.types.kind(*ty) {
                if *member as usize >= members.len() {
                    return Err("enum member out of range".into());
                }
            } else {
                return Err("EnumNew over a non-enum type".into());
            }
        }
        Op::GetF {
            obj, field, repr, ..
        }
        | Op::SetF {
            obj, field, repr, ..
        } => {
            let ty = f.regs[*obj as usize];
            // `p.x` auto-derefs: a pointer register's
            // field 0 is the pointee cell (a ref slot); reads
            // against a record register index the record's fields —
            // a frame is a record cell (the weave's field ops target
            // `AsyncFrame` registers directly)
            let fields = match prog.types.kind(ty) {
                TyKind::Struct { fields } | TyKind::AsyncFrame { fields, .. } => Some(fields),
                TyKind::Opt { .. } => None,
                // the async weave's driven-half field ops on a
                // future-spelled register: the register holds an
                // engine frame record the static type erases
                // (`Future<T>` is the handle, the frame is the
                // representation); the repr law below is what
                // protects RC, and the field index is checked at
                // runtime against the concrete record
                TyKind::IfaceObj { .. } => None,
                _ => None,
            };
            match fields {
                Some(fields) => {
                    let Some(fi) = fields.get(*field as usize) else {
                        return Err(format!("field index {field} out of range"));
                    };
                    // the baked repr must match the field's static type
                    // — a mismatch would mis-handle RC
                    if prog.types.repr_of(fi.ty) != *repr {
                        return Err("field access repr does not match the field type".into());
                    }
                }
                None => {
                    // pointer box: the only access is the payload
                    // slot (field 0) at the pointee's own repr —
                    // ref pointees share the cell, scalar pointees
                    // read the boxed copy
                    let elem_repr = match prog.types.kind(ty) {
                        TyKind::Opt { elem } => prog.types.repr_of(*elem),
                        // the async weave's driven-half field ops
                        // on a future-spelled register: the frame
                        // record is the representation, the index
                        // is checked at runtime against it
                        TyKind::IfaceObj { .. } => {
                            if *repr != Repr::Ref {
                                return Err("field access on a future must be a ref slot".into());
                            }
                            return Ok(());
                        }
                        _ => return Err("field access on a non-record".into()),
                    };
                    if *field != 0 || elem_repr != *repr {
                        return Err("field access on a pointer must be the payload slot".into());
                    }
                }
            }
        }
        Op::ArrGet { arr, repr, .. } | Op::ArrSet { arr, repr, .. } => {
            let ety = match prog.types.kind(f.regs[*arr as usize]) {
                TyKind::Array { elem } => *elem,
                TyKind::Bytes => TY_U8,
                _ => return Err("array op on a non-sequence register".into()),
            };
            if !elem_repr_ok(&prog.types, ety, *repr) {
                return Err("array op repr does not match the element type".into());
            }
        }
        Op::ArrGetF {
            obj, field, repr, ..
        }
        | Op::ArrSetF {
            obj, field, repr, ..
        } => {
            let ety = match prog.types.kind(f.regs[*obj as usize]) {
                // record cells: the peephole fuses frame field-array
                // ops exactly like a struct's
                TyKind::Struct { fields } | TyKind::AsyncFrame { fields, .. } => {
                    match fields.get(*field as usize) {
                        Some(fi) => match prog.types.kind(fi.ty) {
                            TyKind::Array { elem } => *elem,
                            _ => return Err("field-array op on a non-array field".into()),
                        },
                        None => return Err("field-array op field index out of range".into()),
                    }
                }
                _ => return Err("field-array op on a non-record register".into()),
            };
            if !elem_repr_ok(&prog.types, ety, *repr) {
                return Err("field-array op repr does not match the element type".into());
            }
        }
        Op::NewCell { ty, .. } => {
            // the zeroed record mint: a struct or an async frame — a
            // frame is a record cell, its fields zeroed like a struct's
            if !matches!(
                prog.types.kind(*ty),
                TyKind::Struct { .. } | TyKind::AsyncFrame { .. }
            ) {
                return Err("NewCell over a non-record type".into());
            }
        }
        Op::ArrLit { ty, .. } => {
            if !matches!(prog.types.kind(*ty), TyKind::Array { .. }) {
                return Err("ArrLit over a non-array type".into());
            }
        }
        Op::MakeOpt { ty, .. } => {
            // the body reads the nullable's element off this row
            if !matches!(prog.types.kind(*ty), TyKind::Opt { .. }) {
                return Err("MakeOpt over a non-nullable type".into());
            }
        }
        Op::MapNew { ty, cap, .. } => {
            // the mint reads `K`/`V` off the map row — the one fact the
            // body relies on
            if !matches!(prog.types.kind(*ty), TyKind::Map { .. }) {
                return Err("MapNew over a non-map type".into());
            }
            // the capacity rides an integer register (the body clamps it)
            if !matches!(
                prog.types.kind(f.regs[*cap as usize]),
                TyKind::Prim(p) if p.is_int()
            ) {
                return Err("MapNew capacity is not an integer".into());
            }
        }
        Op::MapEntries { map, ty, .. } => {
            // the body reads `K`/`V` off the map register's row and
            // stores them into a record of `ty`
            let (key, val) = match prog.types.kind(f.regs[*map as usize]) {
                TyKind::Map { key, val } => (*key, *val),
                _ => return Err("MapEntries over a non-map register".into()),
            };
            // `ty` is the `(K, V)` pair: a two-field record, `key` then
            // `val` — one spelling (two units' rows for ONE
            // instantiation compare structurally, the `MakeRecord` law)
            let fields = match prog.types.kind(*ty) {
                TyKind::Struct { fields } if fields.len() == 2 => fields,
                _ => {
                    return Err(
                        "MapEntries pair type does not match the map's key and value".into(),
                    )
                }
            };
            let same = spelling_same(&prog.types, fields[0].ty, key)
                && spelling_same(&prog.types, fields[1].ty, val);
            if !same {
                return Err("MapEntries pair type does not match the map's key and value".into());
            }
        }
        Op::DecodeUtf8 { src, ty, .. } => {
            // the bytes read-through: the register's static type is the
            // `bytes` spelling (an owned u8 array or a window over one)
            if !matches!(prog.types.kind(f.regs[*src as usize]), TyKind::Bytes) {
                return Err("decode on a non-bytes register".into());
            }
            // the two legs' `?str` ids are the tuple's own fields
            match prog.types.kind(*ty) {
                TyKind::Struct { fields } if fields.len() == 2 => {}
                _ => return Err("decode on a non-pair type".into()),
            }
        }
        Op::Own { src, ty, .. } => {
            // the register and the op's type name the same value shape:
            // one spelling (`spelling_same`, the layout law), or the
            // one cross-spelling emission — `bytes.from`'s `bytes`
            // spelling over a `[u8]` register (the one-sequence law: a
            // bytes cell IS a u8 array, so both spellings copy through
            // the same octets)
            let reg_ty = f.regs[*src as usize];
            let same = reg_ty == *ty
                || spelling_same(&prog.types, reg_ty, *ty)
                || matches!(
                    (prog.types.kind(reg_ty), prog.types.kind(*ty)),
                    (TyKind::Array { elem }, TyKind::Bytes) if *elem == TY_U8
                );
            if !same {
                return Err("Own over a type the register does not hold".into());
            }
        }
        Op::MakeRecord {
            ty, argv_off, argc, ..
        } => {
            let vals = &f.argv[*argv_off as usize..*argv_off as usize + *argc as usize];
            match prog.types.kind(*ty) {
                TyKind::Struct { fields } => {
                    if vals.len() != fields.len() {
                        return Err("MakeRecord value count does not match the field count".into());
                    }
                    for (i, &v) in vals.iter().enumerate() {
                        // the register's type and the field's type may
                        // be two units' rows for ONE instantiation (a
                        // wrapper construction crosses: the consumer
                        // mints the record over the owner's claimed
                        // row) — the layout law compares the SPELLING
                        // (name + kind), never two units' dense ids.
                        // The kind comparison is STRUCTURAL: a Debug
                        // render embeds the nested rows' own dense ids
                        // (two synthesized rows for one `Fn` spelling
                        // differ in `params: [141]` vs `[152]` while
                        // naming the same type), so the spellings are
                        // walked recursively, names all the way down
                        let reg_ty = f.regs[v as usize];
                        let same = reg_ty == fields[i].ty
                            || spelling_same(&prog.types, reg_ty, fields[i].ty);
                        if !same {
                            return Err(
                                "MakeRecord value type does not match the field type".into()
                            );
                        }
                    }
                }
                _ => return Err("MakeRecord over a non-record type".into()),
            }
        }
        Op::ArrNew { .. } => {}
        // only this family's ops are routed here (the dispatcher is
        // exhaustive over `Op`)
        _ => {}
    }
    Ok(())
}
