//! `enum` — the member list is SLOTS: members are real nodes with
//! their own spans (`EnumMemberNode`), and a broken member region is a
//! `MemberRef::Error` beside the survivors (the uniform recovery law).

use super::modifier::{item_vis, ModifierNode};
use super::{ItemRef, Vis};
use crate::ast::doc::DocData;
use crate::ast::error::ErrorNode;
use crate::ast::handle::{AnyHandle, Handle, NodeChildren};
use crate::lexer::span::Span;
use crate::slot_alloc;
use crate::Name;

/// `pub? enum Name { A, B, .. }`
#[derive(Clone, Debug)]
pub struct EnumNode {
    /// starts at the item's FIRST token — the leading modifier when
    /// one is spelled, `enum` otherwise
    pub span: Span,
    /// the `{..}` region, braces included — the head slice's right cut
    pub body_span: Span,
    /// did the frame eat the member list's own `}`? `false` when the
    /// parse closed the list at EOF — the enum is still open
    pub closed: bool,
    /// the modifier chain in source order — `vis()` derives from it
    pub modifiers: Vec<ModifierNode>,
    pub name: Name,
    pub members: Vec<MemberRef>,
    pub doc: DocData,
}

impl EnumNode {
    /// the spelled item visibility — `Vis::Self_` when unannotated
    pub fn vis(&self) -> Vis {
        item_vis(&self.modifiers)
    }
}

/// one enum member — a node since v2 (its name is recorded at parse;
/// the ordered-token-matching recovery is gone).
#[derive(Clone, Debug)]
pub struct EnumMemberNode {
    pub span: Span,
    pub name: Name,
    pub doc: DocData,
}

/// the member slot — a member or an ErrorNode in its place
#[derive(Clone, Copy, Debug)]
pub enum MemberRef {
    Member(Handle<EnumMemberNode>),
    Error(Handle<ErrorNode>),
}

impl MemberRef {
    /// the universal address — the tree index's walk currency
    pub fn any(self) -> AnyHandle {
        crate::slot_any!(self, MemberRef::Member, MemberRef::Error)
    }
    /// the slot's structural children — each variant's node hands the
    /// walk its own declaration
    pub fn children(self, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        crate::slot_children!(self, ast, visit, MemberRef::Member, MemberRef::Error)
    }
    pub fn span(self, ctx: &crate::Ast) -> Span {
        match self {
            MemberRef::Member(h) => h.span(ctx),
            MemberRef::Error(h) => h.span(ctx),
        }
    }
    pub fn as_member(self) -> Option<Handle<EnumMemberNode>> {
        match self {
            MemberRef::Member(h) => Some(h),
            MemberRef::Error(_) => None,
        }
    }
}

slot_alloc!(EnumMemberNode, MemberRef::Member);
slot_alloc!(EnumNode, ItemRef::Enum);

impl NodeChildren for EnumNode {
    fn children(h: Handle<Self>, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        for &m in &h.get(ast).members {
            visit(m.any());
        }
    }
}

impl NodeChildren for EnumMemberNode {
    fn children(_h: Handle<Self>, _ast: &crate::Ast, _visit: &mut dyn FnMut(AnyHandle)) {}
}
