//! Record literals — the ONE construction form (`C { .. }`,
//! `Self { .. }`, map literals): a head type plus entries.

use super::{expr_children, ExprRef};
use crate::ast::handle::{AnyHandle, Handle, NodeChildren};
use crate::ast::ty::TyRef;
use crate::lexer::span::Span;
use crate::{slot_alloc, Name};

/// one entry of the ONE record literal — the written key expression,
/// the optional bare-name field (a data field label), whether a `:`
/// was spelled, and the value. A map entry and a data field are the
/// same entry here; the head type decides the meaning downstream.
#[derive(Clone, Debug)]
pub struct FieldInit {
    /// the written key expression — a data field's label or a map key
    pub key: ExprRef,
    /// `Some` when the key is a bare single-segment name (a data field
    /// name; also a map key variable the type lane may keep as a use)
    pub field: Option<Name>,
    /// the entry spelled `key: value` (false = the data shorthand `x`)
    pub colon: bool,
    pub value: ExprRef,
}

/// a record literal `C { .. }` / `Self { .. }` / map literal — the ONE
/// construction form (map::<K, V>{..} shares it; the resolved head type
/// decides data vs map)
#[derive(Clone, Debug)]
pub struct RecordLitNode {
    pub span: Span,
    pub ty: TyRef,
    pub fields: Vec<FieldInit>,
}

slot_alloc!(RecordLitNode, ExprRef::Record);

impl NodeChildren for RecordLitNode {
    fn children(h: Handle<Self>, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        // the head type then every entry through the one child walk:
        // an explicit key expression is a real child before its value
        visit(h.get(ast).ty.any());
        expr_children(ast, ExprRef::Record(h), &mut |c| visit(c.any()));
    }
}
