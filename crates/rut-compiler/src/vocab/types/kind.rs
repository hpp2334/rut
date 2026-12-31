use super::prim::{PrimTy, TypeId};
use crate::vocab::Name;

/// The per-field visibility dial a type descriptor's rows carry
/// (`TyKind::Struct`'s fields): the declaring source's member dial,
/// stamped at collection, copied by every mirror/instantiation rebuild.
/// This is the descriptor's own spelling of the AST's `Vis` — the
/// compiler converts at its boundary. The gate reads it when the unit
/// holds no decl for the record (a used struct, a mirror instantiation):
/// `Pub` is the only dial that crosses packages, and the check is
/// STRICT equality — never the module predicate, whose `Pkg => true`
/// arm would wrongly pass `pub(pkg)` across the use door. Synthesized
/// machinery rows (tuples, capture cells) stamp
/// `Pub`: machinery has no dial, never gated.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FieldVis {
    /// `public` — usable from anywhere (a host struct stamps it at the
    /// crossing law; a plain struct keeps the field dial)
    Pub,
    /// `public(pkg)` — package-wide, no further
    Pkg,
    /// unannotated member — file-private (the default)
    Private,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FieldInfo {
    pub(crate) name: Name,
    pub(crate) ty: TypeId,
    /// the field's own dial (see [`FieldVis`]) — stamped from the
    /// declaring AST at collection, `Pub` on synthesized rows
    pub(crate) vis: FieldVis,
    /// the const field law's flag — stamped from the declaring AST at
    /// collection, `false` on synthesized rows
    pub(crate) is_const: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum TyKind {
    Nil,
    Prim(PrimTy),
    /// immutable UTF-8 string cell
    Str,
    /// immutable raw byte buffer cell (the language's binary
    /// data type); contiguous, content-compared, COW-shared like `Str`
    Bytes,
    /// heap array cell — runtime length, growable in place (the
    /// one-sequence law: `[T]` is the only sequence).
    Array {
        elem: TypeId,
    },
    /// keyed table `map<K, V>` — a reference cell like `Array`
    Map {
        key: TypeId,
        val: TypeId,
    },
    /// named-int set; members are immortal singleton cells
    Enum {
        members: Vec<(Name, i64)>,
    },
    /// struct record cell — fields stored as one slot each. THE
    /// one-record law's row: `struct` is the only user-defined record,
    /// and this kind carries every record shape the engine mints —
    /// user records, anonymous tuples, capture records, the core
    /// `DisposalContext`/`Future<T>` structs, and the
    /// member-stub shells.
    Struct {
        fields: Vec<FieldInfo>,
    },
    /// `Future<T>` — the engine's own future cell (the stackless-future
    /// law): one ref-repr cell in one of three states (cold, running,
    /// settled), composed structurally like `map<K, V>` — no generic
    /// struct, no hidden slot, no template. The engine mints and drives
    /// it; the compiler only names the row.
    Future {
        elem: TypeId,
    },
    /// trait object (`i: I`) — unsized object; the slot stores the cell handle and the
    /// cell's own type reaches the vtable
    IfaceObj {
        iface_id: u32,
        /// the interface's base name and applied type arguments —
        /// structural identity for the ledger canon and compares within
        /// one table
        base: Name,
        args: Vec<TypeId>,
    },
    /// erasure box
    Opaque,
    /// `?T` — a nil-able cell; `nil` is the null slot.
    /// Same one-slot box the old `*T` pointer was: `T → ?T` boxes, `?T → T`
    /// reads field 0 (nil check on use)
    Opt {
        elem: TypeId,
    },
    /// fn(P..) -> R — a closure value { func, captures } in one slot
    Fn {
        params: Vec<TypeId>,
        ret: TypeId,
    },
    /// a generic parameter's template placeholder row
    Param {
        name: Name,
    },
    /// the poison type (rustc's `Ty::new_error` model): the row the
    /// checker mints when a type annotation fails to resolve, so the
    /// failure is a REAL type downstream checks answer honestly instead
    /// of masquerading as a placeholder prim (the false
    /// follow-on-diagnostic bug this lane fixes). Closed vocabulary —
    /// every exhaustive match site carries a deliberate arm. Nothing in
    /// a clean compile mints it; no source spelling resolves to it (the
    /// row's name is the non-surface `"<err>"`).
    Err,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct RutType {
    pub(crate) name: Name,
    pub(crate) kind: TyKind,
}

impl TyKind {
    /// Map every embedded type id and interface id through the closures.
    pub(crate) fn map_ids(&mut self, ty: &dyn Fn(TypeId) -> TypeId, iface: &dyn Fn(u32) -> u32) {
        match self {
            TyKind::Nil
            | TyKind::Prim(_)
            | TyKind::Str
            | TyKind::Bytes
            | TyKind::Opaque
            | TyKind::Enum { .. }
            | TyKind::Param { .. }
            | TyKind::Err => {}
            TyKind::Array { elem } => *elem = ty(*elem),
            TyKind::Map { key, val } => {
                *key = ty(*key);
                *val = ty(*val);
            }
            TyKind::Opt { elem } => *elem = ty(*elem),
            TyKind::Future { elem } => *elem = ty(*elem),
            TyKind::Struct { fields } => {
                for field in fields {
                    field.ty = ty(field.ty);
                }
            }
            TyKind::IfaceObj { iface_id, args, .. } => {
                *iface_id = iface(*iface_id);
                for a in args {
                    *a = ty(*a);
                }
            }
            TyKind::Fn { params, ret } => {
                for p in params {
                    *p = ty(*p);
                }
                *ret = ty(*ret);
            }
        }
    }
}
