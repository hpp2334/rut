//! The `core::reflect` rows — the linked program's own tables, read
//! through engine host rows. No second table, no registration: every
//! row reads `prog.types`/`prog.type_name`/
//! `prog.type_impls`/`prog.ifaces`/`prog.vtables` and the heap. The
//! rows are read-only over rut values (construction mints whole values,
//! the no-zero-value law) and never widen a match: the law is exact —
//! the type id, plus the opt box (`Value::of_opt` is the one mint).
//!
//! One file per row family: `value` (the value views), `type` (the
//! type-side queries), and `dispatch` (the construction rows and the
//! dispatch door). `mod.rs` keeps the shared helpers and the registry.

mod dispatch;
mod r#type;
mod value;

use crate::engine::Vm;
use crate::heap::{cell_of, CellData, OpaqueRef, Slot, Trap, TrapKind};
use crate::host::pkg::HostPkg;
use rut_ir::types::TypeId;

/// The kind ordinal a `TyKind` maps to — the order `Kind` spells in
/// `reflect.rut` (`kind_of_code`). `Interface` is type-side only; the
/// value side resolves a seal to the payload cell's exact type first.
fn kind_code(vm: &Vm, t: TypeId) -> i32 {
    use rut_ir::types::TyKind;
    let k = vm.program().types.kind(t);
    match k {
        TyKind::Nil => 0,
        TyKind::Prim(p) => match p {
            rut_ir::types::PrimTy::Bool => 1,
            rut_ir::types::PrimTy::I8 => 2,
            rut_ir::types::PrimTy::I16 => 3,
            rut_ir::types::PrimTy::I32 => 4,
            rut_ir::types::PrimTy::I64 => 5,
            rut_ir::types::PrimTy::U8 => 6,
            rut_ir::types::PrimTy::U16 => 7,
            rut_ir::types::PrimTy::U32 => 8,
            rut_ir::types::PrimTy::U64 => 9,
            rut_ir::types::PrimTy::F32 => 10,
            rut_ir::types::PrimTy::F64 => 11,
        },
        TyKind::Str => 12,
        TyKind::Bytes => 13,
        TyKind::Opt { .. } => 14,
        TyKind::Array { .. } => 15,
        TyKind::Map { .. } => 16,
        TyKind::Enum { .. } => 17,
        TyKind::Struct { .. } => 18,
        TyKind::IfaceObj { .. } => 19,
        TyKind::Fn { .. } => 20,
        TyKind::Opaque | TyKind::Err | TyKind::Param { .. } => 21,
        // the engine machinery kind: its own code keeps the vocabulary
        // total — a future never surfaces to reflect (users cannot name
        // one), and reflect.rut's unknown-code fallback reads the code
        // as opaque machinery
        TyKind::Future { .. } => 22,
    }
}

/// The box's EFFECTIVE rut value: the payload slot plus the type the
/// read answers — the sealed spelling, resolved through an interface
/// seal to the payload cell's exact type (the same read the interface
/// receiver answers through). `Value` only ever wraps rut values (no
/// adoption: the Host half of the store never enters), so a box with
/// no rut value is the engine's bug, trapped by name.
fn effective_of(vm: &Vm, box_slot: Slot) -> Result<(Slot, TypeId), Trap> {
    let (slot, val_ty) = vm.opaque_rut_value(box_slot).ok_or_else(|| {
        Trap::new(
            TrapKind::Invalid,
            "reflect: the box holds no rut value — `Value` seals rut values only",
        )
    })?;
    let ty = if matches!(
        vm.program().types.kind(val_ty),
        rut_ir::types::TyKind::IfaceObj { .. }
    ) {
        cell_of(slot).ty
    } else {
        val_ty
    };
    Ok((slot, ty))
}

/// Seal a payload slot as a fresh box under `ty`. The entry OWNS the
/// payload's reference: a reference repr is retained here, a raw
/// payload crosses by value.
fn seal_view(vm: &Vm, payload: Slot, ty: TypeId) -> Result<OpaqueRef, Trap> {
    if vm.program().types.repr_of(ty).is_ref() {
        vm.retain(payload);
    }
    vm.seal_opaque(payload, ty)
}

/// The map cell's static halves and its table — the shared receiver
/// read, spelled locally (the map natives' helper is theirs).
type MapParts = (
    &'static TypeId,
    &'static Option<TypeId>,
    &'static std::cell::RefCell<Box<crate::heap::MapTable>>,
);

fn map_parts_of(slot: Slot) -> Result<MapParts, Trap> {
    if unsafe { slot.r }.is_null() {
        return Err(Trap::new(
            TrapKind::NilDeref,
            "reflect: the map view is nil",
        ));
    }
    match &cell_of(slot).data {
        CellData::Map {
            key_ty,
            val_ty,
            table,
        } => Ok((key_ty, val_ty, table)),
        _ => Err(Trap::new(
            TrapKind::Invalid,
            "reflect: the view is not a map",
        )),
    }
}

/// Build the engine's reflect rows — the `core_host` pkg appends them.
pub(super) fn rows(pkg: &mut HostPkg) {
    crate::pkg_fn!(pkg, ("index.rut", "reflect_value_ty"), (OpaqueRef,) -> u32, value::reflect_value_ty_row);
    crate::pkg_fn!(pkg, ("index.rut", "reflect_value_kind"), (OpaqueRef,) -> i32, value::reflect_value_kind_row);
    crate::pkg_fn!(
        pkg,
        ("index.rut", "reflect_value_field"),
        (OpaqueRef, i32) -> Option<OpaqueRef>,
        value::reflect_value_field_row
    );
    crate::pkg_fn!(
        pkg,
        ("index.rut", "reflect_value_set_field"),
        (OpaqueRef, i32, OpaqueRef) -> bool,
        value::reflect_value_set_field_row
    );
    crate::pkg_fn!(
        pkg,
        ("index.rut", "reflect_value_is_nil"),
        (OpaqueRef,) -> bool,
        value::reflect_value_is_nil_row
    );
    crate::pkg_fn!(
        pkg,
        ("index.rut", "reflect_value_unwrap"),
        (OpaqueRef,) -> Option<OpaqueRef>,
        value::reflect_value_unwrap_row
    );
    crate::pkg_fn!(
        pkg,
        ("index.rut", "reflect_value_enum_member"),
        (OpaqueRef,) -> Option<String>,
        value::reflect_value_enum_member_row
    );
    crate::pkg_fn!(
        pkg,
        ("index.rut", "reflect_value_len"),
        (OpaqueRef,) -> Option<OpaqueRef>,
        value::reflect_value_len_row
    );
    crate::pkg_fn!(
        pkg,
        ("index.rut", "reflect_value_at"),
        (OpaqueRef, i32) -> Option<OpaqueRef>,
        value::reflect_value_at_row
    );
    crate::pkg_fn!(
        pkg,
        ("index.rut", "reflect_value_entries"),
        (OpaqueRef,) -> Option<OpaqueRef>,
        value::reflect_value_entries_row
    );
    crate::pkg_fn!(
        pkg,
        ("index.rut", "reflect_value_get"),
        (OpaqueRef, u32) -> Option<OpaqueRef>,
        value::reflect_value_get_row
    );
    crate::pkg_fn!(
        pkg,
        ("index.rut", "reflect_build"),
        (u32, OpaqueRef) -> Option<OpaqueRef>,
        dispatch::reflect_build_row
    );
    crate::pkg_fn!(
        pkg,
        ("index.rut", "reflect_array"),
        (u32, OpaqueRef) -> Option<OpaqueRef>,
        dispatch::reflect_array_row
    );
    crate::pkg_fn!(
        pkg,
        ("index.rut", "reflect_map"),
        (u32, OpaqueRef) -> Option<OpaqueRef>,
        dispatch::reflect_map_row
    );
    crate::pkg_fn!(
        pkg,
        ("index.rut", "reflect_enum_member"),
        (u32, i32) -> Option<OpaqueRef>,
        dispatch::reflect_enum_member_row
    );
    crate::pkg_fn!(
        pkg,
        ("index.rut", "reflect_opt"),
        (u32, bool, OpaqueRef) -> Option<OpaqueRef>,
        dispatch::reflect_opt_row
    );
    crate::pkg_fn!(pkg, ("index.rut", "reflect_type_kind"), (u32,) -> i32, r#type::reflect_type_kind_row);
    crate::pkg_fn!(pkg, ("index.rut", "reflect_type_name"), (u32,) -> String, r#type::reflect_type_name_row);
    crate::pkg_fn!(
        pkg,
        ("index.rut", "reflect_type_field_count"),
        (u32,) -> i32,
        r#type::reflect_type_field_count_row
    );
    crate::pkg_fn!(
        pkg,
        ("index.rut", "reflect_type_field_name"),
        (u32, i32) -> String,
        r#type::reflect_type_field_name_row
    );
    crate::pkg_fn!(
        pkg,
        ("index.rut", "reflect_type_field_type"),
        (u32, i32) -> Option<OpaqueRef>,
        r#type::reflect_type_field_type_row
    );
    crate::pkg_fn!(
        pkg,
        ("index.rut", "reflect_type_field_visible"),
        (u32, i32) -> bool,
        r#type::reflect_type_field_visible_row
    );
    crate::pkg_fn!(
        pkg,
        ("index.rut", "reflect_type_member_count"),
        (u32,) -> i32,
        r#type::reflect_type_member_count_row
    );
    crate::pkg_fn!(
        pkg,
        ("index.rut", "reflect_type_member_name"),
        (u32, i32) -> String,
        r#type::reflect_type_member_name_row
    );
    crate::pkg_fn!(
        pkg,
        ("index.rut", "reflect_type_elem"),
        (u32,) -> Option<OpaqueRef>,
        r#type::reflect_type_elem_row
    );
    crate::pkg_fn!(
        pkg,
        ("index.rut", "reflect_type_key_type"),
        (u32,) -> Option<OpaqueRef>,
        r#type::reflect_type_key_type_row
    );
    crate::pkg_fn!(
        pkg,
        ("index.rut", "reflect_type_val_type"),
        (u32,) -> Option<OpaqueRef>,
        r#type::reflect_type_val_type_row
    );
    crate::pkg_fn!(
        pkg,
        ("index.rut", "reflect_dispatch"),
        (u32, u32, i32, OpaqueRef) -> Option<OpaqueRef>,
        dispatch::reflect_dispatch_row
    );
}
