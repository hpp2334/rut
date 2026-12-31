//! The compiled row label: the id compares, the text speaks.

use rut_ast::{IdentId, Interner};

/// A compiled row's name — the id compares, the text speaks. `Eq`/`Hash`/`Ord`
/// by `id` (within one table the same spelling IS the same id, so the
/// text never takes part in identity); a row that carries one can
/// speak its label without a lookup context. Two tables are unrelated:
/// crossing a table re-mints the name through [`Name::in_names`].
#[derive(Clone, Debug)]
pub(crate) struct Name {
    pub(crate) id: IdentId,
    pub(crate) text: Box<str>,
}

impl Name {
    pub(crate) fn new(id: IdentId, text: impl Into<Box<str>>) -> Name {
        Name {
            id,
            text: text.into(),
        }
    }

    /// Re-mint this name in another table: the spelling interned, the
    /// label kept (N5). A well-known id answers itself.
    pub(crate) fn in_names(&self, names: &mut Interner) -> Name {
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
