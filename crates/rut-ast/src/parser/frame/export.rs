//! The `export` frame — the keyword records its modifier
//! (`export` / `export(pkg)`) and hands the chain to the item it
//! marks, or to the re-export edge.

use super::{Boundary, Done, FenceKind, Inbox, RecoverReq, Step};
use crate::parser::Parser;
use crate::{ModKind, ModifierNode};

/// `export` at a module-item head: the keyword records its modifier
/// (`export` / `export(pkg)`) and hands the chain to the item it
/// marks — or to the re-export edge (`export { .. } from "…"`,
/// `export * as x from "…"`).
pub(crate) struct ExportFrame {
    lo: u32,
    /// the resume slot (the resume-slot law) — written only by `deliver`
    inbox: Inbox,
}

impl ExportFrame {
    pub(crate) fn new() -> Self {
        ExportFrame {
            lo: 0,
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
                let lo = p.span().lo;
                self.lo = lo;
                p.bump(); // export
                let vis = p.scope_after_head("export");
                // the modifier's span covers the whole spelling (the `(..)`
                // scope included) — recorded here and handed to the item frame
                // (the item nodes store their modifiers; no flag fields)
                let mods = vec![ModifierNode {
                    span: p.span_from(lo),
                    kind: ModKind::Export(vis),
                }];
                match p.classify_export(mods) {
                    Some(fr) => Step::Push(fr),
                    None => self.recover(p),
                }
            }
            Some(d) => match d {
                Done::Item(i, dep) => Step::Pop(Done::Item(i, dep)),
                // the fence stays a value: the module frame keeps (lands) it
                // — or drops it behind an Error slot, the fence bound
                Done::Fenced(f) => Step::Pop(Done::Fenced(f)),
                Done::Failed => Step::Recover(RecoverReq {
                    kind: FenceKind::Item,
                    region_lo: self.lo,
                    offender: p.span(),
                    boundary: Boundary::NextBoundary,
                }),
                _ => Step::Pop(Done::Failed),
            },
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
