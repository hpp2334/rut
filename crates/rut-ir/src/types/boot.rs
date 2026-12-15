use super::kind::{RutType, TyKind};
use super::prim::{PrimTy, TypeId};
use super::table::{Block, TypeTable, BOOT_LEN};
use crate::id::{ScopeId, BOOT_SCOPE};
use crate::sym::{self, IdentId, Name};

pub const TY_NIL: TypeId = TypeId(0);
pub const TY_U8: TypeId = TypeId(1);
pub const TY_U16: TypeId = TypeId(2);
pub const TY_U32: TypeId = TypeId(3);
pub const TY_U64: TypeId = TypeId(4);
pub const TY_I8: TypeId = TypeId(5);
pub const TY_I16: TypeId = TypeId(6);
pub const TY_I32: TypeId = TypeId(7);
pub const TY_I64: TypeId = TypeId(8);
pub const TY_F32: TypeId = TypeId(9);
pub const TY_F64: TypeId = TypeId(10);
pub const TY_BOOL: TypeId = TypeId(11);
pub const TY_STR: TypeId = TypeId(12);
pub const TY_OPAQUE: TypeId = TypeId(13);
/// immutable binary buffer
pub const TY_BYTES: TypeId = TypeId(14);
/// the `?str` answer lane (the legal-host-returns phase): the boot row
/// `Opt { elem: TY_STR }` a `.d.rut` `-> ?str` return maps to — the id
/// the registry's `Option<String>` binding verifies against.
pub const TY_OPT_STR: TypeId = TypeId(15);
/// the `?bytes` answer lane (the legal-host-returns phase): `Opt { elem: TY_BYTES }`.
pub const TY_OPT_BYTES: TypeId = TypeId(16);
/// the `?opaque` answer lane (the legal-host-returns phase): `Opt { elem: TY_OPAQUE }`.
pub const TY_OPT_OPAQUE: TypeId = TypeId(17);
/// the poison type — the row an unresolvable type annotation mints
/// (the tykind-err lane). Next free boot id, after the answer rows.
pub const TY_ERR: TypeId = TypeId(18);
/// A host payload box's runtime type as `TidOf` reports it:
/// the payload is Rust, so no rut type describes it. The bits are
/// `pack(MAX_SCOPE, LOCAL_MASK)` — scope 4095 (`MAX_SCOPE`) is the
/// RESERVED sentinel scope, never mounted: the graph compiler guards
/// its scope allocation at that budget, so no block and no row can ever
/// sit there and every other id is unreachable from this one.
/// `downcast<T>` therefore compares false for every `T` and yields
/// `nil`, never a trap.
pub const HOST_BOX_TID: TypeId = TypeId(u32::MAX);

impl TypeTable {
    /// The boot table: block 0 (the shared boot rows, fixed ids
    /// `TypeId(0..=18)`), scope BOOT_SCOPE, no own block — a
    /// host/bootstrap lane that never interns module rows.
    pub fn boot() -> TypeTable {
        TypeTable {
            blocks: vec![Some(Block {
                rows: boot_rows(),
                seed: false,
            })],
            scope: BOOT_SCOPE,
        }
    }

    /// A compiler module's table: the boot block plus an empty own block
    /// at `scope` — every own intern appends there and spells
    /// `TypeId::pack(scope, local)`.
    pub fn new_module(scope: ScopeId) -> TypeTable {
        let mut t = Self::boot();
        if scope != BOOT_SCOPE {
            let need = scope as usize + 1;
            if t.blocks.len() < need {
                t.blocks.resize_with(need, || None);
            }
            t.blocks[scope as usize] = Some(Block {
                rows: Vec::new(),
                seed: false,
            });
        }
        t.scope = scope;
        t
    }
}

/// The shared boot rows, in id order — the Err poison row appended
/// LAST (ids are positional here: every earlier boot id must stay
/// where it is).
fn boot_rows() -> Vec<RutType> {
    let mut rows = Vec::with_capacity(BOOT_LEN as usize);
    // boot names are well-known symbols — fixed ids, the row's label is
    // the well-known table entry it is minted from
    let mut push = |id: IdentId, text: &str, kind: TyKind| {
        rows.push(RutType {
            name: Name::new(id, text),
            inst: None,
            kind,
        })
    };
    push(sym::NIL, "nil", TyKind::Nil);
    push(sym::U8, "u8", TyKind::Prim(PrimTy::U8));
    push(sym::U16, "u16", TyKind::Prim(PrimTy::U16));
    push(sym::U32, "u32", TyKind::Prim(PrimTy::U32));
    push(sym::U64, "u64", TyKind::Prim(PrimTy::U64));
    push(sym::I8, "i8", TyKind::Prim(PrimTy::I8));
    push(sym::I16, "i16", TyKind::Prim(PrimTy::I16));
    push(sym::I32, "i32", TyKind::Prim(PrimTy::I32));
    push(sym::I64, "i64", TyKind::Prim(PrimTy::I64));
    push(sym::F32, "f32", TyKind::Prim(PrimTy::F32));
    push(sym::F64, "f64", TyKind::Prim(PrimTy::F64));
    push(sym::BOOL, "bool", TyKind::Prim(PrimTy::Bool));
    push(sym::STR, "str", TyKind::Str);
    push(sym::OPAQUE, "opaque", TyKind::Opaque);
    push(sym::BYTES, "bytes", TyKind::Bytes);
    // the host-answer optionals (the legal-host-returns phase): REAL
    // crossing rows — `?str`/`?bytes`/`?opaque` cross back
    // nil-flattened (the optionals law, the read direction
    // always promised). The decl surface's `-> ?T` spellings map to
    // the CONSTS above (the driver's answer table), and the registry's
    // `Option<T>` SIG shares them, so the boot join verifies the
    // pair by identity. The row names are the elem's own symbol; a
    // diagnostic that needs the `?` shape names it from the CONST.
    push(sym::OPT_STR, "?str", TyKind::Opt { elem: TY_STR });
    push(sym::OPT_BYTES, "?bytes", TyKind::Opt { elem: TY_BYTES });
    push(sym::OPT_OPAQUE, "?opaque", TyKind::Opt { elem: TY_OPAQUE });
    // the poison type (the tykind-err lane): APPENDED LAST — boot ids
    // are positional, every earlier id must stay where it is
    push(sym::ERR, "<err>", TyKind::Err);
    rows
}
