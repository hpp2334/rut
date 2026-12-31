use super::kind::{RutType, TyKind};
use super::prim::{PrimTy, TypeId};
use super::table::{TypeTable, BOOT_LEN};
use crate::vocab::Name;
use rut_ast::sym;
use rut_ast::IdentId;

pub(crate) const TY_NIL: TypeId = TypeId(0);
pub(crate) const TY_U8: TypeId = TypeId(1);
pub(crate) const TY_U16: TypeId = TypeId(2);
pub(crate) const TY_U32: TypeId = TypeId(3);
pub(crate) const TY_U64: TypeId = TypeId(4);
pub(crate) const TY_I8: TypeId = TypeId(5);
pub(crate) const TY_I16: TypeId = TypeId(6);
pub(crate) const TY_I32: TypeId = TypeId(7);
pub(crate) const TY_I64: TypeId = TypeId(8);
pub(crate) const TY_F32: TypeId = TypeId(9);
pub(crate) const TY_F64: TypeId = TypeId(10);
pub(crate) const TY_BOOL: TypeId = TypeId(11);
pub(crate) const TY_STR: TypeId = TypeId(12);
pub(crate) const TY_OPAQUE: TypeId = TypeId(13);
/// immutable binary buffer
pub(crate) const TY_BYTES: TypeId = TypeId(14);
/// the `?string` answer lane (the legal-host-returns phase): the boot row
/// `Opt { elem: TY_STR }` a `.d.rut` `-> ?string` return maps to — the id
/// the registry's `Option<String>` binding verifies against.
pub(crate) const TY_OPT_STR: TypeId = TypeId(15);
/// the `?bytes` answer lane (the legal-host-returns phase): `Opt { elem: TY_BYTES }`.
pub(crate) const TY_OPT_BYTES: TypeId = TypeId(16);
/// the `?opaque` answer lane (the legal-host-returns phase): `Opt { elem: TY_OPAQUE }`.
pub(crate) const TY_OPT_OPAQUE: TypeId = TypeId(17);
/// the poison type — the row an unresolvable type annotation mints
/// (the tykind-err lane). Boot ids are positional: rows append, and
/// the crossing `?T` lanes append right after it.
pub(crate) const TY_ERR: TypeId = TypeId(18);
/// The crossing `?T` lanes (the one-lane-table law): the boot row
/// `Opt { elem: TY_<PRIM> }` that a source- or host-spelled `?T` over
/// a crossing elem answers — appended after the poison row, in the
/// primitive order (`CROSSING_ELEMS`'s first eleven).
pub(crate) const TY_OPT_U8: TypeId = TypeId(19);
pub(crate) const TY_OPT_U16: TypeId = TypeId(20);
pub(crate) const TY_OPT_U32: TypeId = TypeId(21);
pub(crate) const TY_OPT_U64: TypeId = TypeId(22);
pub(crate) const TY_OPT_I8: TypeId = TypeId(23);
pub(crate) const TY_OPT_I16: TypeId = TypeId(24);
pub(crate) const TY_OPT_I32: TypeId = TypeId(25);
pub(crate) const TY_OPT_I64: TypeId = TypeId(26);
pub(crate) const TY_OPT_F32: TypeId = TypeId(27);
pub(crate) const TY_OPT_F64: TypeId = TypeId(28);
pub(crate) const TY_OPT_BOOL: TypeId = TypeId(29);

impl TypeTable {
    /// The boot table: the shared boot rows, positional ids — rows
    /// append, `BOOT_LEN` is the count — and nothing else. The ONE
    /// constructor of [`TypeTable`]: a program's table is born with
    /// these rows and grows only by push/intern, each new id final at
    /// the mint.
    pub(crate) fn boot() -> TypeTable {
        TypeTable { rows: boot_rows() }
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
            kind,
        })
    };
    push(sym::NIL, "nil", TyKind::Nil);
    push(sym::U8, "uint8", TyKind::Prim(PrimTy::U8));
    push(sym::U16, "uint16", TyKind::Prim(PrimTy::U16));
    push(sym::U32, "uint32", TyKind::Prim(PrimTy::U32));
    push(sym::U64, "uint64", TyKind::Prim(PrimTy::U64));
    push(sym::I8, "int8", TyKind::Prim(PrimTy::I8));
    push(sym::I16, "int16", TyKind::Prim(PrimTy::I16));
    push(sym::I32, "int32", TyKind::Prim(PrimTy::I32));
    push(sym::I64, "int64", TyKind::Prim(PrimTy::I64));
    push(sym::F32, "float32", TyKind::Prim(PrimTy::F32));
    push(sym::F64, "float64", TyKind::Prim(PrimTy::F64));
    push(sym::BOOL, "boolean", TyKind::Prim(PrimTy::Bool));
    push(sym::STR, "string", TyKind::Str);
    push(sym::OPAQUE, "opaque", TyKind::Opaque);
    push(sym::BYTES, "bytes", TyKind::Bytes);
    // the host-answer optionals (the legal-host-returns phase): REAL
    // crossing rows — `?string`/`?bytes`/`?opaque` cross back
    // nil-flattened (the optionals law, the read direction
    // always promised). The decl surface's `-> ?T` spellings map to
    // the CONSTS above (the driver's answer table), and the registry's
    // `Option<T>` SIG shares them, so the boot join verifies the
    // pair by identity. The row names are the elem's own symbol; a
    // diagnostic that needs the `?` shape names it from the CONST.
    push(sym::OPT_STR, "?string", TyKind::Opt { elem: TY_STR });
    push(sym::OPT_BYTES, "?bytes", TyKind::Opt { elem: TY_BYTES });
    push(sym::OPT_OPAQUE, "?opaque", TyKind::Opt { elem: TY_OPAQUE });
    // the poison type (the tykind-err lane) — boot ids are positional,
    // rows append: the crossing `?T` lanes follow it
    push(sym::ERR, "<err>", TyKind::Err);
    // the crossing `?T` lanes (the one-lane-table law): `?T` over a
    // crossing elem answers its boot row — appended in the primitive
    // order (`CROSSING_ELEMS`'s first eleven). The three answer rows
    // above are the same law's string/bytes/opaque lanes; the row names
    // are the elem's own symbol with the `?` spelling.
    push(sym::OPT_U8, "?uint8", TyKind::Opt { elem: TY_U8 });
    push(sym::OPT_U16, "?uint16", TyKind::Opt { elem: TY_U16 });
    push(sym::OPT_U32, "?uint32", TyKind::Opt { elem: TY_U32 });
    push(sym::OPT_U64, "?uint64", TyKind::Opt { elem: TY_U64 });
    push(sym::OPT_I8, "?int8", TyKind::Opt { elem: TY_I8 });
    push(sym::OPT_I16, "?int16", TyKind::Opt { elem: TY_I16 });
    push(sym::OPT_I32, "?int32", TyKind::Opt { elem: TY_I32 });
    push(sym::OPT_I64, "?int64", TyKind::Opt { elem: TY_I64 });
    push(sym::OPT_F32, "?float32", TyKind::Opt { elem: TY_F32 });
    push(sym::OPT_F64, "?float64", TyKind::Opt { elem: TY_F64 });
    push(sym::OPT_BOOL, "?boolean", TyKind::Opt { elem: TY_BOOL });
    rows
}

/// The crossing elements — the ONE list `?T` has a lane for. `nil` has
/// no `?nil` row.
pub(crate) const CROSSING_ELEMS: [TypeId; 14] = [
    TY_U8, TY_U16, TY_U32, TY_U64, TY_I8, TY_I16, TY_I32, TY_I64, TY_F32, TY_F64, TY_BOOL, TY_STR,
    TY_BYTES, TY_OPAQUE,
];
/// `OPT_ROWS[i]` is `?CROSSING_ELEMS[i]`'s boot row.
pub(crate) const OPT_ROWS: [TypeId; 14] = [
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
pub(crate) const fn opt_row(elem: TypeId) -> Option<TypeId> {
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
