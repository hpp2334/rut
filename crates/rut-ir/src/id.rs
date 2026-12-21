//! Scope-qualified ids.
//!
//! Every module numbers its own types/functions/traits from 0. To link
//! independently-compiled modules without rewriting each id by hand, an id
//! is `(scope, local)`: the high bits name the module's **scope**, the low
//! bits the index inside it. Scope 0 is reserved for the shared **boot**
//! table (`TypeTable::boot`), so a boot id packs to itself
//! (`TypeId::pack(BOOT_SCOPE, d).as_bits() == d`) and every module's `i32`
//! is the same id.
//!
//! A scope is a stable module identifier, not a link-time detail: the
//! compiler emits `(scope, local)` references and the linked program
//! mounts each unit's block under its scope — a module's ids ARE the
//! linked program's ids, with no rebase anywhere, save ONE: an
//! instantiation compiled in several units is several rows, and so is
//! an anonymous structural type (a tuple, `?T`, `[T]`, `map<K, V>`,
//! `fn(..)`) spelled in several units; link's claim keeps the first
//! unit's, and every reference to another unit's copy lands on the
//! claim (`rut_compiler::Linker` — the claim-is-total law).
//!
//! [`MAX_SCOPE`] is the id pack's budget (twelve scope bits), one past
//! the largest allocatable scope and never mounted; the compiler guards
//! scope allocation at that budget.

/// Bits reserved for the local index; the rest are the scope.
pub const LOCAL_BITS: u32 = 20;
/// Largest local index inside one scope.
pub const LOCAL_MASK: u32 = (1 << LOCAL_BITS) - 1;
/// The reserved scope of the boot/prelude table.
pub const BOOT_SCOPE: ScopeId = 0;
/// Largest representable scope — the id pack's budget (twelve scope
/// bits), one past the largest allocatable scope, never mounted.
pub const MAX_SCOPE: u32 = u32::MAX >> LOCAL_BITS;

/// A module (or the boot table) identifier.
pub type ScopeId = u16;

/// A type id — ONE packed `(scope, local)` scalar, the same bits from
/// checker to wire to machine. The bits ARE the pair: readers go through
/// [`TypeId::scope_id`] / [`TypeId::local_id`], writers through
/// [`TypeId::pack`] / [`TypeId::from_bits`], and [`TypeId::as_bits`] is
/// the raw/wire door. `Display` prints the bits, so every `{t}`
/// diagnostic keeps spelling the same number it always did.
///
/// The crate constructor is `pub(crate)` so the boot consts can spell
/// `TypeId(15)`; outside the crate the bits move only through
/// [`TypeId::from_bits`] / [`TypeId::as_bits`].
#[repr(transparent)]
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct TypeId(pub(crate) u32);

impl TypeId {
    /// The id for raw bits (the decode direction — wire, fixtures). No
    /// validation: the compiler mints every id against its own table.
    #[inline]
    pub const fn from_bits(bits: u32) -> TypeId {
        TypeId(bits)
    }

    /// The raw bits (the encode direction — wire, indexing doors).
    #[inline]
    pub const fn as_bits(self) -> u32 {
        self.0
    }

    /// Compose `(scope, local)` into one id.
    #[inline]
    pub const fn pack(scope: ScopeId, local: u32) -> TypeId {
        TypeId(((scope as u32) << LOCAL_BITS) | (local & LOCAL_MASK))
    }

    /// The scope half of the id.
    #[inline]
    pub const fn scope_id(self) -> ScopeId {
        (self.0 >> LOCAL_BITS) as ScopeId
    }

    /// The local half of the id.
    #[inline]
    pub const fn local_id(self) -> u32 {
        self.0 & LOCAL_MASK
    }
}

impl std::fmt::Display for TypeId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.as_bits())
    }
}
