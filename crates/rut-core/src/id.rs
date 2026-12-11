//! Scope-qualified ids.
//!
//! Every module numbers its own types/functions/traits from 0. To link
//! independently-compiled modules without rewriting each id by hand, an id
//! is `(scope, local)`: the high bits name the module's **scope**, the low
//! bits the index inside it. Scope 0 is reserved for the shared **boot**
//! table (`TypeTable::boot`), so a boot id packs to itself
//! (`PackedId::pack(0, d).bits() == d`) and every module's `i32` is the
//! same id.
//!
//! A scope is a stable module identifier, not a link-time detail: the
//! compiler emits `(scope, local)` references, and link turns each into a
//! dense global index via a per-scope base table (one base per kind).
//! [`PackedId`] is that pair packed into one `u32` — the packing is the
//! invariant, so composing and decomposing happens only at the named
//! doors; `bits`/`from_bits` are the crossings for the `u32` lanes
//! (`TypeId` and friends).

/// Bits reserved for the local index; the rest are the scope.
pub const LOCAL_BITS: u32 = 20;
/// Largest local index inside one scope.
pub const LOCAL_MASK: u32 = (1 << LOCAL_BITS) - 1;
/// The reserved scope of the boot/prelude table.
pub const BOOT_SCOPE: ScopeId = 0;
/// Largest representable scope.
pub const MAX_SCOPE: u32 = u32::MAX >> LOCAL_BITS;

/// A module (or the boot table) identifier.
pub type ScopeId = u16;

/// A scope-qualified id: `(scope, local)` packed into one `u32`.
///
/// The field is private — the packing is the invariant — so an id is
/// built only through [`PackedId::pack`] and read only through
/// [`PackedId::scope`]/[`PackedId::local`]; [`PackedId::bits`] and
/// [`PackedId::from_bits`] are the doors for the `u32` lanes.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct PackedId(u32);

impl PackedId {
    /// Compose `(scope, local)` into one id.
    #[inline]
    pub const fn pack(scope: ScopeId, local: u32) -> Self {
        Self(((scope as u32) << LOCAL_BITS) | (local & LOCAL_MASK))
    }

    /// The scope half of the id.
    #[inline]
    pub const fn scope(self) -> ScopeId {
        (self.0 >> LOCAL_BITS) as ScopeId
    }

    /// The local half of the id.
    #[inline]
    pub const fn local(self) -> u32 {
        self.0 & LOCAL_MASK
    }

    /// True when the id names the shared boot table.
    #[inline]
    pub const fn is_boot(self) -> bool {
        self.scope() == BOOT_SCOPE
    }

    /// The packed `u32` (the door for the `u32` lanes).
    #[inline]
    pub const fn bits(self) -> u32 {
        self.0
    }

    /// The door back from a `u32` lane.
    #[inline]
    pub const fn from_bits(bits: u32) -> Self {
        Self(bits)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boot_ids_pack_to_themselves() {
        for d in 0..16u32 {
            assert_eq!(PackedId::pack(BOOT_SCOPE, d).bits(), d);
            assert!(PackedId::from_bits(d).is_boot());
            assert_eq!(PackedId::from_bits(d).local(), d);
        }
    }

    #[test]
    fn round_trips_a_module_id() {
        let id = PackedId::pack(3, 4097);
        assert_eq!(id.scope(), 3);
        assert_eq!(id.local(), 4097);
    }
}
