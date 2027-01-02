//! The module frame — declarations only; the root module's EOF
//! allocation IS the tree's root, and the fence bound applies at the
//! item list the same way it does everywhere.

use super::{Boundary, Done, FenceKind, FrameEntry, RecoverReq, Step};
use crate::lexer::span::Span;
use crate::parser::Parser;
use crate::ItemRef;

pub(crate) struct ModuleFrame {
    items: Vec<ItemRef>,
    /// the current item's entry transaction (pos/diag watermark/opener)
    pub(crate) entry: FrameEntry,
}

impl ModuleFrame {
    pub(crate) fn new(pre_items: Vec<ItemRef>) -> Self {
        ModuleFrame {
            items: pre_items,
            entry: FrameEntry {
                pos: 0,
                diag_len: 0,
                opener: Span::new(0, 0),
            },
        }
    }

    pub(crate) fn step(&mut self, p: &mut Parser) -> Step {
        if p.at_eof() {
            let m = crate::ModuleNode {
                span: Span::new(0, p.span().hi),
                items: std::mem::take(&mut self.items),
            }
            .alloc_plain(&mut p.ast);
            return Step::Pop(Done::Root(m));
        }
        self.entry = FrameEntry::capture(p);
        match p.classify_item() {
            Some(fr) => Step::Push(fr),
            None => self.recover(p),
        }
    }

    pub(crate) fn absorb(&mut self, p: &mut Parser, d: Done) -> Step {
        match d {
            Done::Item(i, _) => {
                // a nested item frame forwards its fenced child as a
                // typed Error slot: THE FENCE BOUND applies at the list
                // the same way — real items always push
                let last_is_error = matches!(self.items.last(), Some(ItemRef::Error(_)));
                if !matches!(i, ItemRef::Error(_)) || !p.fence_dropped(last_is_error) {
                    self.items.push(i);
                }
            }
            Done::Fenced(f) => {
                // THE FENCE BOUND: after the budget overflowed, the items
                // list whose last slot is already an Error keeps that one
                // and drops the fence in hand — nothing lands
                let last_is_error = matches!(self.items.last(), Some(ItemRef::Error(_)));
                if !p.fence_dropped(last_is_error) {
                    let h = f.error.alloc_plain(&mut p.ast);
                    self.items.push(ItemRef::Error(h));
                }
            }
            Done::Failed => return self.recover(p),
            _ => unreachable!("module frame receives items"),
        }
        self.step(p)
    }

    /// The item-level FENCE: one driver recovery transaction. A silent
    /// failure (the frame emitted no diagnostic) gets the one generic
    /// `expected a declaration` row; a specific row suppresses it.
    fn recover(&mut self, p: &mut Parser) -> Step {
        let offender = if p.at_eof() {
            self.entry.opener
        } else {
            p.span()
        };
        if p.diags.rows().len() == self.entry.diag_len {
            p.err(offender, "expected a declaration");
        }
        Step::Recover(RecoverReq {
            kind: FenceKind::Item,
            region_lo: self.entry.opener.lo,
            offender,
            boundary: Boundary::NextBoundary,
        })
    }
}
