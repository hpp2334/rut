//! The recovery marker — where the hole sits (D10).
//!
//! An `ErrorNode` occupies a child SLOT (`ItemRef::Error`,
//! `StmtRef::Error`, `ExprRef::Error`, `ParamRef::Error`, …) and says:
//! this region did not parse; here is its span and its diags. The
//! RECOVERY LADDER: damage to a construct's PARTS → an ErrorNode in
//! the member slot, the construct allocates anyway (RECOVERED); damage
//! to a construct's IDENTITY (its name) → the construct never
//! allocates, the region becomes an ErrorNode at its stream position
//! (FENCED); LEX damage → a root-level ErrorNode. An ErrorNode is a
//! marked wrapper, never a fake construct.

use crate::ast::handle::{AnyHandle, Handle, NodeChildren};
use crate::lexer::diag::Diag;
use crate::lexer::span::Span;

#[derive(Clone, Debug)]
pub struct ErrorNode {
    pub span: Span,
    pub diags: Vec<Diag>,
}

use crate::plain_alloc;
plain_alloc!(ErrorNode);

impl NodeChildren for ErrorNode {
    /// the recovery marker is a leaf — the fence carries its diags, no
    /// children
    fn children(_h: Handle<Self>, _ast: &crate::Ast, _visit: &mut dyn FnMut(AnyHandle)) {}
}
