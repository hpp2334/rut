use super::kind::{RutType, TyKind};
use super::prim::{ElemRepr, Repr, TypeId};
use crate::id::ScopeId;
use crate::sym::{self, IdentId};

/// The boot block's row count: the shared boot ids are positional and
/// rows append (see `boot`).
pub const BOOT_LEN: u32 = 30;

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
/// through it fails loudly (the compiler mints every id against these
/// very blocks, so a clean run never trips a hole).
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
    /// The descriptor at `id` — `blocks[id.scope_id()][id.local_id()]`.
    /// A hole (a scope this table never mounted) or an out-of-block
    /// local PANICS loudly: ids are spellings the producers minted
    /// against these very blocks — a clean run never trips either arm.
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
        self.repr_of(id).is_ref()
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

    /// The element repr an array op bakes for elements of type `elem` —
    /// the array-side twin of `repr_of`. `elem` is the element's OWN id
    /// (`[?i64]`'s is `?i64`, `bytes`' is `u8`): a `[?p]` element rides the
    /// primitive-optional store (`OptValue`); every other element keeps its
    /// type's own slot class (`Plain`).
    pub fn elem_of(&self, elem: TypeId) -> ElemRepr {
        if let TyKind::Opt { elem: inner } = self.kind(elem) {
            if let TyKind::Prim(p) = self.kind(*inner) {
                return ElemRepr::OptValue(*p);
            }
        }
        ElemRepr::Plain(self.repr_of(elem))
    }

    /// Structural interning for anonymous instantiations (`Box<T>`,
    /// `fn(..)`, tuples): identity is `(name.id, inst, kind)` — names
    /// compare by id (`Name`'s eq IS the id compare) plus the mirror's
    /// base/args and the kind. Dedup scans the mounted NON-seed blocks
    /// (scope order then local order) and a hit returns the row's own
    /// spelling
    /// `TypeId::pack(scope, local)`; seed blocks are skipped — their
    /// rows are the requester's (a recompile request's staged rows),
    /// and an anonymous family's equal rows ACROSS units are unified
    /// by the link — the family-claim law, the same claim table the
    /// mirrors feed. A miss appends to the OWN block: rows always land
    /// in a block.
    pub fn intern(&mut self, ty: RutType) -> TypeId {
        for (s, block) in self.blocks.iter().enumerate() {
            let Some(b) = block else { continue };
            if b.seed {
                continue;
            }
            for (l, row) in b.rows.iter().enumerate() {
                if row.name.id == ty.name.id && row.inst == ty.inst && row.kind == ty.kind {
                    return TypeId::pack(s as ScopeId, l as u32);
                }
            }
        }
        self.append_own(ty)
    }

    /// Append a fresh row to the own block — never deduplicated. The
    /// per-site engine rows (frames, checkpoint enums, capture cells) are
    /// minted through this door: they are identity-bearing singletons, not
    /// structural recipes.
    pub fn push(&mut self, ty: RutType) -> TypeId {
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
            if row.name.id == ty.name.id && row.inst == ty.inst && row.kind == ty.kind {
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
    /// lookup — `DisposalContext`): None when no mounted block carries it.
    /// Scope order, then local order — the boot block first.
    pub fn id_of_name(&self, name: IdentId) -> Option<TypeId> {
        self.blocks.iter().enumerate().find_map(|(s, b)| {
            let rows = &b.as_ref()?.rows;
            rows.iter()
                .position(|t| t.name.id == name)
                .map(|l| TypeId::pack(s as ScopeId, l as u32))
        })
    }

    /// The first mounted row matching `pred` — scope order, then local
    /// order (the boot block first) — spelled as the packed id. The row
    /// finder the machine mints from spellings (the core class rows —
    /// `DisposalContext`, `Value` — and the reflect pair) without a flat
    /// view.
    pub fn find_row(&self, pred: impl Fn(&RutType) -> bool) -> Option<TypeId> {
        for (s, b) in self.blocks.iter().enumerate() {
            let Some(b) = b else { continue };
            if let Some(l) = b.rows.iter().position(&pred) {
                return Some(TypeId::pack(s as ScopeId, l as u32));
            }
        }
        None
    }

    /// The crossing rule: the value shapes a
    /// host may hold and pass back. `offer fn` is the host-callable surface,
    /// so **host functions obey the same rule** — primitives, `str`, `nil`,
    /// `bytes`, `?T` over crossable, anonymous tuples of crossable types,
    /// and `opaque`. Named records (user structs/structs) never cross. The
    /// row carries named-ness, so no lookup context rides along: a
    /// minted tuple row's name is its `(T, ..)` spelling (the `mk_tuple`
    /// convention), a declared struct/struct row has a real ident.
    pub fn crosses_boundary(&self, id: TypeId) -> bool {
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
            TyKind::Opt { elem } => self.crosses_boundary(*elem),
            // ANONYMOUS tuples cross field-by-field — the row name is
            // the minted `(T, ..)` spelling. A named record of perfectly
            // crossable fields still does not cross: the arm never
            // recurses into it.
            TyKind::Struct { fields } => {
                self.type_at(id).name.id == sym::TUPLE
                    && fields.iter().all(|f| self.crosses_boundary(f.ty))
            }
            // an async frame is engine machinery, never host surface —
            // the refuse side of the record-cell law (even a frame of
            // perfectly crossable fields never crosses)
            TyKind::AsyncFrame { .. } => false,
            _ => false,
        }
    }
}
