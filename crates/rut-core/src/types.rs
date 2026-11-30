//! RutType descriptors — every value's type exists at runtime;
//! kind + field tables drive `is`, dispatch, and serialization.
//! Type ids are program-global (single-module link in v1; rebase lands with multi-module linking).

pub type TypeId = u32;

use crate::id::{local_of, pack, scope_of, ScopeId, BOOT_SCOPE};
use crate::sym::{self, IdentId};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrimTy {
    U8,
    U16,
    U32,
    U64,
    I8,
    I16,
    I32,
    I64,
    F32,
    F64,
    Bool,
}

impl PrimTy {
    pub fn is_int(self) -> bool {
        !matches!(self, PrimTy::F32 | PrimTy::F64 | PrimTy::Bool)
    }
    pub fn is_float(self) -> bool {
        matches!(self, PrimTy::F32 | PrimTy::F64)
    }
    pub fn is_unsigned(self) -> bool {
        matches!(self, PrimTy::U8 | PrimTy::U16 | PrimTy::U32 | PrimTy::U64)
    }
    pub fn name(self) -> &'static str {
        match self {
            PrimTy::U8 => "u8",
            PrimTy::U16 => "u16",
            PrimTy::U32 => "u32",
            PrimTy::U64 => "u64",
            PrimTy::I8 => "i8",
            PrimTy::I16 => "i16",
            PrimTy::I32 => "i32",
            PrimTy::I64 => "i64",
            PrimTy::F32 => "f32",
            PrimTy::F64 => "f64",
            PrimTy::Bool => "bool",
        }
    }
    /// Stable wire code for the typed bytecode — the VM no
    /// longer needs the type table to execute a scalar op.
    pub fn to_u8(self) -> u8 {
        match self {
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
        }
    }
    pub fn from_u8(b: u8) -> Option<PrimTy> {
        Some(match b {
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
            _ => return None,
        })
    }

    /// Machine payload width in bytes — the primitive-optional element
    /// store's payload region rides this, as does the
    /// packed-array kind table in the VM heap.
    pub fn width(self) -> usize {
        match self {
            PrimTy::U8 | PrimTy::I8 | PrimTy::Bool => 1,
            PrimTy::U16 | PrimTy::I16 => 2,
            PrimTy::U32 | PrimTy::I32 | PrimTy::F32 => 4,
            PrimTy::U64 | PrimTy::I64 | PrimTy::F64 => 8,
        }
    }
}

/// Compact runtime representation of a value, resolved from its static
/// type at compile time and baked into ops ("the full table is
/// mechanical"). `Prim` carries the scalar machine kind, `Ref` marks a cell
/// handle needing retain/release, and `Any` is the conservative fallback
/// (untyped registers, nil, fn values).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Repr {
    Prim(PrimTy),
    Ref,
    Any,
    /// Array-element representation of a `[?prim]` backing (the
    /// primitive-optional store): the element lives in the block as a raw
    /// payload plus a nil tag — never as a cell. `ArrGet` yields a FRESH opt
    /// value (a minted one-slot cell the destination register owns);
    /// `ArrSet` takes a proper `?prim` value (cell or null) and encodes it
    /// into the raw store. No slot of this repr is retained or released by
    /// the element ops (the primitive-store tier).
    OptPrim(PrimTy),
    /// `ArrSet` form after the MakeOpt elision: `val` holds the RAW payload
    /// (the some-tag is implied by the op). The peephole folds
    /// `MakeOpt + ArrSet{OptPrim}` into this when the box feeds only the
    /// store — the box's identity is unobservable for a primitive payload
    /// (`?T == ?T` compares payloads).
    OptPrimRaw(PrimTy),
    /// `ArrGet` form after the deref fold: yields the RAW payload directly,
    /// with the nil tag trapping `NilDeref` — exactly the behavior of the
    /// `ArrGet + GetF{field 0}` pair it replaces, minus the mint.
    OptPrimLoad(PrimTy),
}

/// Wire-code bases for the opt-prim element forms: `base + PrimTy::to_u8`.
impl Repr {
    /// Wire codes for the non-primitive variants (primitive codes come from
    /// `PrimTy::to_u8`).
    pub const REF_CODE: u8 = 12;
    pub const ANY_CODE: u8 = 13;
    const OPT_PRIM_BASE: u8 = 14;
    const OPT_PRIM_RAW_BASE: u8 = 26;
    const OPT_PRIM_LOAD_BASE: u8 = 38;

    pub fn to_u8(self) -> u8 {
        match self {
            Repr::Prim(p) => p.to_u8(),
            Repr::Ref => Self::REF_CODE,
            Repr::Any => Self::ANY_CODE,
            Repr::OptPrim(p) => Self::OPT_PRIM_BASE + p.to_u8(),
            Repr::OptPrimRaw(p) => Self::OPT_PRIM_RAW_BASE + p.to_u8(),
            Repr::OptPrimLoad(p) => Self::OPT_PRIM_LOAD_BASE + p.to_u8(),
        }
    }

    pub fn from_u8(b: u8) -> Option<Repr> {
        match b {
            Self::REF_CODE => Some(Repr::Ref),
            Self::ANY_CODE => Some(Repr::Any),
            _ if (Self::OPT_PRIM_BASE..Self::OPT_PRIM_RAW_BASE).contains(&b) => {
                PrimTy::from_u8(b - Self::OPT_PRIM_BASE).map(Repr::OptPrim)
            }
            _ if (Self::OPT_PRIM_RAW_BASE..Self::OPT_PRIM_LOAD_BASE).contains(&b) => {
                PrimTy::from_u8(b - Self::OPT_PRIM_RAW_BASE).map(Repr::OptPrimRaw)
            }
            _ if b >= Self::OPT_PRIM_LOAD_BASE => {
                PrimTy::from_u8(b - Self::OPT_PRIM_LOAD_BASE).map(Repr::OptPrimLoad)
            }
            _ => PrimTy::from_u8(b).map(Repr::Prim),
        }
    }

    /// True when a slot of this representation is a retained cell handle.
    /// The opt-prim element forms are NOT: the raw store holds payloads and
    /// tags, and the ops that carry these reprs own their (non-)rc discipline
    /// explicitly.
    pub fn is_ref(self) -> bool {
        matches!(self, Repr::Ref)
    }

    /// The primitive payload of an opt-prim element form, if this is one.
    pub fn opt_prim(self) -> Option<PrimTy> {
        match self {
            Repr::OptPrim(p) | Repr::OptPrimRaw(p) | Repr::OptPrimLoad(p) => Some(p),
            _ => None,
        }
    }
}

/// The element representation an ARRAY op bakes for `elem` (the
/// primitive-store tier): a `[?prim]` backing stores raw payloads + nil
/// tags, so its element ops carry the `OptPrim` form; every other element
/// keeps the plain `repr_of` (reference payloads stay cell-backed slots).
/// The verifier checks array-op reprs against THIS resolution, and the
/// deref-fold/elision peepholes may further refine GETs to `OptPrimLoad` and
/// SETs to `OptPrimRaw` (same payload prim — the verifier accepts the
/// refinement, never a payload change).
pub fn arr_elem_repr(table: &TypeTable, elem: TypeId) -> Repr {
    // the poison element (unreachable in clean runs — nothing mints
    // `Err` yet): no array backing to resolve, the honest degrade is
    // the `Any` fallback
    if matches!(table.kind(elem), TyKind::Err) {
        return Repr::Any;
    }
    if let TyKind::Opt { elem: inner } = table.kind(elem) {
        if let TyKind::Prim(p) = table.kind(*inner) {
            return Repr::OptPrim(*p);
        }
    }
    table.repr_of(elem)
}

/// The per-field visibility dial a type descriptor's rows carry
/// (`TyKind::Data`'s fields): the declaring source's member dial,
/// stamped at collection, copied by every mirror/instantiation rebuild,
/// and riding the binary wire with the row. rut-core has no AST dep, so
/// this is the descriptor's own spelling of the AST's `Vis` — the
/// compiler converts at its boundary. The gate reads it when the unit
/// holds no decl for the record (a used class, a mirror instantiation):
/// `Pub` is the only dial that crosses packages, and the check is
/// STRICT equality — never the module predicate, whose `Pkg => true`
/// arm would wrongly pass `pub(pkg)` across the use door. Synthesized
/// machinery rows (asyncfn frames, tuples, capture cells, the cx
/// singleton) stamp `Pub`: machinery has no dial, never gated.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldVis {
    /// `pub` — usable from anywhere (struct fields stamp it AT THE
    /// STAMP: the always-pub exemption folded into the row, so a
    /// carried struct row passes without the kind at hand)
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
    pub fn tag(self) -> u8 {
        match self {
            FieldVis::Pub => 0,
            FieldVis::Pkg => 1,
            FieldVis::Super => 2,
            FieldVis::Private => 3,
        }
    }

    /// The wire tag's dial; a bad tag is a decode error.
    pub fn from_tag(t: u8) -> Option<FieldVis> {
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
    /// heap array cell — runtime length, non-growable. The
    /// growable `Vec<T>` is a rut class over it (`pouch`).
    Array {
        elem: TypeId,
    },
    /// named-int set; members are immortal singleton cells
    Enum {
        members: Vec<(IdentId, i64)>,
    },
    /// struct or class record cell — fields stored as one slot each;
    /// construction rules differ, representation does not
    Data {
        fields: Vec<FieldInfo>,
    },
    /// trait object (`i: I`) — unsized object; the slot stores the cell handle and the
    /// cell's own type reaches the vtable
    IfaceObj {
        iface_id: u32,
    },
    /// erasure box
    Opaque,
    /// engine stack-trace snapshot — the
    /// `StackTrace` builtin class's runtime type: a stateful engine
    /// snapshot with methods, never a value spelling (that is why this is
    /// a `builtin class` and not a `builtin primitive`). The cell carries
    /// the RAW captured frames; symbolication is lazy, per member access.
    Trace,
    /// the disposal drain's minted context cell — the `DisposalContext`
    /// builtin class's runtime type. The engine mints one per `dispose`
    /// call; a stateless engine cell today (empty surface), shaped to
    /// grow without touching the trait's signature. A ref-repr cell like
    /// `Trace`: assignment shares it.
    DisposalContext,
    /// `?T` — a nil-able cell; `nil` is the null slot.
    /// Same one-slot box the old `*T` pointer was: `T → ?T` boxes, `?T → T`
    /// reads field 0 (nil check on use)
    Opt {
        elem: TypeId,
    },
    /// weak reference — the `Weak<T>` builtin class's
    /// runtime type: a WeakBox side cell holding an UNRETAINED slot word
    /// to the referent, nulled when the referent dies. Generic like
    /// `Array { elem }`: interned per instantiation (`mk_weak`), no boot
    /// row. A ref type by the `is_ref` law (the box is a cell — the
    /// referent it holds is not).
    Weak {
        elem: TypeId,
    },
    /// `Future<T>` — the async handle, the `Weak<T>` shape:
    /// the CLOSED builtin class's runtime spelling, interned per
    /// instantiation (`mk_future`), no boot row. A HANDLE type, never a
    /// value's own cell: a slot of this type holds an engine-minted
    /// frame record (`#frame@..`), the way a trait-object slot held one —
    /// the hidden frame is representation, `Future<T>` is the one
    /// surface spelling. A ref type (the frame cell it names).
    Future {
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

#[derive(Clone, Debug, Default)]
pub struct TypeTable {
    pub types: Vec<RutType>,
    /// When set, NEW rows intern into the OWN scope directly
    /// (`pack(scope, dense - own_base)`), never attributed to a foreign
    /// block that happens to sit above the own block (a reseed's seed
    /// rows do exactly that). The fresh compile leaves it off — its own
    /// block is the topmost anyway.
    pub own_attribution: bool,
    /// packed-id mode (compiler): ids are `(scope, local)`; `scope_base[s]`
    /// is the dense index where scope `s`'s block starts
    pub scope_base: Vec<u32>,
    /// the scope this table interns into (packed mode)
    pub scope: ScopeId,
    /// number of shared boot types (the dense prefix)
    pub boot_len: u32,
    /// `true` while ids are `(scope, local)` (compiler); `false` when ids
    /// are dense indices (post-link / VM)
    pub packed: bool,
}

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
/// the `StackTrace` snapshot
pub const TY_STACK_TRACE: TypeId = 15;
/// the `?str` answer lane (the legal-host-returns phase): the boot row
/// `Opt { elem: TY_STR }` a `.d.rut` `-> ?str` return maps to — the id
/// the registry's `Option<String>` binding verifies against.
pub const TY_OPT_STR: TypeId = 16;
/// the `?bytes` answer lane (the legal-host-returns phase): `Opt { elem: TY_BYTES }`.
pub const TY_OPT_BYTES: TypeId = 17;
/// the `?opaque` answer lane (the legal-host-returns phase): `Opt { elem: TY_OPAQUE }`.
pub const TY_OPT_OPAQUE: TypeId = 18;
/// the `DisposalContext` builtin class (the disposal surface)
pub const TY_DISPOSAL_CONTEXT: TypeId = 19;
/// the poison type — the row an unresolvable type annotation mints
/// (the tykind-err lane). Next free boot id, after `TY_DISPOSAL_CONTEXT`.
pub const TY_ERR: TypeId = 20;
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
        push(sym::STACK_TRACE, TyKind::Trace);
        // the host-answer optionals (the legal-host-returns phase): REAL
        // crossing rows — `?str`/`?bytes`/`?opaque` cross back
        // nil-flattened (the optionals law, the read direction
        // always promised). The decl surface's `-> ?T` spellings map to
        // the CONSTS above (the driver's answer table), and the registry's
        // `Option<T>` SIG shares them, so the boot join verifies the
        // pair by identity. The row names are the elem's own symbol; a
        // diagnostic that needs the `?` shape names it from the CONST.
        push(sym::STR, TyKind::Opt { elem: TY_STR });
        push(sym::BYTES, TyKind::Opt { elem: TY_BYTES });
        push(sym::OPAQUE, TyKind::Opt { elem: TY_OPAQUE });
        // the disposal drain's context cell (the disposal surface): the
        // engine mints one per `dispose` call; nothing constructs it
        push(sym::DISPOSAL_CONTEXT, TyKind::DisposalContext);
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

    /// Dense index of an id (decodes `(scope, local)` in packed mode).
    #[inline]
    pub fn dense(&self, id: TypeId) -> u32 {
        if !self.packed {
            return id;
        }
        let base = self
            .scope_base
            .get(scope_of(id) as usize)
            .copied()
            .unwrap_or(0);
        base + local_of(id)
    }

    /// Pack a dense index into this table's id space. Handles multi-scope
    /// tables: used blocks keep the scope they were declared under.
    #[inline]
    /// The packed id for a dense index (the pub twin of `Self::id_for`,
    /// for the driver's seed-region registration).
    pub fn id_for_pub(&self, dense: u32) -> TypeId {
        self.id_for(dense)
    }

    /// [`Self::id_for_pub`] without the trap: `None` when the dense
    /// index sits below its scope's registered base (a row no registered
    /// block claims — neither door moves a base another block already
    /// registered).
    pub fn id_for_pub_checked(&self, dense: u32) -> Option<TypeId> {
        if dense < self.boot_len {
            return Some(pack(BOOT_SCOPE, dense));
        }
        let s = self.scope_of_dense(dense);
        let base = self.scope_base.get(s as usize).copied().unwrap_or(0);
        if base > dense {
            return None;
        }
        Some(pack(s, dense - base))
    }

    fn id_for(&self, dense: u32) -> TypeId {
        if !self.packed {
            return dense;
        }
        if dense < self.boot_len {
            return pack(BOOT_SCOPE, dense);
        }
        let s = self.scope_of_dense(dense);
        let base = self.scope_base.get(s as usize).copied().unwrap_or(0);
        pack(s, dense - base)
    }

    /// Which scope's block contains a non-boot dense index: the greatest
    /// registered block start `<= dense`. The OWN block wins a tie at the
    /// top base (a used block registered empty ties the own block's
    /// base, and the rows interned after it are this table's own); a
    /// query below the own block's start still answers with the foreign
    /// block it lands in.
    fn scope_of_dense(&self, dense: u32) -> ScopeId {
        if dense < self.boot_len {
            return BOOT_SCOPE;
        }
        let mut best: Option<(u32, ScopeId)> = None;
        let mut own_at_best = false;
        for s in 0..self.scope_base.len() as u32 {
            if s == BOOT_SCOPE as u32 {
                continue;
            }
            let b = self.scope_base[s as usize];
            if b > dense {
                continue;
            }
            match best {
                Some((bb, _)) if b < bb => {}
                Some((bb, _)) if b == bb => own_at_best |= s as ScopeId == self.scope,
                _ => {
                    best = Some((b, s as ScopeId));
                    own_at_best = s as ScopeId == self.scope;
                }
            }
        }
        match best {
            Some(_) if own_at_best => self.scope,
            Some((_, s)) => s,
            None => self.scope,
        }
    }

    /// Use another module's type descriptors. `blocks` gives each scope's
    /// block start as a local offset inside `descs`; the own block is moved to
    /// the end so later [`TypeTable::intern`] calls append after the uses.
    /// Must run before any own type is interned.
    ///
    /// ONE BLOCK PER SCOPE: a scope an earlier surface already registered
    /// keeps its block and its base — a later surface's re-shipped copy of it
    /// is not appended again. Every copy is the same unit's surface verbatim
    /// ("a scope number is ONE unit per walk", the law
    /// [`TypeTable::use_seed_rows`] rides), so the skipped copy adds no row
    /// this table lacks. Appending it anyway would leave a stale copy in the
    /// table that stays "registered" whenever another scope's base sits below
    /// it: `id_for` then spells its rows through THAT scope, and link maps
    /// the id past the scope's real block — a boot-time panic in `Interp::new`'s
    /// ref-register scan.
    pub fn use_block(&mut self, descs: Vec<crate::types::RutType>, blocks: &[(ScopeId, u32)]) {
        if !self.packed {
            return;
        }
        let mut order: Vec<(ScopeId, u32)> = blocks.to_vec();
        order.sort_by_key(|&(_, off)| off);
        let mut cursor = self.types.len() as u32;
        let mut next_row = 0usize;
        for (pos, &(s, off)) in order.iter().enumerate() {
            let off = off as usize;
            if off > next_row {
                // rows no block claims ride as they are (no scope registration)
                self.types.extend(descs[next_row..off].iter().cloned());
                cursor += (off - next_row) as u32;
            }
            let end = order
                .get(pos + 1)
                .map(|&(_, o)| o as usize)
                .unwrap_or(descs.len());
            next_row = end;
            // the law's skip: a scope already registered keeps its block
            // and its base — the re-shipped copy is not appended again
            let already = self.scope_base.get(s as usize).copied().unwrap_or(0) >= self.boot_len;
            if already {
                continue;
            }
            self.types.extend(descs[off..end].iter().cloned());
            let need = s as usize + 1;
            if self.scope_base.len() < need {
                self.scope_base.resize(need, 0);
            }
            self.scope_base[s as usize] = cursor;
            cursor += (end - off) as u32;
        }
        if next_row < descs.len() {
            self.types.extend(descs[next_row..].iter().cloned());
        }
        let need = self.scope as usize + 1;
        if self.scope_base.len() < need {
            self.scope_base.resize(need, 0);
        }
        self.scope_base[self.scope as usize] = self.types.len() as u32;
    }

    /// [`Self::use_block`] without the own-base tail: the seed rows a
    /// RESEED registers append after the unit's own rows already exist
    /// (the roots have compiled), so the own block's base must stay
    /// where it is — the owner's own ids spell through it.
    ///
    /// A seed block also never moves a base another block ALREADY
    /// registered. A reseed's seeds name the requester's rows, and a
    /// requester's scope often names a block this unit already carries
    /// whole (a dependency both units `use` — the requester's args spell
    /// the dep's `(scope, local)` rows). The carried block is the FULL
    /// surface copy, laid out at the exporter's own locals; the seed run
    /// is the SPARSE closure of the requested arguments (padding shells
    /// in the gaps, nothing above the highest requested local). Moving
    /// the base onto the sparse run re-spells every id of that scope
    /// through it: locals past the run's end densify out of bounds (the
    /// compile dies mid-reseed), locals inside it land on a padding
    /// shell — a silent wrong-row dispatch. Both spellings resolve to
    /// the same rows anyway — a scope number is ONE unit per walk, so
    /// every block carried under it re-ships that unit's surface
    /// verbatim — which is exactly why the sparse run is never needed
    /// where a full block stands: keep the first registration, let the
    /// seed rows append (the carried-type markers read the region) but
    /// leave the base alone.
    pub fn use_seed_rows(&mut self, descs: Vec<crate::types::RutType>, blocks: &[(ScopeId, u32)]) {
        if !self.packed {
            return;
        }
        let start = self.types.len() as u32;
        self.types.extend(descs);
        for (s, off) in blocks {
            let need = *s as usize + 1;
            if self.scope_base.len() < need {
                self.scope_base.resize(need, 0);
            }
            // an unregistered scope sits at the vec's 0 default (a
            // registered block always starts at or above the boot line);
            // those are the requester's own rows this unit never
            // imported — the one shape the seed registration exists for
            if self.scope_base[*s as usize] >= self.boot_len && self.boot_len > 0 {
                continue;
            }
            self.scope_base[*s as usize] = start + *off;
        }
    }

    /// Does this dense index sit in a REGISTERED block (the boot prefix,
    /// a used block, the seed region, or the own block)? A host module's
    /// surface appends rows WITHOUT a scope registration (`scope_base`
    /// stays 0 there), and a spelling that deduped onto such a row would
    /// mint an id resolving through the 0-base trap — a different row in
    /// every other table, and nothing at link.
    fn dense_is_registered(&self, i: u32) -> bool {
        if i < self.boot_len {
            return true;
        }
        for (s, &b) in self.scope_base.iter().enumerate() {
            if s == BOOT_SCOPE as usize || b == 0 || b > i {
                continue;
            }
            return true;
        }
        false
    }

    pub fn intern(&mut self, ty: RutType) -> TypeId {
        // structural interning for anonymous instantiations (Vec<T>, fn(..)...)
        // — names are IdentIds, so the dedup key compare is an integer compare
        let own_base = self
            .scope_base
            .get(self.scope as usize)
            .copied()
            .unwrap_or(self.boot_len);
        for (i, t) in self.types.iter().enumerate() {
            if t.name == ty.name && t.kind == ty.kind && self.dense_is_registered(i as u32) {
                // under own attribution, a hit ABOVE the own block (a
                // reseed's seed region) re-spells into the own scope:
                // the row is this unit's compilation's, and the linked
                // table appends everything from the own base upward as
                // this unit's block
                if self.own_attribution && i as u32 >= own_base {
                    return pack(self.scope, i as u32 - own_base);
                }
                return self.id_for(i as u32);
            }
        }
        let d = self.types.len() as u32;
        self.types.push(ty);
        if self.own_attribution {
            return pack(self.scope, d - own_base);
        }
        self.id_for(d)
    }

    /// Intern into THIS table's own block, never deduplicating against a
    /// used block's row: a `#param` placeholder (the generic templates'
    /// field leaves) must live in the own scope, because the template's
    /// field descriptors reference it and the unit's own compilation —
    /// splice composition included — must own the row. A used block
    /// happens to carry an equal-looking placeholder (the exporter's own
    /// template), and a plain structural hit would graft the template's
    /// fields onto a foreign block the program may never link.
    pub fn intern_own(&mut self, ty: RutType) -> TypeId {
        let own_start = self
            .scope_base
            .get(self.scope as usize)
            .copied()
            .unwrap_or(self.boot_len) as usize;
        for (i, t) in self.types.iter().enumerate().skip(own_start) {
            if t.name == ty.name && t.kind == ty.kind {
                return self.id_for(i as u32);
            }
        }
        let d = self.types.len() as u32;
        self.types.push(ty);
        if self.own_attribution {
            let own_base = self
                .scope_base
                .get(self.scope as usize)
                .copied()
                .unwrap_or(self.boot_len);
            return pack(self.scope, d - own_base);
        }
        self.id_for(d)
    }

    /// The id of the FIRST row named `name` (the engine singleton
    /// lookup — `RunContext`): None when the unit has not minted it.
    pub fn dense_id_of_name(&self, name: IdentId) -> Option<TypeId> {
        self.types
            .iter()
            .position(|t| t.name == name)
            .map(|i| self.id_for(i as u32))
    }

    /// The first REGISTERED row named `name` whose kind resolves —
    /// through THIS table — to the same structure `kind` spells. The
    /// structural-dedup door the materializer's mint-and-dedup rides
    /// (the lanes that rebuild rows by generated name): a name hit is
    /// trusted only when the row it points at RESOLVES to what the
    /// caller is building.
    ///
    /// Why the resolve check: a decoded compiled unit carries rows whose
    /// inner ids spell OTHER units' scopes (a pack-time served body
    /// names its requester's rows), and this table never registered
    /// those blocks — such an id densifies into the boot prefix and
    /// reads as an arbitrary unrelated row. The row's NAME is still the
    /// graph-level truth (`?Todo`), its locally resolvable structure is
    /// not — a name-only dedup would graft the dead structure onto the
    /// minted body (the baked repr bytes then spell the misread row).
    /// Those rows heal at the link merge; until then no pre-link reader
    /// may resolve them. A dead id fails the resolve check (out of
    /// bounds reads as unequal), so the scan skips the liar and a fresh,
    /// faithful, locally resolvable row mints instead — the link merge
    /// unifies duplicates the same way it already unifies every mirror.
    pub fn resolved_row_of_name(&self, name: IdentId, kind: &TyKind) -> Option<TypeId> {
        let own_base = self
            .scope_base
            .get(self.scope as usize)
            .copied()
            .unwrap_or(self.boot_len);
        for (i, t) in self.types.iter().enumerate() {
            if t.name != name || !self.dense_is_registered(i as u32) {
                continue;
            }
            if !self.kinds_resolved_eq(&t.kind, kind, 0) {
                continue;
            }
            // the hit's id spelling mirrors `intern`'s dedup return: a
            // row at or above the own block under own attribution
            // re-spells into the own scope
            return Some(if self.own_attribution && i as u32 >= own_base {
                pack(self.scope, i as u32 - own_base)
            } else {
                self.id_for(i as u32)
            });
        }
        None
    }

    /// True when two ids resolve, through THIS table, to the same row
    /// structure. `a == b` short-circuits; every other pair compares
    /// name + recursively resolved kinds, so two spellings of one shape
    /// through different (but equally resolving) leaf copies unify and a
    /// misresolving spelling does not. A depth cap answers false on a
    /// (never legitimate) cyclic row.
    fn ids_resolved_eq(&self, a: TypeId, b: TypeId, depth: u32) -> bool {
        if a == b {
            return true;
        }
        if depth > 32 {
            return false;
        }
        let (ra, rb) = match (
            self.types.get(self.dense(a) as usize),
            self.types.get(self.dense(b) as usize),
        ) {
            (Some(x), Some(y)) => (x, y),
            // an id that densifies out of the table (or into nothing):
            // nothing to resolve — not equal
            _ => return false,
        };
        if ra.name != rb.name {
            return false;
        }
        self.kinds_resolved_eq(&ra.kind, &rb.kind, depth)
    }

    /// Kind equality with every type-id leaf resolved through this
    /// table ([`Self::ids_resolved_eq`]'s body).
    fn kinds_resolved_eq(&self, ka: &TyKind, kb: &TyKind, depth: u32) -> bool {
        let elem = |x: &TypeId, y: &TypeId| self.ids_resolved_eq(*x, *y, depth + 1);
        match (ka, kb) {
            (TyKind::Opt { elem: x }, TyKind::Opt { elem: y })
            | (TyKind::Array { elem: x }, TyKind::Array { elem: y })
            | (TyKind::Weak { elem: x }, TyKind::Weak { elem: y })
            | (TyKind::Future { elem: x }, TyKind::Future { elem: y }) => elem(x, y),
            (TyKind::Data { fields: x }, TyKind::Data { fields: y }) => {
                x.len() == y.len()
                    && x.iter().zip(y.iter()).all(|(fx, fy)| {
                        fx.name == fy.name
                            && fx.vis == fy.vis
                            && self.ids_resolved_eq(fx.ty, fy.ty, depth + 1)
                    })
            }
            (
                TyKind::Fn {
                    params: px,
                    ret: rx,
                },
                TyKind::Fn {
                    params: py,
                    ret: ry,
                },
            ) => {
                px.len() == py.len()
                    && px.iter().zip(py.iter()).all(|(a, b)| elem(a, b))
                    && elem(rx, ry)
            }
            // leaf shapes carry no resolvable ids: direct equality
            _ => ka == kb,
        }
    }

    /// The descriptor at `id`.
    #[inline]
    pub fn type_at(&self, id: TypeId) -> &RutType {
        &self.types[self.dense(id) as usize]
    }
    pub fn kind(&self, id: TypeId) -> &TyKind {
        &self.types[self.dense(id) as usize].kind
    }
    /// True when slots of this type are cell handles.
    pub fn is_ref(&self, id: TypeId) -> bool {
        !matches!(
            self.kind(id),
            TyKind::Nil
                | TyKind::Prim(_)
                // the poison type answers not-a-cell (unreachable in
                // clean runs — nothing mints `Err` yet): the honest
                // degrade pairs with `repr_of`'s `Any`
                | TyKind::Err
                | TyKind::Fn { .. }
        )
    }

    /// The baked runtime representation of a type (see [`Repr`]).
    pub fn repr_of(&self, id: TypeId) -> Repr {
        match self.kind(id) {
            TyKind::Prim(p) => Repr::Prim(*p),
            // nil is a zero slot; fn values are closure cells the compiler
            // owns (v1 captures by value), so neither takes RC traffic
            TyKind::Nil | TyKind::Fn { .. } => Repr::Any,
            // the poison type (unreachable in clean runs — nothing mints
            // `Err` yet): no real representation to bake, the honest
            // degrade is the conservative `Any` fallback
            TyKind::Err => Repr::Any,
            _ => Repr::Ref,
        }
    }

    /// The crossing rule: the value shapes a
    /// host may hold and pass back. `entry fn` is the host-callable surface,
    /// so **host functions obey the same rule** — primitives, `str`, `nil`,
    /// `bytes`, `?T` over crossable, anonymous tuples of crossable types,
    /// and `opaque`. Named records (user structs/classes) never cross. The
    /// row carries named-ness, so the caller's interner rides along: a
    /// minted tuple row's name is its `(T, ..)` spelling (the `mk_tuple`
    /// convention), a declared struct/class row has a real ident.
    pub fn crosses_boundary(&self, names: &sym::Interner, id: TypeId) -> bool {
        match self.kind(id) {
            TyKind::Nil | TyKind::Prim(_) | TyKind::Str | TyKind::Bytes | TyKind::Opaque => true,
            // the poison type (unreachable in clean runs — nothing mints
            // `Err` yet): a failed resolution never crosses the host
            // boundary — the honest degrade is `false`
            TyKind::Err => false,
            // `?T` crosses nil-flattened when T crosses (the
            // promise: optionals cross as the tuples they are always
            // spelled as — the implementation only predates the text).
            // No err carve-out here: the nullable's element answers the
            // rule, the tuple it rides is just a tuple.
            TyKind::Opt { elem } => self.crosses_boundary(names, *elem),
            // ANONYMOUS tuples cross field-by-field — the row name is
            // the minted `(T, ..)` spelling. A named record of perfectly
            // crossable fields still does not cross: the arm never
            // recurses into it.
            TyKind::Data { fields } => {
                names.name(self.type_at(id).name).starts_with('(')
                    && fields.iter().all(|f| self.crosses_boundary(names, f.ty))
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sym::Interner;

    /// The poison row's boot facts: the id, the kind, the name, and the
    /// dense-prefix position (APPENDED LAST — every earlier boot id
    /// must stay where it is).
    #[test]
    fn boot_table_carries_the_err_row_last() {
        let t = TypeTable::boot();
        assert_eq!(TY_ERR, 20, "next free id, after TY_DISPOSAL_CONTEXT");
        assert_eq!(
            t.boot_len,
            TY_ERR + 1,
            "the Err row is the boot prefix's last"
        );
        assert_eq!(t.kind(TY_ERR), &TyKind::Err);
        assert_eq!(t.type_at(TY_ERR).name, sym::ERR);
        assert_eq!(sym::text(sym::ERR), Some("<err>"));
        // the row appended last: the id right below is the disposal context
        assert_eq!(t.kind(TY_DISPOSAL_CONTEXT), &TyKind::DisposalContext);
    }

    /// The poison name renders through the program's own tables — the
    /// row name is the vocabulary, `type_name` is the join.
    #[test]
    fn type_name_renders_the_err_row() {
        let p = crate::binary::Program {
            interner: Interner::new(),
            types: TypeTable::boot(),
            ..crate::binary::Program::default()
        };
        assert_eq!(p.type_name(TY_ERR), "<err>");
    }

    /// Every rut-core door answers the poison row without panicking —
    /// the honest degrades (no cell, the `Any` repr, never crosses).
    #[test]
    fn doors_answer_the_err_row() {
        let t = TypeTable::boot();
        let i = Interner::new();
        assert!(!t.is_ref(TY_ERR), "the poison type is not a cell");
        assert_eq!(t.repr_of(TY_ERR), Repr::Any);
        assert!(!t.crosses_boundary(&i, TY_ERR));
        assert_eq!(arr_elem_repr(&t, TY_ERR), Repr::Any);
    }

    /// One block per scope: a surface that re-ships a dependency's
    /// block never displaces the copy an earlier surface registered.
    /// Three registrations of scope 2 used to leave two stale copies in
    /// the table, and the middle one — sitting right above scope 3's
    /// own block — still read as "registered" through scope 3's base,
    /// so a structural spelling of one of its rows came back spelled
    /// through scope 3 (`id_for` attributes a dense row to the greatest
    /// registered base below it). Link maps such an id past scope 3's
    /// real block.
    #[test]
    fn use_block_registers_one_block_per_scope() {
        fn row(names: &mut Interner, n: &str) -> RutType {
            RutType {
                name: names.intern(n),
                kind: TyKind::Opt { elem: TY_U64 },
            }
        }
        let mut names = Interner::new();
        let mut t = TypeTable::boot_scoped(1);
        // surface x: dep's block, then x's own
        t.use_block(
            vec![
                row(&mut names, "dep_a"),
                row(&mut names, "dep_b"),
                row(&mut names, "x_own"),
            ],
            &[(2, 0), (3, 2)],
        );
        // the dependency's own surface: dep's block again
        t.use_block(
            vec![row(&mut names, "dep_a"), row(&mut names, "dep_b")],
            &[(2, 0)],
        );
        // surface y: dep's block, then y's own
        t.use_block(
            vec![
                row(&mut names, "dep_a"),
                row(&mut names, "dep_b"),
                row(&mut names, "y_own"),
            ],
            &[(2, 0), (4, 2)],
        );
        let boot = t.boot_len as usize;
        // exactly one copy of each block: dep (2 rows), x, y — nothing else
        assert_eq!(t.types.len(), boot + 4, "one block per scope");
        // a structural spelling of a carried row resolves through ITS scope
        assert_eq!(t.intern(row(&mut names, "dep_b")), pack(2, 1));
        assert_eq!(t.intern(row(&mut names, "x_own")), pack(3, 0));
        assert_eq!(t.intern(row(&mut names, "y_own")), pack(4, 0));
    }
}
