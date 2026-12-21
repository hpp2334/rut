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
/// (the tykind-err lane). Boot ids are positional: rows append, and
/// the crossing `?T` lanes append right after it.
pub const TY_ERR: TypeId = TypeId(18);
/// The crossing `?T` lanes (the one-lane-table law): the boot row
/// `Opt { elem: TY_<PRIM> }` that a source- or host-spelled `?T` over
/// a crossing elem answers — appended after the poison row, in the
/// primitive order (`CROSSING_ELEMS`'s first eleven).
pub const TY_OPT_U8: TypeId = TypeId(19);
pub const TY_OPT_U16: TypeId = TypeId(20);
pub const TY_OPT_U32: TypeId = TypeId(21);
pub const TY_OPT_U64: TypeId = TypeId(22);
pub const TY_OPT_I8: TypeId = TypeId(23);
pub const TY_OPT_I16: TypeId = TypeId(24);
pub const TY_OPT_I32: TypeId = TypeId(25);
pub const TY_OPT_I64: TypeId = TypeId(26);
pub const TY_OPT_F32: TypeId = TypeId(27);
pub const TY_OPT_F64: TypeId = TypeId(28);
pub const TY_OPT_BOOL: TypeId = TypeId(29);

impl TypeTable {
    /// The boot table: block 0 (the shared boot rows, positional ids
    /// — rows append, `BOOT_LEN` is the count), scope BOOT_SCOPE, no
    /// own block — a host/bootstrap lane that never interns module
    /// rows.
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

/// The shared boot rows, in id order — ids are positional, rows
/// append (the crossing `?T` lanes follow the Err poison row; every
/// earlier boot id stays where it is).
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
    // the poison type (the tykind-err lane) — boot ids are positional,
    // rows append: the crossing `?T` lanes follow it
    push(sym::ERR, "<err>", TyKind::Err);
    // the crossing `?T` lanes (the one-lane-table law): `?T` over a
    // crossing elem answers its boot row — appended in the primitive
    // order (`CROSSING_ELEMS`'s first eleven). The three answer rows
    // above are the same law's str/bytes/opaque lanes; the row names
    // are the elem's own symbol with the `?` spelling.
    push(sym::OPT_U8, "?u8", TyKind::Opt { elem: TY_U8 });
    push(sym::OPT_U16, "?u16", TyKind::Opt { elem: TY_U16 });
    push(sym::OPT_U32, "?u32", TyKind::Opt { elem: TY_U32 });
    push(sym::OPT_U64, "?u64", TyKind::Opt { elem: TY_U64 });
    push(sym::OPT_I8, "?i8", TyKind::Opt { elem: TY_I8 });
    push(sym::OPT_I16, "?i16", TyKind::Opt { elem: TY_I16 });
    push(sym::OPT_I32, "?i32", TyKind::Opt { elem: TY_I32 });
    push(sym::OPT_I64, "?i64", TyKind::Opt { elem: TY_I64 });
    push(sym::OPT_F32, "?f32", TyKind::Opt { elem: TY_F32 });
    push(sym::OPT_F64, "?f64", TyKind::Opt { elem: TY_F64 });
    push(sym::OPT_BOOL, "?bool", TyKind::Opt { elem: TY_BOOL });
    rows
}

/// The crossing elements — the ONE list `?T` has a lane for. `nil` has
/// no `?nil` row.
pub const CROSSING_ELEMS: [TypeId; 14] = [
    TY_U8, TY_U16, TY_U32, TY_U64, TY_I8, TY_I16, TY_I32, TY_I64, TY_F32, TY_F64, TY_BOOL, TY_STR,
    TY_BYTES, TY_OPAQUE,
];
/// `OPT_ROWS[i]` is `?CROSSING_ELEMS[i]`'s boot row.
pub const OPT_ROWS: [TypeId; 14] = [
    TY_OPT_U8,
    TY_OPT_U16,
    TY_OPT_U32,
    TY_OPT_U64,
    TY_OPT_I8,
    TY_OPT_I16,
    TY_OPT_I32,
    TY_OPT_I64,
    TY_OPT_F32,
    TY_OPT_F64,
    TY_OPT_BOOL,
    TY_OPT_STR,
    TY_OPT_BYTES,
    TY_OPT_OPAQUE,
];

/// The boot row of `?elem` for a crossing `elem`; `None` for every
/// other id (`nil`, an opt itself, a non-crossing row). The ONE home
/// of "`?elem`'s boot row" — the checker's `mk_opt` reads it, nothing
/// else re-spells a row.
pub const fn opt_row(elem: TypeId) -> Option<TypeId> {
    let bits = elem.as_bits();
    let mut i = 0;
    while i < CROSSING_ELEMS.len() {
        if CROSSING_ELEMS[i].as_bits() == bits {
            return Some(OPT_ROWS[i]);
        }
        i += 1;
    }
    None
}
