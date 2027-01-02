//! The module frame — declarations only; the frame owns the module's
//! policy (each refused head gets the module's own sentence). The root
//! module's EOF allocation IS the tree's root, and the fence bound
//! applies at the item list the same way it does everywhere.

use super::{Boundary, Done, FenceKind, Frame, FrameEntry, RecoverReq, Step};
use crate::lexer::span::Span;
use crate::parser::head::{ItemHead, ItemHeadKind};
use crate::parser::Parser;
use crate::ItemRef;

pub(crate) struct ModuleFrame {
    items: Vec<ItemRef>,
    /// the current item's entry transaction (diag watermark/opener)
    pub(crate) entry: FrameEntry,
}

impl ModuleFrame {
    pub(crate) fn new(pre_items: Vec<ItemRef>) -> Self {
        ModuleFrame {
            items: pre_items,
            entry: FrameEntry {
                diag_len: 0,
                opener: Span::new(0, 0),
            },
        }
    }

    pub(crate) fn step(&mut self, p: &mut Parser) -> Step {
        if p.at_eof() {
            let m = p.alloc(crate::ModuleNode {
                span: Span::new(0, p.span().hi),
                items: std::mem::take(&mut self.items),
            });
            return Step::Pop(Done::Root(m));
        }
        self.entry = FrameEntry::capture(p);
        match p.item_head() {
            // a declaration head enters its own frame — THE ENTRY TABLE; a
            // module item starts with no modifier aboard
            ItemHead::Declaration { kind, .. } => Step::Push(Frame::entered(p, kind, Vec::new())),
            // THE MODULE POLICY: a module contains declarations only
            ItemHead::Refused { kind } => self.refuse_head(p, kind),
            ItemHead::None => {
                p.err_with(p.span(), |p| {
                    format!("expected a declaration, found {}", p.describe_here())
                });
                self.recover(p)
            }
        }
    }

    /// THE MODULE POLICY — a module contains declarations only. Each refused
    /// head gets the module's own sentence, once; only the boot `primitive`
    /// word is consumed (the fence then starts after it). A specific row
    /// suppresses `recover`'s generic one (the entry watermark).
    fn refuse_head(&mut self, p: &mut Parser, kind: ItemHeadKind) -> Step {
        let sp = p.span();
        match kind {
            // `public` is a MEMBER modifier — at an item head it is refused
            // once, naming `export`; a scoped `public(..)` takes the same refusal
            ItemHeadKind::PublicScoped => p.err(
                sp,
                "`public` marks a struct member — a top-level declaration is exported with `export`",
            ),
            ItemHeadKind::ModuleLet => p.err(
                sp,
                "`let` is a function-local binding — a module constant is \
                 declared with `const` (`const NAME: T = value;`)",
            ),
            ItemHeadKind::StatementKeyword => p.err(
                sp,
                "statements are not allowed at module scope — modules contain declarations only",
            ),
            ItemHeadKind::PrimitiveRefused => {
                p.err(
                    sp,
                    "a boot primitive is engine-linked — spell `intrinsic primitive <name> { .. }`",
                );
                p.bump();
            }
            _ => unreachable!("a declaration head enters its frame"),
        }
        self.recover(p)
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
                    let h = p.alloc(f.error);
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
