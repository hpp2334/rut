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
//! linked program's ids, with no rebase anywhere.
//!
//! [`MAX_SCOPE`] is the RESERVED sentinel scope (never mounted; the
//! compiler guards allocation at this budget), which is what keeps the
//! `u32::MAX` sentinels (`HOST_BOX_TID`) unreachable.

/// Bits reserved for the local index; the rest are the scope.
pub const LOCAL_BITS: u32 = 20;
/// Largest local index inside one scope.
pub const LOCAL_MASK: u32 = (1 << LOCAL_BITS) - 1;
/// The reserved scope of the boot/prelude table.
pub const BOOT_SCOPE: ScopeId = 0;
/// Largest representable scope — the RESERVED sentinel scope, never
/// mounted (`HOST_BOX_TID` spells its last id; the compiler guards
/// allocation at this budget).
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
    /// validation: the load gate bounds-checks the ids bytes carry.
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boot_ids_pack_to_themselves() {
        for d in 0..16u32 {
            assert_eq!(TypeId::pack(BOOT_SCOPE, d).as_bits(), d);
            assert_eq!(TypeId::from_bits(d).scope_id(), BOOT_SCOPE);
            assert_eq!(TypeId::from_bits(d).local_id(), d);
        }
    }

    #[test]
    fn round_trips_a_module_id() {
        let id = TypeId::pack(3, 4097);
        assert_eq!(id.scope_id(), 3);
        assert_eq!(id.local_id(), 4097);
        assert_eq!(TypeId::pack(id.scope_id(), id.local_id()), id);
    }

    #[test]
    fn display_prints_the_bits() {
        assert_eq!(TypeId::from_bits(18).to_string(), "18");
        assert_eq!(TypeId::pack(BOOT_SCOPE, 15).to_string(), "15");
        let id = TypeId::pack(3, 4097);
        assert_eq!(id.to_string(), id.as_bits().to_string());
    }
}
