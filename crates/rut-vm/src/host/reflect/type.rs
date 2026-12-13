//! Type-side reflect rows: kind, name, fields, members, elem, key, and val.
use crate::engine::Vm;
use crate::heap::{OpaqueRef, Slot, Trap};
use rut_ir::types::{FieldVis, TypeId, TY_U32};

use super::kind_code;

pub(super) fn reflect_type_kind_row(vm: &mut Vm, t: u32) -> Result<i32, Trap> {
    let t = TypeId::from_bits(t);
    Ok(kind_code(vm, t))
}

pub(super) fn reflect_type_name_row(vm: &mut Vm, t: u32) -> Result<String, Trap> {
    let t = TypeId::from_bits(t);
    Ok(vm.prog.type_name(t).to_string())
}

fn data_fields(vm: &mut Vm, t: TypeId) -> Option<Vec<rut_ir::types::FieldInfo>> {
    match vm.prog.types.kind(t) {
        rut_ir::types::TyKind::Struct { fields } => Some(fields.clone()),
        // an async frame is engine machinery — never reflect surface
        rut_ir::types::TyKind::AsyncFrame { .. } => None,
        _ => None,
    }
}

pub(super) fn reflect_type_field_count_row(vm: &mut Vm, t: u32) -> Result<i32, Trap> {
    let t = TypeId::from_bits(t);
    Ok(data_fields(vm, t).map(|f| f.len() as i32).unwrap_or(0))
}

pub(super) fn reflect_type_field_name_row(vm: &mut Vm, t: u32, i: i32) -> Result<String, Trap> {
    let t = TypeId::from_bits(t);
    // the out-of-range contract: a negative index (like an index past
    // the end) is the miss — "" — never a clamp to field 0
    if i < 0 {
        return Ok(String::new());
    }
    let Some(fields) = data_fields(vm, t) else {
        return Ok(String::new());
    };
    match fields.get(i as usize) {
        Some(f) => Ok(vm.prog.interner.name(f.name).to_string()),
        None => Ok(String::new()),
    }
}

pub(super) fn reflect_type_field_type_row(
    vm: &mut Vm,
    t: u32,
    i: i32,
) -> Result<Option<OpaqueRef>, Trap> {
    let t = TypeId::from_bits(t);
    // negative (like out of range) is the miss — nil, never field 0
    if i < 0 {
        return Ok(None);
    }
    let Some(fields) = data_fields(vm, t) else {
        return Ok(None);
    };
    match fields.get(i as usize) {
        Some(f) => {
            let boxed = vm.seal_opaque(Slot::int(f.ty.as_bits() as i64), TY_U32)?;
            Ok(Some(boxed))
        }
        None => Ok(None),
    }
}

pub(super) fn reflect_type_field_visible_row(vm: &mut Vm, t: u32, i: i32) -> Result<bool, Trap> {
    let t = TypeId::from_bits(t);
    // negative (like out of range) is the miss — false, never field 0
    if i < 0 {
        return Ok(false);
    }
    let Some(fields) = data_fields(vm, t) else {
        return Ok(false);
    };
    Ok(fields
        .get(i as usize)
        .map(|f| f.vis == FieldVis::Pub)
        .unwrap_or(false))
}

fn enum_members(vm: &mut Vm, t: TypeId) -> Option<Vec<(rut_ir::IdentId, i64)>> {
    match vm.prog.types.kind(t) {
        rut_ir::types::TyKind::Enum { members } => Some(members.clone()),
        _ => None,
    }
}

pub(super) fn reflect_type_member_count_row(vm: &mut Vm, t: u32) -> Result<i32, Trap> {
    let t = TypeId::from_bits(t);
    Ok(enum_members(vm, t).map(|m| m.len() as i32).unwrap_or(0))
}

pub(super) fn reflect_type_member_name_row(vm: &mut Vm, t: u32, i: i32) -> Result<String, Trap> {
    let t = TypeId::from_bits(t);
    // negative (like out of range) is the miss — "", never member 0
    if i < 0 {
        return Ok(String::new());
    }
    let Some(members) = enum_members(vm, t) else {
        return Ok(String::new());
    };
    match members.get(i as usize) {
        Some((name, _)) => Ok(vm.prog.interner.name(*name).to_string()),
        None => Ok(String::new()),
    }
}

pub(super) fn reflect_type_elem_row(vm: &mut Vm, t: u32) -> Result<Option<OpaqueRef>, Trap> {
    let t = TypeId::from_bits(t);
    let elem = match vm.prog.types.kind(t) {
        rut_ir::types::TyKind::Opt { elem } | rut_ir::types::TyKind::Array { elem } => *elem,
        _ => return Ok(None),
    };
    let boxed = vm.seal_opaque(Slot::int(elem.as_bits() as i64), TY_U32)?;
    Ok(Some(boxed))
}

pub(super) fn reflect_type_key_type_row(vm: &mut Vm, t: u32) -> Result<Option<OpaqueRef>, Trap> {
    let t = TypeId::from_bits(t);
    let key = match vm.prog.types.kind(t) {
        rut_ir::types::TyKind::Map { key, .. } => *key,
        _ => return Ok(None),
    };
    let boxed = vm.seal_opaque(Slot::int(key.as_bits() as i64), TY_U32)?;
    Ok(Some(boxed))
}

pub(super) fn reflect_type_val_type_row(vm: &mut Vm, t: u32) -> Result<Option<OpaqueRef>, Trap> {
    let t = TypeId::from_bits(t);
    let val = match vm.prog.types.kind(t) {
        rut_ir::types::TyKind::Map { val, .. } => *val,
        _ => return Ok(None),
    };
    let boxed = vm.seal_opaque(Slot::int(val.as_bits() as i64), TY_U32)?;
    Ok(Some(boxed))
}
