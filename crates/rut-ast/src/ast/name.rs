//! The name vocabulary — one value per recorded name.
//!
//! A name in the tree is the interner id AND the token's own span,
//! paired. [`Name`] is that pairing as one value: the decl nodes'
//! `name` field, the method call's member, the path segment's head —
//! every former `name` + `name_span` sibling pair or anonymous id/span
//! tuple reads through it (`n.name.ident` / `n.name.span`).

use crate::lexer::span::Span;

/// one name — the interner id and the token's own span, one value.
/// Identity is the id (span is lexical position): two occurrences of
/// one spelling compare equal and hash alike.
#[derive(Clone, Copy, Debug)]
pub struct Name {
    pub ident: crate::IdentId,
    pub span: Span,
}

impl PartialEq for Name {
    fn eq(&self, other: &Self) -> bool {
        self.ident == other.ident
    }
}
impl Eq for Name {}
impl std::hash::Hash for Name {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.ident.hash(state);
    }
}
