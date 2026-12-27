//! The symbol table: a string interner whose ids are the compiler's
//! name representation.
//!
//! [`IdentId`] replaces name `String`s everywhere a name is *compared* or
//! *keyed* — type names, field names, trait-method names, function names,
//! exports. The one-way law: text enters only through [`Interner::intern`]
//! (and [`Interner::lookup`] answers the forward door); nothing reads a
//! name's spelling back out of an id. A row that speaks carries a
//! [`Name`] — the id compares, its label speaks.
//!
//! Identity is per table: the same spelling IS the same id **within one
//! table**, and ids from two tables are unrelated. Tables are per unit (a
//! formatter run, an LSP world, a compiler package); [`Name::in_names`] is
//! the door between two — it re-interns the spelling the `Name` already
//! carries.
//!
//! The interner pre-interns a fixed **well-known table**, so
//! ids `0..WELL_KNOWN.len()` mean the same name in every interner instance.
//! Special names (`self`, `Self`, `nil`, the primitive members, the
//! primitives) compare as `IdentId` equality — never by text:
//!
//! ```
//! use rut_ir::{Interner, Name, sym};
//! let mut i = Interner::new();
//! assert_eq!(i.intern("Self"), sym::SELF_TY); // already interned
//! assert_eq!(i.lookup("len"), Some(sym::LEN));
//! let n = Name::new(i.intern("Point"), "Point");
//! assert_eq!(n.text.as_ref(), "Point");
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

/// String interner — names are indices, not `String` keys. One
/// direction only: text in (`intern`), id out (`intern`/`lookup`).
#[derive(Debug, Clone, PartialEq)]
pub struct Interner {
    map: std::collections::HashMap<Box<str>, IdentId>,
    next: u32,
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
            map: std::collections::HashMap::new(),
            next: 0,
        };
        for s in WELL_KNOWN {
            i.intern(s);
        }
        i
    }

    pub fn intern(&mut self, s: &str) -> IdentId {
        if let Some(id) = self.map.get(s) {
            return *id;
        }
        let id = IdentId(self.next);
        self.next += 1;
        self.map.insert(s.into(), id);
        id
    }

    /// Lookup — find an existing name's id; `None` when not interned.
    pub fn lookup(&self, s: &str) -> Option<IdentId> {
        self.map.get(s).copied()
    }
}

/// An IR name — the id compares, the text speaks. `Eq`/`Hash`/`Ord`
/// by `id` (within one table the same spelling IS the same id, so the
/// text never takes part in identity); a row that carries one can
/// speak its label without a lookup context. Two tables are unrelated:
/// crossing a table re-mints the name through [`Name::in_names`].
#[derive(Clone, Debug)]
pub struct Name {
    pub id: IdentId,
    pub text: Box<str>,
}

impl Name {
    pub fn new(id: IdentId, text: impl Into<Box<str>>) -> Name {
        Name {
            id,
            text: text.into(),
        }
    }

    /// Re-mint this name in another table: the spelling interned, the
    /// label kept (N5). A well-known id answers itself.
    pub fn in_names(&self, names: &mut Interner) -> Name {
        Name::new(names.intern(&self.text), self.text.clone())
    }
}

impl PartialEq for Name {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}
impl Eq for Name {}
impl std::hash::Hash for Name {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.id.hash(state);
    }
}
impl PartialOrd for Name {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Name {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.id.cmp(&other.id)
    }
}

mod well_known;
pub use well_known::*;
