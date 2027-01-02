//! The type-alias frame — `pub(..)? type Name = Target;`, a
//! transparent alias or a bound-only `A | B` union. NON-GENERIC.

use super::type_::TypeFrame;
use super::{Boundary, Depth, Done, FenceKind, Frame, Inbox, RecoverReq, Step};
use crate::lexer::token::Tok;
use crate::parser::head::item_lo;
use crate::parser::{with_doc, Name, Parser};
use crate::{AliasNode, DocData, ModifierNode};

// ---- type alias ----

/// `pub(..)? type Name = Target;`: a transparent alias, or a
/// `Target` spelled `A | B` for the bound-only union. Aliases are
/// NON-GENERIC — `type Name<K, ..>` is a parse error.
pub(crate) struct TypeAliasFrame {
    modifiers: Vec<ModifierNode>,
    lo: u32,
    /// the head's name — `None` until `step` reads it
    name: Option<Name>,
    /// the resume slot (the resume-slot law) — written only by `deliver`
    inbox: Inbox,
}

impl TypeAliasFrame {
    pub(crate) fn new(modifiers: Vec<ModifierNode>) -> Self {
        TypeAliasFrame {
            modifiers,
            lo: 0,
            name: None,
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
                p.bump(); // type
                let Some(name) = p.expect_ident("a type alias name") else {
                    return self.recover(p);
                };
                self.name = Some(name);
                if p.expect(Tok::Eq).is_none() {
                    return self.recover(p);
                }
                Step::Push(Frame::Type(TypeFrame::new_bound(p)))
            }
            Some(d) => {
                let d = match d {
                    Done::Fenced(f) => p.item_fenced(f),
                    other => other,
                };
                match d {
                    Done::Item(e, dep) => Step::Pop(Done::Item(e, dep)),
                    Done::Ty(ty, _) => {
                        p.expect(Tok::Semi);
                        let node = with_doc!(
                            p,
                            AliasNode {
                                span: p.span_from(self.lo),
                                modifiers: std::mem::take(&mut self.modifiers),
                                name: self
                                    .name
                                    .expect("the step read the name before the node allocates"),
                                target: ty,
                                doc: DocData::default(),
                            }
                        );
                        Step::Pop(Done::Item(p.alloc(node), Depth::ZERO))
                    }
                    Done::Failed => self.recover(p),
                    _ => unreachable!("type alias frame receives a type"),
                }
            }
        }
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
