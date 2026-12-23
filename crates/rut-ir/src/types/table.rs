use super::kind::{RutType, TyKind};
use super::prim::{ElemRepr, Repr, TypeId};
use crate::id::{ScopeId, BOOT_SCOPE};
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
    /// base/args and the kind. Dedup scans the mounted blocks (scope
    /// order then local order) and a hit returns the row's own spelling
    /// `TypeId::pack(scope, local)`. A miss appends to the OWN block:
    /// rows always land in a block.
    pub fn intern(&mut self, ty: RutType) -> TypeId {
        for (s, block) in self.blocks.iter().enumerate() {
            let Some(b) = block else { continue };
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
            self.blocks[i] = Some(Block { rows });
        }
    }

    /// The crossing door (Law 5): the one way rows enter a table that
    /// already has rows. An owned row is placed at `(scope, local)`; a
    /// block the table already holds grows by it, and only when the rows
    /// it holds are a prefix of the arriving ones. An anonymous row
    /// (`is_anonymous_family_tag`, and an interface object) goes through
    /// [`Self::intern`], and its id enters the translation. The rows
    /// placed with it are rewritten through the translation by the
    /// receiving table's own row rewrite. Answers the old-id → new-id
    /// translation of every anonymous row that crossed.
    pub fn take_in(
        &mut self,
        blocks: Vec<(ScopeId, Vec<RutType>)>,
    ) -> std::collections::HashMap<TypeId, TypeId> {
        use crate::program::is_anonymous_family_tag;
        use crate::types::TyKind;
        let anon = |row: &RutType| {
            is_anonymous_family_tag(row.name.id) || matches!(row.kind, TyKind::IfaceObj { .. })
        };
        let mut sender: std::collections::HashMap<TypeId, RutType> =
            std::collections::HashMap::new();
        for (s, rows) in &blocks {
            if *s == BOOT_SCOPE {
                continue;
            }
            for (l, row) in rows.iter().enumerate() {
                sender.insert(TypeId::pack(*s, l as u32), row.clone());
            }
        }
        let mut trans: std::collections::HashMap<TypeId, TypeId> = std::collections::HashMap::new();
        for (s, rows) in &blocks {
            if *s == BOOT_SCOPE {
                continue;
            }
            for (l, row) in rows.iter().enumerate() {
                let old = TypeId::pack(*s, l as u32);
                if !anon(row) || trans.contains_key(&old) {
                    continue;
                }
                // an existing row at the same address that is the very
                // row the block already holds stays put — first writer
                // wins, and the old id stays its own translation
                if let Some(existing) = self.try_type_at(old) {
                    if existing == row {
                        trans.insert(old, old);
                        continue;
                    }
                }
                let mapped =
                    rewrite_row(row, &mut |t| remap_id(self, t, &sender, &mut trans, &anon));
                let new = self.intern(mapped);
                trans.insert(old, new);
            }
        }
        for (s, rows) in &blocks {
            if *s == BOOT_SCOPE {
                continue;
            }
            let mut mapped_rows: Vec<RutType> = Vec::with_capacity(rows.len());
            for (l, row) in rows.iter().enumerate() {
                let old = TypeId::pack(*s, l as u32);
                if anon(row) {
                    let keep = trans.get(&old).copied() == Some(old)
                        && self
                            .try_type_at(old)
                            .is_some_and(|existing| existing == row);
                    if keep {
                        mapped_rows.push(self.type_at(old).clone());
                    } else {
                        // the anonymous row lives in the receiver's own
                        // block now; its old address carries a nil shell
                        mapped_rows.push(RutType {
                            name: crate::sym::Name::new(crate::sym::NIL, "nil"),
                            inst: None,
                            kind: TyKind::Nil,
                        });
                    }
                } else {
                    mapped_rows.push(rewrite_row(row, &mut |t| {
                        remap_id(self, t, &sender, &mut trans, &anon)
                    }));
                }
            }
            let i = *s as usize;
            if i >= self.blocks.len() {
                self.blocks.resize_with(i + 1, || None);
            }
            match &mut self.blocks[i] {
                None => {
                    self.blocks[i] = Some(Block { rows: mapped_rows });
                }
                Some(existing) => {
                    // The arriving block is the same scope's rows from the
                    // live sender: it may have grown, and its rows may have
                    // filled in place since an earlier crossing (a generic
                    // template's field shells). The held rows are a prefix
                    // when their row identities line up; refresh them from
                    // the arriving block and append the new tail. A block
                    // whose row identities diverge keeps the first writer,
                    // as `use_block` does.
                    let aligns = existing.rows.len() <= mapped_rows.len()
                        && existing
                            .rows
                            .iter()
                            .zip(mapped_rows.iter())
                            .all(|(a, b)| row_grows(a, b));
                    if aligns {
                        for (k, row) in mapped_rows.iter().take(existing.rows.len()).enumerate() {
                            existing.rows[k] = row.clone();
                        }
                        existing
                            .rows
                            .extend(mapped_rows[existing.rows.len()..].iter().cloned());
                    }
                }
            }
        }
        trans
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

/// Is `new` a grown form of `old` — the same row identity with a
/// field/member list that only extended (an empty shell filled in, a
/// frame given its later fields)? A row that changed in any other way
/// diverges, and the crossing door's first writer wins.
fn row_grows(old: &RutType, new: &RutType) -> bool {
    if old.name.id != new.name.id || old.inst != new.inst {
        return false;
    }
    match (&old.kind, &new.kind) {
        (TyKind::Struct { fields: a }, TyKind::Struct { fields: b }) => {
            a.len() <= b.len() && a[..] == b[..a.len()]
        }
        (
            TyKind::AsyncFrame {
                fields: a,
                host: ha,
            },
            TyKind::AsyncFrame {
                fields: b,
                host: hb,
            },
        ) => ha == hb && a.len() <= b.len() && a[..] == b[..a.len()],
        (TyKind::Enum { members: a }, TyKind::Enum { members: b }) => {
            a.len() <= b.len() && a[..] == b[..a.len()]
        }
        _ => old.kind == new.kind,
    }
}

fn remap_id(
    table: &mut TypeTable,
    old: TypeId,
    sender: &std::collections::HashMap<TypeId, RutType>,
    trans: &mut std::collections::HashMap<TypeId, TypeId>,
    anon: &impl Fn(&RutType) -> bool,
) -> TypeId {
    if old.scope_id() == BOOT_SCOPE {
        return old;
    }
    if let Some(&new) = trans.get(&old) {
        return new;
    }
    let Some(row) = sender.get(&old) else {
        return old;
    };
    if !anon(row) {
        return old;
    }
    let mapped = rewrite_row(row, &mut |t| remap_id(table, t, sender, trans, anon));
    let new = table.intern(mapped);
    trans.insert(old, new);
    new
}

fn rewrite_row(row: &RutType, f: &mut impl FnMut(TypeId) -> TypeId) -> RutType {
    RutType {
        name: row.name.clone(),
        inst: row.inst.as_ref().map(|inst| crate::types::Inst {
            base: f(inst.base),
            args: inst.args.iter().map(|&a| f(a)).collect(),
        }),
        kind: rewrite_kind(&row.kind, f),
    }
}

fn rewrite_kind(kind: &TyKind, f: &mut impl FnMut(TypeId) -> TypeId) -> TyKind {
    use crate::types::{FieldInfo, TyKind};
    match kind {
        TyKind::Nil
        | TyKind::Prim(_)
        | TyKind::Str
        | TyKind::Bytes
        | TyKind::Opaque
        | TyKind::Err => kind.clone(),
        TyKind::Array { elem } => TyKind::Array { elem: f(*elem) },
        TyKind::Map { key, val } => TyKind::Map {
            key: f(*key),
            val: f(*val),
        },
        TyKind::Opt { elem } => TyKind::Opt { elem: f(*elem) },
        TyKind::Enum { members } => TyKind::Enum {
            members: members.clone(),
        },
        TyKind::Param { name } => TyKind::Param { name: name.clone() },
        TyKind::Struct { fields } => TyKind::Struct {
            fields: fields
                .iter()
                .map(|field| FieldInfo {
                    name: field.name.clone(),
                    ty: f(field.ty),
                    vis: field.vis,
                    is_const: field.is_const,
                })
                .collect(),
        },
        TyKind::AsyncFrame { fields, host } => TyKind::AsyncFrame {
            fields: fields
                .iter()
                .map(|field| FieldInfo {
                    name: field.name.clone(),
                    ty: f(field.ty),
                    vis: field.vis,
                    is_const: field.is_const,
                })
                .collect(),
            host: *host,
        },
        TyKind::IfaceObj {
            iface_id,
            base,
            args,
        } => TyKind::IfaceObj {
            iface_id: *iface_id,
            base: *base,
            args: args.iter().map(|&a| f(a)).collect(),
        },
        TyKind::Fn { params, ret } => TyKind::Fn {
            params: params.iter().map(|&p| f(p)).collect(),
            ret: f(*ret),
        },
    }
}
