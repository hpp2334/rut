//! The name vocabulary — one value per recorded name.
//!
//! A name in the tree is the interner id AND the token's own span,
//! paired. [`Name`] is that pairing as one value: the decl nodes'
//! `name` field, the method call's member, the path segment's head —
//! every former `name` + `name_span` sibling pair or anonymous id/span
//! tuple reads through it (`n.name.ident` / `n.name.span`).

use crate::lexer::span::{ModuleFileId, ModuleFileSpan, Span};

/// one name — the interner id, the token's own span, and the module file
/// it was minted in, one value. Identity is the id (span and module file
/// are lexical position): two occurrences of one spelling compare equal
/// and hash alike.
#[derive(Clone, Copy, Debug)]
pub struct Name {
    pub ident: crate::IdentId,
    pub span: Span,
    pub module_file: ModuleFileId,
}

impl Name {
    /// the name's token WITH its module file
    pub fn module_file_span(self) -> ModuleFileSpan {
        ModuleFileSpan::new(self.module_file, self.span.lo, self.span.hi)
    }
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
