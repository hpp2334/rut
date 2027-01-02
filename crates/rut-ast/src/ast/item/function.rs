//! Free functions — `fn Name<..>(params) -> T { body }` and the
//! crossing signatures; the linkage rides the modifier chain. The
//! parameter vocabulary is `param.rs`.

use super::modifier::{item_is_async, item_linkage, item_vis, Linkage, ModKind, ModifierNode};
use super::param::ParamRef;
use super::{ItemRef, Vis};
use crate::ast::doc::DocData;
use crate::ast::expr::BlockNode;
use crate::ast::handle::{AnyHandle, Handle, NodeChildren};
use crate::ast::ty::TyRef;
use crate::lexer::span::Span;
use crate::slot_alloc;
use crate::Name;

/// `pub(..)? async? offer? fn Name<..>(params) -> T { body }` — or
/// the crossing signature (`host fn f(..);`): one node per kind; the
/// linkage rides the modifier chain. The bodiless `;` signatures are
/// legal spelling everywhere — a bodyless *plain* `fn` is the
/// checker's gate (builtin's compiler-lowered intrinsic surface).
#[derive(Clone, Debug)]
pub struct FnNode {
    /// starts at the item's FIRST token — the leading modifier when
    /// one is spelled, `fn` otherwise
    pub span: Span,
    /// the modifier chain in source order — `vis()`/`is_async()`/
    /// `is_offer()`/`linkage()` derive from it
    pub modifiers: Vec<ModifierNode>,
    pub name: Name,
    pub generics: Vec<Name>,
    /// inline admission-only bounds (`fn f<T requires A | B>(..)`)
    pub bounds: Vec<(Name, TyRef)>,
    pub params: Vec<ParamRef>,
    pub ret: Option<TyRef>,
    /// `None` for the bodiless signatures (`fn f(..);` — the host
    /// rows and builtin's intrinsic surface) — the `;` closed them
    pub body: Option<Handle<BlockNode>>,
    /// did the body's block eat its own `}`? `false` when the parse
    /// closed the body at EOF — the fn is still open; `true` for the
    /// bodiless signature (the `;` closed it) and the synthesized
    /// bodiless fn of an EOF-truncated body
    pub closed: bool,
    pub doc: DocData,
}

impl FnNode {
    /// the spelled item visibility — `Vis::Self_` when unannotated
    pub fn vis(&self) -> Vis {
        item_vis(&self.modifiers)
    }
    /// spelled `async`?
    pub fn is_async(&self) -> bool {
        item_is_async(&self.modifiers)
    }
    /// spelled `offer`? — the host-callable surface
    pub fn is_offer(&self) -> bool {
        self.modifiers
            .iter()
            .any(|m| matches!(m.kind, ModKind::Offer))
    }
    /// the spelled linkage — `Plain` / `Host` / `Intrinsic`
    /// (`host fn`, `intrinsic fn`)
    pub fn linkage(&self) -> Linkage {
        item_linkage(&self.modifiers)
    }
}

slot_alloc!(FnNode, ItemRef::Fn);

impl NodeChildren for FnNode {
    fn children(h: Handle<Self>, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        let d = h.get(ast);
        for &(_, t) in &d.bounds {
            visit(t.any());
        }
        for &p in &d.params {
            visit(p.any());
        }
        if let Some(r) = d.ret {
            visit(r.any());
        }
        if let Some(b) = d.body {
            visit(b.any());
        }
    }
}
