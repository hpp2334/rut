use super::kind::{RutType, TyKind};
use super::prim::{ElemRepr, PrimTy, Repr, TypeId};
use crate::sym::{self, IdentId};

/// The boot block's row count: the shared boot ids are positional and
/// rows append (see `boot`).
pub const BOOT_LEN: u32 = 30;

/// The type table — the one layout from checker to wire to machine (the
/// final-id law). A [`TypeId`] is a row's index and answers
/// `rows[id.as_bits()]`: `rows[0..BOOT_LEN]` are the shared boot rows
/// ([`TypeTable::boot`]), and every later row — a package's declared
/// types, an instantiation, an anonymous structure — appends, its id
/// final at the mint. There is no block, no hole, no translation: an id
/// means one row, everywhere.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TypeTable {
    /// the rows, boot rows first — `rows[id.as_bits()]` is the row
    pub rows: Vec<RutType>,
}

impl TypeTable {
    /// The row at `id` — `rows[id.as_bits()]`. An out-of-range id
    /// PANICS loudly: ids are spellings the producers minted against
    /// this very table — a clean run never trips it.
    #[inline]
    pub fn type_at(&self, id: TypeId) -> &RutType {
        self.rows
            .get(id.as_bits() as usize)
            .unwrap_or_else(|| panic!("type id {id} names no row ({} rows)", self.rows.len()))
    }

    /// [`Self::type_at`] without the panic — `None` on an out-of-range
    /// id (the ids proof's reader).
    #[inline]
    pub fn try_type_at(&self, id: TypeId) -> Option<&RutType> {
        self.rows.get(id.as_bits() as usize)
    }

    /// The kind half of the row at `id` (see [`Self::type_at`]).
    #[inline]
    pub fn kind(&self, id: TypeId) -> &TyKind {
        &self.type_at(id).kind
    }

    /// The id the next push mints — the row count.
    #[inline]
    #[allow(clippy::len_without_is_empty)] // the row count is the mint cursor, not a collection length — the table is never checked for emptiness
    pub fn len(&self) -> u32 {
        self.rows.len() as u32
    }

    /// The row at `id`, mutable — the patch door. A row is patched in
    /// place where it stands; ids never move, so a patch is invisible
    /// to every spelling already minted. Same loud failure as
    /// [`Self::type_at`].
    pub fn row_mut(&mut self, id: TypeId) -> &mut RutType {
        let len = self.rows.len();
        self.rows
            .get_mut(id.as_bits() as usize)
            .unwrap_or_else(|| panic!("type id {id} names no row ({len} rows)"))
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
    /// compare by id within one table (`Name`'s eq IS the id compare) plus the mirror's
    /// base/args and the kind. Dedup scans `rows` and a hit returns the
    /// row's own id. A miss appends: the id is final at the mint.
    pub fn intern(&mut self, ty: RutType) -> TypeId {
        for (i, row) in self.rows.iter().enumerate() {
            if row.name.id == ty.name.id && row.kind == ty.kind {
                return TypeId::from_bits(i as u32);
            }
        }
        self.push(ty)
    }

    /// Append a fresh row — never deduplicated. The id is final at the
    /// mint. The per-site engine rows (capture
    /// cells) are minted through this door: they are identity-bearing
    /// singletons, not structural recipes.
    pub fn push(&mut self, ty: RutType) -> TypeId {
        self.rows.push(ty);
        TypeId::from_bits((self.rows.len() - 1) as u32)
    }

    /// The id of the FIRST row named `name` (the engine singleton
    /// lookup — `DisposalContext`): None when no row carries it.
    pub fn id_of_name(&self, name: IdentId) -> Option<TypeId> {
        self.rows
            .iter()
            .position(|t| t.name.id == name)
            .map(|i| TypeId::from_bits(i as u32))
    }

    /// The first row matching `pred`, spelled as its id — the row
    /// finder the machine mints from spellings (the core class rows —
    /// `DisposalContext`, `Value` — and the reflect pair).
    pub fn find_row(&self, pred: impl Fn(&RutType) -> bool) -> Option<TypeId> {
        self.rows
            .iter()
            .position(&pred)
            .map(|i| TypeId::from_bits(i as u32))
    }

    /// The map-key admission set — the types with a stable equality
    /// contract: the integer primitives, `bool`, `str`, and `bytes`.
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
    /// so **host functions obey the same rule** — primitives, `str`, `nil`,
    /// `bytes`, `?T` over crossable, anonymous tuples of crossable types,
    /// `[T]` where `T` crosses, `map<K, V>` with an admitted map key and a
    /// crossing `V`, and `opaque`. Named records (user structs/interfaces),
    /// closures and futures never cross. The row carries named-ness, so no
    /// lookup context rides along: a minted tuple row's name is its
    /// `(T, ..)` spelling (the `mk_tuple` convention), a declared
    /// struct/struct row has a real ident.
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
