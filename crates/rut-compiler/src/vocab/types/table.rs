use super::kind::{RutType, TyKind};
use super::prim::{PrimTy, TypeId};
use rut_ast::sym;

/// The boot block's row count: the shared boot ids are positional and
/// rows append (see `boot`).
pub(crate) const BOOT_LEN: u32 = 30;

/// The type table — the one layout from checker to wire to machine (the
/// final-id law). A [`TypeId`] is a row's index and answers
/// `rows[id.as_bits()]`: `rows[0..BOOT_LEN]` are the shared boot rows
/// ([`TypeTable::boot`]), and every later row — a package's declared
/// types, an instantiation, an anonymous structure — appends, its id
/// final at the mint. There is no block, no hole, no translation: an id
/// means one row, everywhere.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct TypeTable {
    /// the rows, boot rows first — `rows[id.as_bits()]` is the row
    pub(crate) rows: Vec<RutType>,
}

impl TypeTable {
    /// The row at `id` — `rows[id.as_bits()]`. An out-of-range id
    /// PANICS loudly: ids are spellings the producers minted against
    /// this very table — a clean run never trips it.
    #[inline]
    pub(crate) fn type_at(&self, id: TypeId) -> &RutType {
        self.rows
            .get(id.as_bits() as usize)
            .unwrap_or_else(|| panic!("type id {id} names no row ({} rows)", self.rows.len()))
    }

    /// [`Self::type_at`] without the panic — `None` on an out-of-range
    /// id (the ids proof's reader).
    #[inline]
    pub(crate) fn try_type_at(&self, id: TypeId) -> Option<&RutType> {
        self.rows.get(id.as_bits() as usize)
    }

    /// The kind half of the row at `id` (see [`Self::type_at`]).
    #[inline]
    pub(crate) fn kind(&self, id: TypeId) -> &TyKind {
        &self.type_at(id).kind
    }

    /// The row at `id`, mutable — the patch door. A row is patched in
    /// place where it stands; ids never move, so a patch is invisible
    /// to every spelling already minted. Same loud failure as
    /// [`Self::type_at`].
    pub(crate) fn row_mut(&mut self, id: TypeId) -> &mut RutType {
        let len = self.rows.len();
        self.rows
            .get_mut(id.as_bits() as usize)
            .unwrap_or_else(|| panic!("type id {id} names no row ({len} rows)"))
    }

    /// Append a fresh row — never deduplicated. The id is final at the
    /// mint. The per-site engine rows (capture
    /// cells) are minted through this door: they are identity-bearing
    /// singletons, not structural recipes.
    pub(crate) fn push(&mut self, ty: RutType) -> TypeId {
        self.rows.push(ty);
        TypeId::from_bits((self.rows.len() - 1) as u32)
    }

    /// The map-key admission set — the types with a stable equality
    /// contract: the integer primitives, `boolean`, `string`, and `bytes`.
    /// This table-side rule is the custody of the map-key kinds the
    /// compiler's `Types::map_key_ok` admits; the two stay in step.
    fn map_key_admitted(&self, key: TypeId) -> bool {
        matches!(
            self.kind(key),
            TyKind::Prim(
                PrimTy::I8
                    | PrimTy::I16
                    | PrimTy::I32
                    | PrimTy::I64
                    | PrimTy::U8
                    | PrimTy::U16
                    | PrimTy::U32
                    | PrimTy::U64
                    | PrimTy::Bool,
            ) | TyKind::Str
                | TyKind::Bytes
        )
    }

    /// The crossing rule: the value shapes a
    /// host may hold and pass back. `offer fn` is the host-callable surface,
    /// so **host functions obey the same rule** — primitives, `string`, `boolean`, `nil`,
    /// `bytes`, `?T` over crossable, anonymous tuples of crossable types,
    /// `[T]` where `T` crosses, `map<K, V>` with an admitted map key and a
    /// crossing `V`, and `opaque`. Named records (user structs/interfaces),
    /// closures and futures never cross. The row carries named-ness, so no
    /// lookup context rides along: a minted tuple row's name is its
    /// `(T, ..)` spelling (the `mk_tuple` convention), a declared
    /// struct/struct row has a real ident.
    pub(crate) fn crosses_boundary(&self, id: TypeId) -> bool {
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
            // `[T]` crosses when its element crosses.
            TyKind::Array { elem } => self.crosses_boundary(*elem),
            // `map<K, V>` crosses when its key is one of the admitted
            // map-key kinds and its value crosses.
            TyKind::Map { key, val } => self.map_key_admitted(*key) && self.crosses_boundary(*val),
            // ANONYMOUS tuples cross field-by-field — the row name is
            // the minted `(T, ..)` spelling. A named record of perfectly
            // crossable fields still does not cross: the arm never
            // recurses into it.
            TyKind::Struct { fields } => {
                self.type_at(id).name.id == sym::TUPLE
                    && fields.iter().all(|f| self.crosses_boundary(f.ty))
            }
            _ => false,
        }
    }
}
