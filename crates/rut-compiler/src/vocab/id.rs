//! The type id.

/// A type id — a row's index into the program's ONE type table
/// ([`TypeTable::rows`](crate::vocab::types::TypeTable)). `rows[id.as_bits()]`
/// is the row, and the boot rows keep their positional ids (`TY_I64` is
/// `TypeId(8)` in every program — `nil` is row 0).
///
/// The bits ARE the index: readers go through [`TypeId::from_bits`] /
/// [`TypeId::as_bits`], and [`TypeId::as_bits`] is the raw/wire door.
/// `Display` prints the bits, so every `{t}` diagnostic spells the row
/// number it names.
///
/// The crate constructor is `pub(crate)` so the boot consts can spell
/// `TypeId(15)`; outside the crate the bits move only through
/// [`TypeId::from_bits`] / [`TypeId::as_bits`].
#[repr(transparent)]
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub(crate) struct TypeId(pub(crate) u32);

impl TypeId {
    /// The id for raw bits (the decode direction — wire, fixtures). No
    /// validation: the compiler mints every id against its own table.
    #[inline]
    pub(crate) const fn from_bits(bits: u32) -> TypeId {
        TypeId(bits)
    }

    /// The raw bits (the encode direction — wire, indexing doors).
    #[inline]
    pub(crate) const fn as_bits(self) -> u32 {
        self.0
    }
}

impl std::fmt::Display for TypeId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.as_bits())
    }
}
