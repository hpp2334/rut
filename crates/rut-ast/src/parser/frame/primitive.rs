//! The `intrinsic primitive` frame — the one spelling of a boot
//! primitive: ambient by kind, method signatures only.

use super::method::MethodFrame;
use super::{Boundary, Depth, Done, FenceKind, Frame, FrameEntry, Inbox, RecoverReq, Step};
use crate::lexer::span::Span;
use crate::lexer::token::Tok;
use crate::parser::{with_doc, Name, Parser, UNCLOSED_BRACE_MSG};
use crate::{DocData, ItemRef, MethodRef, ModifierNode, PrimitiveNode};

/// `intrinsic primitive <boot> { fn sig(..); .. }` — the one spelling of
/// a boot primitive. Ambient by kind: no visibility, no modifiers. The
/// body is method signatures only (with and without `self`), exactly
/// the surface primitive body the grammar always parsed.
pub(crate) struct PrimitiveFrame {
    /// the item's first-token lo — the `intrinsic` keyword (the node's
    /// span covers the whole spelling)
    lo: u32,
    /// the head's name — `None` until `step` reads it
    name: Option<Name>,
    /// `intrinsic primitive map<K, V>` — the type parameters (bounds
    /// rejected, exactly the interface lane)
    generics: Vec<Name>,
    members: Vec<MethodRef>,
    /// the brace body's left boundary — the `{` (hi recorded at the
    /// pop); the node's `body_span`
    body_lo: u32,
    /// the body's own `{` landed — a missing opener was already diagnosed
    /// by `expect(Tok::LBrace)` and owns no second closer row
    braced: bool,
    /// the current member's entry transaction
    pub(crate) entry: FrameEntry,
    /// a failed header fences as the whole primitive ITEM
    recovering_item: bool,
    /// the resume slot (the resume-slot law) — written only by `deliver`
    inbox: Inbox,
}

impl PrimitiveFrame {
    pub(crate) fn new(lo: u32) -> Self {
        PrimitiveFrame {
            lo,
            name: None,
            generics: Vec::new(),
            members: Vec::new(),
            body_lo: 0,
            braced: false,
            entry: FrameEntry {
                diag_len: 0,
                opener: Span::new(0, 0),
            },
            recovering_item: false,
            inbox: Inbox::EMPTY,
        }
    }

    fn recover_item(&mut self, p: &mut Parser) -> Step {
        self.recovering_item = true;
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
                self.entry = FrameEntry::capture(p);
                p.bump(); // primitive — the lo already covers a leading `intrinsic`
                let Some(name) = p.expect_ident("a primitive name") else {
                    return self.recover_item(p);
                };
                self.name = Some(name);
                if matches!(p.tok(), Tok::Lt) {
                    let (generics, _pending) = p.generic_params(false, "primitive");
                    self.generics = generics;
                }
                match p.expect(Tok::LBrace) {
                    Some(s) => {
                        self.body_lo = s.lo;
                        self.braced = true;
                    }
                    None => return self.recover_item(p),
                }
                self.members_top(p)
            }
            Some(d) => {
                let d = match d {
                    Done::Fenced(f) => p.item_fenced(f),
                    other => other,
                };
                match d {
                    Done::Item(ItemRef::Error(h), _) => {
                        if self.recovering_item {
                            return Step::Pop(Done::Item(ItemRef::Error(h), Depth::ZERO));
                        }
                        self.members_top(p)
                    }
                    Done::Method(m, _) => {
                        self.members.push(m);
                        self.members_top(p)
                    }
                    Done::Item(i, dep) => Step::Pop(Done::Item(i, dep)),
                    Done::Failed => Step::Recover(RecoverReq {
                        kind: FenceKind::Item,
                        region_lo: self.entry.opener.lo,
                        offender: p.span(),
                        boundary: Boundary::Semicolon,
                    }),
                    d => unreachable!("primitive frame received the wrong child: {d:?}"),
                }
            }
        }
    }

    fn members_top(&mut self, p: &mut Parser) -> Step {
        let closed = p.eat_punct(Tok::RBrace);
        if closed || p.at_eof() {
            if !closed && self.braced {
                p.err(
                    Span::new(self.body_lo, self.body_lo + 1),
                    UNCLOSED_BRACE_MSG,
                );
            }
            let node = with_doc!(
                p,
                PrimitiveNode {
                    span: p.span_from(self.lo),
                    body_span: p.span_from(self.body_lo),
                    closed,
                    name: self
                        .name
                        .expect("the step read the name before the node allocates"),
                    generics: std::mem::take(&mut self.generics),
                    members: std::mem::take(&mut self.members),
                    doc: DocData::default(),
                }
            );
            return Step::Pop(Done::Item(p.alloc(node), Depth::ZERO));
        }
        self.entry = FrameEntry::capture(p);
        let member_lo = p.span().lo;
        let mods = p.scan_primitive_member_mods();
        if p.at_kw("function") {
            return Step::Push(Frame::Method(MethodFrame::new(
                mods, member_lo, false, false,
            )));
        }
        p.err_with(p.span(), |p| {
            format!("expected a method declaration, found {}", p.describe_here())
        });
        Step::Recover(RecoverReq {
            kind: FenceKind::Item,
            region_lo: self.entry.opener.lo,
            offender: p.span(),
            boundary: Boundary::Semicolon,
        })
    }
}

impl Parser<'_> {
    /// signature body takes no other modifier. The cursor sits at the
    /// member's first token; it lands at `function` or the refusal.
    pub(crate) fn scan_primitive_member_mods(&mut self) -> Vec<ModifierNode> {
        let mut mods: Vec<ModifierNode> = Vec::new();
        if self.at_kw("async") {
            mods.push(self.take_async_modifier());
        }
        mods
    }
}
