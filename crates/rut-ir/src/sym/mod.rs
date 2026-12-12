//! The symbol table: a string interner whose ids are the
//! compiler's universal name representation.
//!
//! [`IdentId`] replaces name `String`s everywhere a name is *compared* or
//! *keyed* — type names, field names, trait-method names, function names,
//! exports. Text survives only at the boundaries: module specifiers, host
//! binding names (`FuncCode.host`), string *values* (`ConstVal::Str`), and
//! the serialized name table.
//!
//! The interner pre-interns a fixed **well-known table**, so
//! ids `0..WELL_KNOWN.len()` mean the same name in every interner instance.
//! Special names (`self`, `Self`, `nil`, the primitive members, the
//! primitives) compare as `IdentId` equality — never by text:
//!
//! ```
//! use rut_ir::{Interner, sym};
//! let mut i = Interner::default();
//! assert_eq!(i.intern("Self"), sym::SELF_TY); // already interned
//! assert_eq!(i.name(sym::ITERATE), "iterate");
//! ```

/// The engine's one package name — the language's own surface. A
/// declaration the engine implements spells `intrinsic`, and that
/// linkage is legal only under this package (the checker's package
/// gate). The store mirror and the embedded tree answer the same
/// name; the name is reserved against user manifests.
pub const ENGINE_PKG: &str = "builtin";

/// An interned name — an index into an [`Interner`]. Ids below
/// `WELL_KNOWN.len()` are the pre-interned well-known table and are
/// valid in *every* interner; ids above are instance-local.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct IdentId(pub u32);

/// String interner — names are indices, not `String` keys.
/// Append-only: a [`&str`] borrowed from [`Interner::name`] stays valid
/// for the interner's lifetime.
#[derive(Clone, Debug, PartialEq)]
pub struct Interner {
    names: Vec<Box<str>>,
    map: std::collections::HashMap<Box<str>, IdentId>,
}

impl Default for Interner {
    fn default() -> Self {
        Interner::new()
    }
}

impl Interner {
    /// A fresh interner with the well-known table pre-interned at ids
    /// `0..WELL_KNOWN.len()` — every instance agrees on those ids.
    pub fn new() -> Interner {
        let mut i = Interner {
            names: Vec::new(),
            map: std::collections::HashMap::new(),
        };
        for s in WELL_KNOWN {
            i.intern(s);
        }
        i
    }

    /// The first instance-local id (the well-known table's length).
    pub fn well_known_len(&self) -> u32 {
        WELL_KNOWN.len() as u32
    }

    pub fn intern(&mut self, s: &str) -> IdentId {
        if let Some(id) = self.map.get(s) {
            return *id;
        }
        let id = IdentId(self.names.len() as u32);
        let owned: Box<str> = s.into();
        self.names.push(owned.clone());
        self.map.insert(owned, id);
        id
    }

    /// Lookup — find an existing name's id; `None` when not interned.
    pub fn lookup(&self, s: &str) -> Option<IdentId> {
        self.map.get(s).copied()
    }

    pub fn name(&self, id: IdentId) -> &str {
        &self.names[id.0 as usize]
    }

    /// The interned names, in id order. Ids below [`Interner::well_known_len`]
    /// are the well-known table (never serialized).
    pub fn names(&self) -> &[Box<str>] {
        &self.names
    }

    /// Restore the instance-local tail interned by [`Interner::intern`]
    /// after [`Interner::well_known_len`] — the decode side of the binary
    /// name table.
    pub fn extend_tail<I: IntoIterator<Item = Box<str>>>(&mut self, tail: I) {
        for s in tail {
            self.intern(&s);
        }
    }
}

#[cfg(test)]
mod tests;
mod well_known;
pub use well_known::*;
