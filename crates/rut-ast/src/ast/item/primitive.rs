//! `intrinsic primitive <boot> { .. }` — a boot primitive's surface
//! statement (`string`/`bytes`/`opaque`): NOT a struct. Ambient by
//! kind: the grammar takes no visibility and no modifiers; `intrinsic`
//! is the one linkage spelling.

use super::method::MethodRef;
use super::ItemRef;
use crate::ast::doc::DocData;
use crate::ast::handle::{AnyHandle, Handle, NodeChildren};
use crate::lexer::span::Span;
use crate::{slot_alloc, Name};

/// `intrinsic primitive <boot> { .. }` — a boot primitive's surface
/// statement (`string`/`bytes`/`opaque`): NOT a struct. Ambient by kind:
/// the grammar takes no visibility and no modifiers; `intrinsic` is the
/// one linkage spelling.
#[derive(Clone, Debug)]
pub struct PrimitiveNode {
    /// starts at the item's FIRST token — the `intrinsic` keyword
    pub span: Span,
    /// the `{..}` region, braces included — the head slice's right cut
    pub body_span: Span,
    /// did the frame eat the member list's own `}`? `false` when the
    /// parse closed the list at EOF — the item is still open
    pub closed: bool,
    pub name: Name,
    /// the primitive's type parameters (`primitive map<K, V>`) — bounds
    pub generics: Vec<Name>,
    pub members: Vec<MethodRef>,
    pub doc: DocData,
}

impl NodeChildren for PrimitiveNode {
    fn children(h: Handle<Self>, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        for &m in &h.get(ast).members {
            visit(m.any());
        }
    }
}

slot_alloc!(PrimitiveNode, ItemRef::Primitive);
