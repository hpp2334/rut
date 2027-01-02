//! The `interface` frame — generics without bounds, then the
//! bodiless-member body.

use super::type_body::{BodyMode, TypeBodyFrame};
use super::{Boundary, Depth, Done, FenceKind, Frame, Inbox, RecoverReq, Step};
use crate::lexer::token::Tok;
use crate::parser::head::item_lo;
use crate::parser::{with_doc, Name, Parser};
use crate::{DocData, InterfaceNode, ModifierNode};

// ---- interface ----

pub(crate) struct InterfaceFrame {
    modifiers: Vec<ModifierNode>,
    lo: u32,
    /// the head's name — `None` until `step` reads it
    name: Option<Name>,
    generics: Vec<Name>,
    /// the resume slot (the resume-slot law) — written only by `deliver`
    inbox: Inbox,
}

impl InterfaceFrame {
    pub(crate) fn new(modifiers: Vec<ModifierNode>) -> Self {
        InterfaceFrame {
            modifiers,
            lo: 0,
            name: None,
            generics: Vec::new(),
            inbox: Inbox::EMPTY,
        }
    }

    fn recover_item(&mut self, p: &mut Parser) -> Step {
        Step::Recover(RecoverReq {
            kind: FenceKind::Item,
            region_lo: self.lo,
            offender: p.span(),
            boundary: Boundary::NextBoundary,
        })
    }

    /// The driver's one write into this frame (`Frame::deliver`).
    pub(super) fn deliver(&mut self, d: Done) {
        self.inbox.deliver(d)
    }

    pub(crate) fn step(&mut self, p: &mut Parser) -> Step {
        match self.inbox.take() {
            None => {
                self.lo = item_lo(&self.modifiers, p.span().lo);
                p.bump(); // interface
                let Some(name) = p.expect_ident("an interface name") else {
                    return self.recover_item(p);
                };
                self.name = Some(name);
                if matches!(p.tok(), Tok::Lt) {
                    let (gens, pending) = p.generic_params(false, "interface");
                    self.generics = gens;
                    debug_assert!(pending.is_none(), "rejected bounds never suspend");
                }
                Step::Push(Frame::TypeBody(TypeBodyFrame::new(BodyMode::Interface)))
            }
            Some(d) => {
                let d = match d {
                    Done::Fenced(f) => p.item_fenced(f),
                    other => other,
                };
                match d {
                    Done::Item(e, dep) => Step::Pop(Done::Item(e, dep)),
                    Done::Body(_, methods, body_span, closed, _) => {
                        let node = with_doc!(
                            p,
                            InterfaceNode {
                                span: p.span_from(self.lo),
                                body_span,
                                closed,
                                modifiers: std::mem::take(&mut self.modifiers),
                                name: self
                                    .name
                                    .expect("the step read the name before the node allocates"),
                                generics: std::mem::take(&mut self.generics),
                                methods,
                                doc: DocData::default(),
                            }
                        );
                        Step::Pop(Done::Item(p.alloc(node), Depth::ZERO))
                    }
                    Done::Failed => self.recover_item(p),
                    _ => unreachable!("interface frame receives a body"),
                }
            }
        }
    }
}
