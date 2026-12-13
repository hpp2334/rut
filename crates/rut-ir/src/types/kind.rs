use super::prim::{PrimTy, TypeId};
use crate::sym::IdentId;

/// The per-field visibility dial a type descriptor's rows carry
/// (`TyKind::Struct`'s fields): the declaring source's member dial,
/// stamped at collection, copied by every mirror/instantiation rebuild,
/// and riding the binary wire with the row. rut-ir has no AST dep, so
/// this is the descriptor's own spelling of the AST's `Vis` — the
/// compiler converts at its boundary. The gate reads it when the unit
/// holds no decl for the record (a used struct, a mirror instantiation):
/// `Pub` is the only dial that crosses packages, and the check is
/// STRICT equality — never the module predicate, whose `Pkg => true`
/// arm would wrongly pass `pub(pkg)` across the use door. Synthesized
/// machinery rows (asyncfn frames, tuples, capture cells, the cx
/// singleton) stamp `Pub`: machinery has no dial, never gated.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldVis {
    /// `pub` — usable from anywhere (a host struct stamps it at the
    /// crossing law; a plain struct keeps the field dial)
    Pub,
    /// `pub(pkg)` — package-wide, no further
    Pkg,
    /// `pub(super)` — the parent module's subtree
    Super,
    /// unannotated member — module-private (the default)
    Private,
}

impl FieldVis {
    /// The wire tag (one byte per field row, after the type id).
    pub(crate) fn tag(self) -> u8 {
        match self {
            FieldVis::Pub => 0,
            FieldVis::Pkg => 1,
            FieldVis::Super => 2,
            FieldVis::Private => 3,
        }
    }

    /// The wire tag's dial; a bad tag is a decode error.
    pub(crate) fn from_tag(t: u8) -> Option<FieldVis> {
        match t {
            0 => Some(FieldVis::Pub),
            1 => Some(FieldVis::Pkg),
            2 => Some(FieldVis::Super),
            3 => Some(FieldVis::Private),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct FieldInfo {
    pub name: IdentId,
    pub ty: TypeId,
    /// the field's own dial (see [`FieldVis`]) — stamped from the
    /// declaring AST at collection, `Pub` on synthesized rows
    pub vis: FieldVis,
    /// the const field law's flag — stamped from the declaring AST at
    /// collection, `false` on synthesized rows
    pub is_const: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum TyKind {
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
        members: Vec<(IdentId, i64)>,
    },
    /// struct record cell — fields stored as one slot each. THE
    /// one-record law's row: `struct` is the only user-defined record,
    /// and this kind carries every record shape the engine mints —
    /// user records, anonymous tuples, capture records, the core
    /// `RunContext`/`DisposalContext`/`Future<T>` structs, and the
    /// member-stub shells.
    Struct {
        fields: Vec<FieldInfo>,
    },
    /// an async fn's frame cell — engine machinery, never host
    /// surface. ONE kind for all five frame families (identical
    /// fixed-field layout, the law [`crate::async_frame`] spells):
    /// `#frame@<fn>` (woven and exported async fns), `#hframe@<fn>`
    /// (host async fns), `#frame@sleep`, the select/completer frames
    /// (`#frame@select2<..>`, `#frame@select_all<..>`,
    /// `#frame@completer<..>`), the `#future_frame<T>` shell view, and
    /// the `#async@<n>` block frames. The family is THIS kind, never
    /// the row's name — the `#`-names are the engine's identity
    /// vocabulary (minting, the link-time text join, display), and no
    /// consumer classifies on them. `host: true` is the host-poll lane
    /// — its state field holds the host cell, not a checkpoint
    /// singleton, and the driving loop polls it.
    AsyncFrame {
        fields: Vec<FieldInfo>,
        host: bool,
    },
    /// trait object (`i: I`) — unsized object; the slot stores the cell handle and the
    /// cell's own type reaches the vtable
    IfaceObj {
        iface_id: u32,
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
pub struct RutType {
    pub name: IdentId,
    pub kind: TyKind,
}
