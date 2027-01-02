//! The `export` frame — the keyword records its modifier
//! (`export` / `export(pkg)`) and hands the chain to the item it
//! marks, or to the re-export edge; the frame owns the export's
//! policy.

use super::{Boundary, Done, FenceKind, Frame, ImportFrame, RecoverReq, Step};
use crate::lexer::token::Tok;
use crate::parser::head::{ItemHead, ItemHeadKind};
use crate::parser::Parser;
use crate::{ModKind, ModifierNode};

/// THE EXPORT POLICY's accepted set: the declaration kinds `export` marks
fn marks(kind: ItemHeadKind) -> bool {
    matches!(
        kind,
        ItemHeadKind::Const
            | ItemHeadKind::Type
            | ItemHeadKind::Enum
            | ItemHeadKind::Struct
            | ItemHeadKind::Interface
            | ItemHeadKind::Fn
            | ItemHeadKind::AsyncFn
            | ItemHeadKind::HostFn
            | ItemHeadKind::HostAsyncFn
            | ItemHeadKind::IntrinsicFn
            | ItemHeadKind::IntrinsicStruct
            | ItemHeadKind::IntrinsicPrimitive
    )
}

/// `export` at a module-item head: the keyword records its modifier
/// (`export` / `export(pkg)`) and hands the chain to the item it
/// marks — or to the re-export edge (`export { .. } from "…"`,
/// `export * as x from "…"`). The frame owns the export's policy.
pub(crate) struct ExportFrame {
    lo: u32,
}

impl ExportFrame {
    pub(crate) fn new() -> Self {
        ExportFrame { lo: 0 }
    }

    pub(crate) fn step(&mut self, p: &mut Parser) -> Step {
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
        match p.item_head() {
            // the declarations `export` marks enter their own frames with the
            // modifier aboard — THE ENTRY TABLE
            ItemHead::Declaration { kind, .. } if marks(kind) => {
                Step::Push(Frame::entered(p, kind, mods))
            }
            // `export` marks no import edge, no second visibility, no offer
            ItemHead::Declaration { kind, .. } => {
                p.err_with(p.span(), |_p| {
                    format!(
                        "`export` must precede a declaration, found `{}`",
                        kind.word()
                    )
                });
                self.recover(p)
            }
            ItemHead::Refused { kind } => match kind {
                // `export let` is no declaration (P7); the head is consumed
                ItemHeadKind::ModuleLet => {
                    p.err_here(
                        "`export let` is no declaration — a package constant is declared \
                         with `export const NAME: T = value;`",
                    );
                    p.bump();
                    self.recover(p)
                }
                _ => {
                    p.err_with(p.span(), |p| {
                        format!(
                            "`export` must precede a declaration, found {}",
                            p.describe_here()
                        )
                    });
                    self.recover(p)
                }
            },
            // the re-export edge: `export { A } from "x"` / `export * as x from "x"` —
            // the keyword is consumed, the clause is ahead
            ItemHead::None if matches!(p.tok(), Tok::LBrace | Tok::Star) => {
                Step::Push(Frame::Import(ImportFrame::after_export(mods)))
            }
            ItemHead::None => {
                p.err_with(p.span(), |p| {
                    format!(
                        "`export` must precede a declaration, found {}",
                        p.describe_here()
                    )
                });
                self.recover(p)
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

    pub(crate) fn absorb(&mut self, p: &mut Parser, d: Done) -> Step {
        match d {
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
        }
    }
}
