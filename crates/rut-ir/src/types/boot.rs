use super::kind::{RutType, TyKind};
use super::prim::{PrimTy, TypeId};
use super::table::TypeTable;
use crate::id::{ScopeId, BOOT_SCOPE};
use crate::sym::{self, IdentId};

pub const TY_NIL: TypeId = 0;
pub const TY_U8: TypeId = 1;
pub const TY_U16: TypeId = 2;
pub const TY_U32: TypeId = 3;
pub const TY_U64: TypeId = 4;
pub const TY_I8: TypeId = 5;
pub const TY_I16: TypeId = 6;
pub const TY_I32: TypeId = 7;
pub const TY_I64: TypeId = 8;
pub const TY_F32: TypeId = 9;
pub const TY_F64: TypeId = 10;
pub const TY_BOOL: TypeId = 11;
pub const TY_STR: TypeId = 12;
pub const TY_OPAQUE: TypeId = 13;
/// immutable binary buffer
pub const TY_BYTES: TypeId = 14;
/// the `?str` answer lane (the legal-host-returns phase): the boot row
/// `Opt { elem: TY_STR }` a `.d.rut` `-> ?str` return maps to — the id
/// the registry's `Option<String>` binding verifies against.
pub const TY_OPT_STR: TypeId = 15;
/// the `?bytes` answer lane (the legal-host-returns phase): `Opt { elem: TY_BYTES }`.
pub const TY_OPT_BYTES: TypeId = 16;
/// the `?opaque` answer lane (the legal-host-returns phase): `Opt { elem: TY_OPAQUE }`.
pub const TY_OPT_OPAQUE: TypeId = 17;
/// the poison type — the row an unresolvable type annotation mints
/// (the tykind-err lane). Next free boot id, after the answer rows.
pub const TY_ERR: TypeId = 18;
/// A host payload box's runtime type as `TidOf` reports it:
/// the payload is Rust, so no rut type describes it. Type ids are type-table
/// indices, which can never reach this value — `downcast<T>` therefore
/// compares false for every `T` and yields `nil`, never a trap.
pub const HOST_BOX_TID: TypeId = u32::MAX;

impl TypeTable {
    /// Boot table (dense ids): primitives + string + Opaque/Bytes at fixed ids.
    pub fn boot() -> TypeTable {
        Self::boot_impl(false, BOOT_SCOPE)
    }

    /// Boot table whose ids are `(scope, local)` for a compiler module.
    pub fn boot_scoped(scope: ScopeId) -> TypeTable {
        Self::boot_impl(true, scope)
    }

    fn boot_impl(packed: bool, scope: ScopeId) -> TypeTable {
        let mut t = TypeTable {
            packed,
            scope,
            ..Default::default()
        };
        let mut push = |name: IdentId, kind: TyKind| {
            t.types.push(RutType { name, kind });
        };
        // boot names are well-known symbols — fixed ids, no interner needed
        push(sym::NIL, TyKind::Nil);
        push(sym::U8, TyKind::Prim(PrimTy::U8));
        push(sym::U16, TyKind::Prim(PrimTy::U16));
        push(sym::U32, TyKind::Prim(PrimTy::U32));
        push(sym::U64, TyKind::Prim(PrimTy::U64));
        push(sym::I8, TyKind::Prim(PrimTy::I8));
        push(sym::I16, TyKind::Prim(PrimTy::I16));
        push(sym::I32, TyKind::Prim(PrimTy::I32));
        push(sym::I64, TyKind::Prim(PrimTy::I64));
        push(sym::F32, TyKind::Prim(PrimTy::F32));
        push(sym::F64, TyKind::Prim(PrimTy::F64));
        push(sym::BOOL, TyKind::Prim(PrimTy::Bool));
        push(sym::STR, TyKind::Str);
        push(sym::OPAQUE, TyKind::Opaque);
        push(sym::BYTES, TyKind::Bytes);
        // the host-answer optionals (the legal-host-returns phase): REAL
        // crossing rows — `?str`/`?bytes`/`?opaque` cross back
        // nil-flattened (the optionals law, the read direction
        // always promised). The decl surface's `-> ?T` spellings map to
        // the CONSTS above (the driver's answer table), and the registry's
        // `Option<T>` SIG shares them, so the boot join verifies the
        // pair by identity. The row names are the elem's own symbol; a
        // diagnostic that needs the `?` shape names it from the CONST.
        push(sym::OPT_STR, TyKind::Opt { elem: TY_STR });
        push(sym::OPT_BYTES, TyKind::Opt { elem: TY_BYTES });
        push(sym::OPT_OPAQUE, TyKind::Opt { elem: TY_OPAQUE });
        // the poison type (the tykind-err lane): APPENDED LAST — dense
        // ids are positional, every earlier id must stay where it is
        push(sym::ERR, TyKind::Err);
        t.boot_len = t.types.len() as u32;
        t.scope_base = vec![0; scope as usize + 1];
        if packed {
            t.scope_base[scope as usize] = t.boot_len;
        }
        t
    }
}
