use super::cursor::{Dec, Enc};
use crate::sym::IdentId;
use crate::types::{FieldInfo, FieldVis, PrimTy, TyKind, TypeId};

pub(super) fn encode_kind(e: &mut Enc, k: &TyKind) {
    match k {
        TyKind::Nil => e.u8(0),
        TyKind::Prim(p) => {
            e.u8(1);
            e.u8(match p {
                PrimTy::U8 => 0,
                PrimTy::U16 => 1,
                PrimTy::U32 => 2,
                PrimTy::U64 => 3,
                PrimTy::I8 => 4,
                PrimTy::I16 => 5,
                PrimTy::I32 => 6,
                PrimTy::I64 => 7,
                PrimTy::F32 => 8,
                PrimTy::F64 => 9,
                PrimTy::Bool => 10,
            });
        }
        TyKind::Str => e.u8(2),
        TyKind::Bytes => e.u8(12),
        TyKind::Array { elem } => {
            e.u8(4);
            e.u32(elem.as_bits());
        }
        TyKind::Map { key, val } => {
            e.u8(20);
            e.u32(key.as_bits());
            e.u32(val.as_bits());
        }
        TyKind::Enum { members } => {
            e.u8(5);
            e.u32(members.len() as u32);
            for (n, v) in members {
                e.u32(n.0);
                e.i64(*v);
            }
        }
        TyKind::Struct { fields } => {
            e.u8(8);
            e.u32(fields.len() as u32);
            for f in fields {
                e.u32(f.name.0);
                e.u32(f.ty.as_bits());
                e.u8(f.vis.tag());
                e.u8(f.is_const as u8);
            }
        }
        // the async frame (tag 21): the `host` poll-lane byte, then the
        // SAME per-field bytes tag 8 spells — a frame is a record cell
        TyKind::AsyncFrame { fields, host } => {
            e.u8(21);
            e.u8(*host as u8);
            e.u32(fields.len() as u32);
            for f in fields {
                e.u32(f.name.0);
                e.u32(f.ty.as_bits());
                e.u8(f.vis.tag());
                e.u8(f.is_const as u8);
            }
        }
        TyKind::IfaceObj { iface_id } => {
            e.u8(9);
            e.u32(*iface_id);
        }
        TyKind::Opaque => e.u8(10),
        TyKind::Fn { params, ret } => {
            e.u8(11);
            e.tys(params);
            e.u32(ret.as_bits());
        }
        TyKind::Opt { elem } => {
            e.u8(13);
            e.u32(elem.as_bits());
        }
        // the poison type (the tykind-err lane): a CLEAN compile never
        // mints `Err`, so this arm never fires on real artifacts — it
        // exists so the closed vocabulary encodes if a poison row ever
        // rides the wire deliberately.
        TyKind::Err => e.u8(19),
    }
}

pub(super) fn decode_kind(d: &mut Dec) -> Result<TyKind, String> {
    Ok(match d.u8()? {
        0 => TyKind::Nil,
        1 => TyKind::Prim(match d.u8()? {
            0 => PrimTy::U8,
            1 => PrimTy::U16,
            2 => PrimTy::U32,
            3 => PrimTy::U64,
            4 => PrimTy::I8,
            5 => PrimTy::I16,
            6 => PrimTy::I32,
            7 => PrimTy::I64,
            8 => PrimTy::F32,
            9 => PrimTy::F64,
            10 => PrimTy::Bool,
            t => return Err(format!("bad prim tag {t}")),
        }),
        2 => TyKind::Str,
        12 => TyKind::Bytes,
        4 => TyKind::Array {
            elem: TypeId::from_bits(d.u32()?),
        },
        20 => TyKind::Map {
            key: TypeId::from_bits(d.u32()?),
            val: TypeId::from_bits(d.u32()?),
        },
        5 => {
            let n = d.u32()? as usize;
            let mut members = Vec::with_capacity(n);
            for _ in 0..n {
                let m = IdentId(d.u32()?);
                let v = d.i64()?;
                members.push((m, v));
            }
            TyKind::Enum { members }
        }
        8 => {
            let n = d.u32()? as usize;
            let mut fields = Vec::with_capacity(n);
            for _ in 0..n {
                let name = IdentId(d.u32()?);
                let ty = TypeId::from_bits(d.u32()?);
                let vis = FieldVis::from_tag(d.u8()?)
                    .ok_or_else(|| "bad field vis tag (under a Struct row)".to_string())?;
                let is_const = match d.u8()? {
                    0 => false,
                    1 => true,
                    _ => return Err("bad field const tag (under a Struct row)".to_string()),
                };
                fields.push(FieldInfo {
                    name,
                    ty,
                    vis,
                    is_const,
                });
            }
            TyKind::Struct { fields }
        }
        // the async frame (tag 21) — the `host` poll-lane byte, then
        // tag 8's per-field bytes verbatim
        21 => {
            let host = match d.u8()? {
                0 => false,
                1 => true,
                _ => return Err("bad async-frame host tag".to_string()),
            };
            let n = d.u32()? as usize;
            let mut fields = Vec::with_capacity(n);
            for _ in 0..n {
                let name = IdentId(d.u32()?);
                let ty = TypeId::from_bits(d.u32()?);
                let vis = FieldVis::from_tag(d.u8()?)
                    .ok_or_else(|| "bad field vis tag (under an AsyncFrame row)".to_string())?;
                let is_const = match d.u8()? {
                    0 => false,
                    1 => true,
                    _ => return Err("bad field const tag (under an AsyncFrame row)".to_string()),
                };
                fields.push(FieldInfo {
                    name,
                    ty,
                    vis,
                    is_const,
                });
            }
            TyKind::AsyncFrame { fields, host }
        }
        9 => TyKind::IfaceObj { iface_id: d.u32()? },
        10 => TyKind::Opaque,
        11 => {
            let params = d.tys()?;
            let ret = TypeId::from_bits(d.u32()?);
            TyKind::Fn { params, ret }
        }
        13 => TyKind::Opt {
            elem: TypeId::from_bits(d.u32()?),
        },
        // the poison type (the tykind-err lane) — see `encode_kind`'s arm
        19 => TyKind::Err,
        t => return Err(format!("bad type kind tag {t}")),
    })
}
