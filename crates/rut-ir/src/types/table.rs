use super::kind::{RutType, TyKind};
use super::prim::{Repr, TypeId};
use crate::id::ScopeId;
use crate::sym::{self, IdentId};

/// The boot block's row count: the shared boot ids are `TypeId(0..=18)`,
/// the `Err` poison row appended last (see `boot`).
pub const BOOT_LEN: u32 = 19;

/// One scope's type block: the rows one unit mounted, in local order —
/// `TypeId::pack(scope, local)` indexes `rows[local]`. A block is a
/// plain record; rows are patched in place through
/// [`TypeTable::row_mut`], never moved.
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub rows: Vec<RutType>,
    /// seed rows staged for a recompile request — intern's dedup skips
    /// them (the link claim unifies equal rows)
    pub seed: bool,
}

/// The type table as scope blocks — the one layout from checker to wire
/// to machine (the v41 id law). A [`TypeId`] is the packed
/// `(scope, local)` pair and answers
/// `blocks[id.scope_id()][id.local_id()]`: `blocks[0]` is the shared
/// boot block, each unit's rows sit in the block mounted under its
/// scope, and `None` is a scope this table never mounted — a read
/// through it fails loudly (the load gate bounds-checks every id the
/// bytes carry before execution, so a clean run never trips a hole).
/// There is no flat view and no translation: a unit's ids ARE this
/// table's ids.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TypeTable {
    /// scope-indexed blocks; `blocks[0]` is the boot block; None = a scope
    /// this table never mounted (fails loudly on read)
    pub blocks: Vec<Option<Block>>,
    /// the scope this table interns into (the unit being compiled)
    pub scope: ScopeId,
}

impl TypeTable {
    /// The boot block's row count — [`BOOT_LEN`]; the shared ids
    /// `TypeId(0..=18)` are positional and never move.
    #[inline]
    pub fn boot_len(&self) -> u32 {
        BOOT_LEN
    }

    /// The descriptor at `id` — `blocks[id.scope_id()][id.local_id()]`.
    /// A hole (a scope this table never mounted) or an out-of-block
    /// local PANICS loudly: ids are spellings the producers minted
    /// against these very blocks, and the load gate bounds-checks every
    /// id the bytes carry before execution — a clean run never trips
    /// either arm.
    #[inline]
    pub fn type_at(&self, id: TypeId) -> &RutType {
        let (s, l) = (id.scope_id() as usize, id.local_id() as usize);
        let block = self
            .blocks
            .get(s)
            .and_then(|b| b.as_ref())
            .unwrap_or_else(|| panic!("type id {id} names no mounted block (scope {s} is a hole)"));
        block.rows.get(l).unwrap_or_else(|| {
            panic!(
                "type id {id} is outside scope {s}'s block ({} rows)",
                block.rows.len()
            )
        })
    }

    /// [`Self::type_at`] without the panic — `None` on a hole or an
    /// out-of-block local (the resolve checks' reader).
    #[inline]
    pub fn try_type_at(&self, id: TypeId) -> Option<&RutType> {
        self.blocks
            .get(id.scope_id() as usize)?
            .as_ref()?
            .rows
            .get(id.local_id() as usize)
    }

    /// The kind half of the descriptor at `id` (see [`Self::type_at`]).
    #[inline]
    pub fn kind(&self, id: TypeId) -> &TyKind {
        &self.type_at(id).kind
    }

    /// The row at `id`, mutable — the collect/lir patch door. A row is
    /// patched in place where it stands; ids never move, so a patch is
    /// invisible to every spelling already minted. Same loud failure as
    /// [`Self::type_at`].
    pub fn row_mut(&mut self, id: TypeId) -> &mut RutType {
        let (s, l) = (id.scope_id() as usize, id.local_id() as usize);
        let block = self
            .blocks
            .get_mut(s)
            .and_then(|b| b.as_mut())
            .unwrap_or_else(|| panic!("type id {id} names no mounted block (scope {s} is a hole)"));
        let len = block.rows.len();
        block
            .rows
            .get_mut(l)
            .unwrap_or_else(|| panic!("type id {id} is outside scope {s}'s block ({len} rows)"))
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

    /// Structural interning for anonymous instantiations (`Box<T>`,
    /// `fn(..)`, tuples) — names are IdentIds, so the dedup key compare
    /// is an integer compare. Dedup scans the mounted NON-seed blocks
    /// (name + kind equal, scope order then local order) and a hit
    /// returns the row's own spelling `TypeId::pack(scope, local)`;
    /// seed blocks are skipped — their rows are the requester's (a
    /// recompile request's staged rows), and the link claim unifies
    /// equal rows the way it already unifies every mirror. A miss
    /// appends to the OWN block: rows always land in a block.
    pub fn intern(&mut self, ty: RutType) -> TypeId {
        for (s, block) in self.blocks.iter().enumerate() {
            let Some(b) = block else { continue };
            if b.seed {
                continue;
            }
            for (l, row) in b.rows.iter().enumerate() {
                if row.name == ty.name && row.kind == ty.kind {
                    return TypeId::pack(s as ScopeId, l as u32);
                }
            }
        }
        self.append_own(ty)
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
        let block = self.own_block_mut();
        for (l, row) in block.rows.iter().enumerate() {
            if row.name == ty.name && row.kind == ty.kind {
                return TypeId::pack(self.scope, l as u32);
            }
        }
        let local = block.rows.len() as u32;
        block.rows.push(ty);
        TypeId::pack(self.scope, local)
    }

    /// Append to the own block (the unit's rows always land in a block)
    /// and spell the new id.
    fn append_own(&mut self, ty: RutType) -> TypeId {
        let block = self.own_block_mut();
        let local = block.rows.len() as u32;
        block.rows.push(ty);
        TypeId::pack(self.scope, local)
    }

    /// The own block, mutable — the intern lanes' append target. A table
    /// whose own scope never mounted a block cannot accept rows; that
    /// shape fails loudly instead of stranding unattributed rows.
    fn own_block_mut(&mut self) -> &mut Block {
        let scope = self.scope;
        self.blocks
            .get_mut(scope as usize)
            .and_then(|b| b.as_mut())
            .unwrap_or_else(|| panic!("scope {scope} has no own block to intern into"))
    }

    /// Use another module's type blocks — the exports a `use` mounts,
    /// each carried verbatim under its scope. ONE BLOCK PER SCOPE: a
    /// scope this table already carries keeps its block, and a later
    /// export record's re-shipped copy of it is skipped ("a scope number
    /// is ONE unit per walk" — every copy is the same unit's exports
    /// verbatim, so the skipped copy adds no row this table lacks; two
    /// copies would strand stale spellings past the block that owns the
    /// scope). The own block is mounted by [`Self::new_module`] and
    /// stays put — a block list naming it is skipped the same way. Must
    /// run before any own type is interned.
    pub fn use_block(&mut self, blocks: Vec<(ScopeId, Vec<RutType>)>) {
        for (s, rows) in blocks {
            let i = s as usize;
            if i < self.blocks.len() && self.blocks[i].is_some() {
                // the one-block-per-scope law: the first mount wins
                continue;
            }
            if self.blocks.len() <= i {
                self.blocks.resize_with(i + 1, || None);
            }
            self.blocks[i] = Some(Block { rows, seed: false });
        }
    }

    /// The seed rows a RECOMPILE request stages: rows spelled in the
    /// requester's ids, mounted as seed blocks so every old id resolves
    /// (the requester's rows must read during the reseed) while
    /// [`Self::intern`]'s dedup skips them — an equal row mints fresh
    /// into the own block, and the link claim unifies the pair. A scope
    /// already mounted keeps its block (the same one-block-per-scope law
    /// as [`Self::use_block`]): a seed run is the SPARSE closure of the
    /// requested arguments, and where a full block stands the sparse run
    /// is never needed — every block carried under a scope re-ships that
    /// unit's exports verbatim.
    pub fn use_seed_rows(&mut self, blocks: Vec<(ScopeId, Vec<RutType>)>) {
        for (s, rows) in blocks {
            let i = s as usize;
            if i < self.blocks.len() && self.blocks[i].is_some() {
                continue;
            }
            if self.blocks.len() <= i {
                self.blocks.resize_with(i + 1, || None);
            }
            self.blocks[i] = Some(Block { rows, seed: true });
        }
    }

    /// The id of the FIRST row named `name` (the engine singleton
    /// lookup — `RunContext`): None when no mounted block carries it.
    /// Scope order, then local order — the boot block first.
    pub fn id_of_name(&self, name: IdentId) -> Option<TypeId> {
        self.blocks.iter().enumerate().find_map(|(s, b)| {
            let rows = &b.as_ref()?.rows;
            rows.iter()
                .position(|t| t.name == name)
                .map(|l| TypeId::pack(s as ScopeId, l as u32))
        })
    }

    /// The first row named `name` whose kind resolves — through THIS
    /// table — to the same structure `kind` spells. The
    /// structural-dedup door the materializer's mint-and-dedup rides
    /// (the lanes that rebuild rows by generated name): a name hit is
    /// trusted only when the row it points at RESOLVES to what the
    /// caller is building.
    ///
    /// Why the resolve check: a decoded unit carries rows whose inner
    /// ids spell OTHER units' scopes (a pack-time served body names its
    /// requester's rows), and this table never mounted those blocks —
    /// such an id resolves to nothing (a hole), which fails the check
    /// naturally. The row's NAME is still the graph-level truth
    /// (`?Todo`), its locally resolvable structure is not — a name-only
    /// dedup would graft the dead structure onto the minted body (the
    /// baked repr bytes then spell the misread row). Those rows heal at
    /// the link merge; until then no pre-link reader may resolve them. A
    /// dead id answers false (nothing to resolve is not equality), so
    /// the scan skips the liar and a fresh, faithful, locally resolvable
    /// row mints instead — the link merge unifies duplicates the same
    /// way it already unifies every mirror.
    pub fn row_of_name(&self, name: IdentId, kind: &TyKind) -> Option<TypeId> {
        self.blocks.iter().enumerate().find_map(|(s, b)| {
            let rows = &b.as_ref()?.rows;
            rows.iter()
                .position(|t| t.name == name && self.kinds_resolved_eq(&t.kind, kind, 0))
                .map(|l| TypeId::pack(s as ScopeId, l as u32))
        })
    }

    /// True when two ids resolve, through THIS table, to the same row
    /// structure. `a == b` short-circuits; every other pair compares
    /// name + recursively resolved kinds, so two spellings of one shape
    /// through different (but equally resolving) leaf copies unify and a
    /// misresolving spelling does not. A hole — an id whose scope this
    /// table never mounted, or a local past its block — answers false:
    /// nothing to resolve is not equality. A depth cap answers false on
    /// a (never legitimate) cyclic row.
    pub fn ids_resolved_eq(&self, a: TypeId, b: TypeId) -> bool {
        self.ids_resolved_eq_depth(a, b, 0)
    }

    fn ids_resolved_eq_depth(&self, a: TypeId, b: TypeId, depth: u32) -> bool {
        if a == b {
            return true;
        }
        if depth > 32 {
            return false;
        }
        let (ra, rb) = match (self.try_type_at(a), self.try_type_at(b)) {
            (Some(x), Some(y)) => (x, y),
            // a hole (an unmounted scope, a local past its block):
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
        let elem = |x: &TypeId, y: &TypeId| self.ids_resolved_eq_depth(*x, *y, depth + 1);
        match (ka, kb) {
            (TyKind::Opt { elem: x }, TyKind::Opt { elem: y })
            | (TyKind::Array { elem: x }, TyKind::Array { elem: y }) => elem(x, y),
            (TyKind::Map { key: kx, val: vx }, TyKind::Map { key: ky, val: vy }) => {
                elem(kx, ky) && elem(vx, vy)
            }
            // record cells: fields compare by dial + resolved leaf (the
            // frame's `host` lane rides its row NAME — `#hframe@` vs
            // `#frame@` — and every caller compares names before kinds)
            (TyKind::Struct { fields: x }, TyKind::Struct { fields: y })
            | (
                TyKind::AsyncFrame { fields: x, host: _ },
                TyKind::AsyncFrame { fields: y, host: _ },
            ) => {
                x.len() == y.len()
                    && x.iter().zip(y.iter()).all(|(fx, fy)| {
                        fx.name == fy.name
                            && fx.vis == fy.vis
                            && self.ids_resolved_eq_depth(fx.ty, fy.ty, depth + 1)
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

    /// The crossing rule: the value shapes a
    /// host may hold and pass back. `entry fn` is the host-callable surface,
    /// so **host functions obey the same rule** — primitives, `str`, `nil`,
    /// `bytes`, `?T` over crossable, anonymous tuples of crossable types,
    /// and `opaque`. Named records (user structs/structs) never cross. The
    /// row carries named-ness, so the caller's interner rides along: a
    /// minted tuple row's name is its `(T, ..)` spelling (the `mk_tuple`
    /// convention), a declared struct/struct row has a real ident.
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
            TyKind::Struct { fields } => {
                names.name(self.type_at(id).name).starts_with('(')
                    && fields.iter().all(|f| self.crosses_boundary(names, f.ty))
            }
            // an async frame is engine machinery, never host surface —
            // the refuse side of the record-cell law (even a frame of
            // perfectly crossable fields never crosses)
            TyKind::AsyncFrame { .. } => false,
            _ => false,
        }
    }
}
