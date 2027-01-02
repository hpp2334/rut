//! The module-level `const` frame — name, optional `: Type`, then the
//! required initializer; each stage suspends on its child.

use super::expr::{ExprFrame, ExprMode};
use super::type_::TypeFrame;
use super::{Boundary, Depth, Done, FenceKind, Frame, Inbox, RecoverReq, Step};
use crate::lexer::token::Tok;
use crate::parser::head::item_lo;
use crate::parser::{with_doc, Name, Parser};
use crate::{DocData, ModifierNode, ModuleConstNode, TyRef};

// ---- module-level `const` ----

pub(crate) struct ModuleConstFrame {
    modifiers: Vec<ModifierNode>,
    lo: u32,
    stage: ConstStage,
    /// the head's name — `None` until `step` reads it
    name: Option<Name>,
    ty: Option<TyRef>,
    /// the resume slot (the resume-slot law) — written only by `deliver`
    inbox: Inbox,
}

#[derive(Clone, Copy)]
enum ConstStage {
    Ty,
    Init,
}

impl ModuleConstFrame {
    pub(crate) fn new(modifiers: Vec<ModifierNode>) -> Self {
        ModuleConstFrame {
            modifiers,
            lo: 0,
            stage: ConstStage::Ty,
            name: None,
            ty: None,
            inbox: Inbox::EMPTY,
        }
    }

    /// The driver's one write into this frame (`Frame::deliver`).
    pub(super) fn deliver(&mut self, d: Done) {
        self.inbox.deliver(d)
    }

    pub(crate) fn step(&mut self, p: &mut Parser) -> Step {
        match self.inbox.take() {
            None => {
                self.lo = item_lo(&self.modifiers, p.span().lo);
                p.bump(); // const
                let Some(name) = p.expect_ident("a binding name") else {
                    return self.recover(p);
                };
                self.name = Some(name);
                if p.eat_punct(Tok::Colon) {
                    return Step::Push(Frame::Type(TypeFrame::new(p)));
                }
                self.eq(p)
            }
            Some(d) => {
                let d = match d {
                    Done::Fenced(f) => p.item_fenced(f),
                    other => other,
                };
                match (self.stage, d) {
                    (_, Done::Item(e, dep)) => Step::Pop(Done::Item(e, dep)),
                    (ConstStage::Ty, Done::Ty(t, _)) => {
                        self.ty = Some(t);
                        self.eq(p)
                    }
                    (ConstStage::Init, Done::Expr(init, _)) => {
                        p.expect(Tok::Semi);
                        let node = with_doc!(
                            p,
                            ModuleConstNode {
                                span: p.span_from(self.lo),
                                modifiers: std::mem::take(&mut self.modifiers),
                                name: self
                                    .name
                                    .expect("the step read the name before the node allocates"),
                                ty: self.ty.take(),
                                init,
                                doc: DocData::default(),
                            }
                        );
                        Step::Pop(Done::Item(p.alloc(node), Depth::ZERO))
                    }
                    (_, Done::Failed) => self.recover(p),
                    _ => unreachable!("module const receives a type or an initializer"),
                }
            }
        }
    }

    fn eq(&mut self, p: &mut Parser) -> Step {
        if p.expect(Tok::Eq).is_none() {
            return self.recover(p);
        }
        self.stage = ConstStage::Init;
        Step::Push(Frame::Expr(ExprFrame::new(p, ExprMode::Full)))
    }

    fn recover(&mut self, p: &mut Parser) -> Step {
        Step::Recover(RecoverReq {
            kind: FenceKind::Item,
            region_lo: self.lo,
            offender: p.span(),
            boundary: Boundary::NextBoundary,
        })
    }
}
