//! The `enum` frame — the member list is SLOTS with its own fence
//! bound, and the body's `{..}` region is the node's `body_span`.

use super::{Boundary, Depth, Done, FenceKind, FrameEntry, Inbox, RecoverReq, Step};
use crate::lexer::span::Span;
use crate::lexer::token::Tok;
use crate::parser::head::item_lo;
use crate::parser::{with_doc, Name, Parser};
use crate::{DocData, EnumNode, ItemRef, MemberRef, ModifierNode};

// ---- enum ----

#[derive(Clone, Copy)]
enum EnumRecover {
    MemberError,
    Tail,
}

pub(crate) struct EnumFrame {
    modifiers: Vec<ModifierNode>,
    lo: u32,
    /// the head's name — `None` until `step` reads it
    name: Option<Name>,
    /// the body's left boundary — the `{` (hi recorded at the pop)
    body_lo: u32,
    members: Vec<MemberRef>,
    /// the member list's `}` landed — false when EOF closed the list
    /// (the enum is still open)
    closed: bool,
    /// the current transaction's entry record
    pub(crate) entry: FrameEntry,
    /// the header itself failed: the fence is an Error ITEM, not a
    /// member hole
    recovering_item: bool,
    /// what the recovery fence means when it returns to the list
    recover: Option<EnumRecover>,
    /// the member-tail diagnostic already reported at EOF
    suppress_eof_member: bool,
    /// the resume slot (the resume-slot law) — written only by `deliver`
    inbox: Inbox,
}

impl EnumFrame {
    pub(crate) fn new(modifiers: Vec<ModifierNode>) -> Self {
        EnumFrame {
            modifiers,
            lo: 0,
            name: None,
            body_lo: 0,
            members: Vec::new(),
            closed: false,
            entry: FrameEntry {
                diag_len: 0,
                opener: Span::new(0, 0),
            },
            recovering_item: false,
            recover: None,
            suppress_eof_member: false,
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
                self.entry = FrameEntry::capture(p);
                p.bump(); // enum
                let Some(name) = p.expect_ident("an enum name") else {
                    self.recovering_item = true;
                    return self.recover_item(p);
                };
                self.name = Some(name);
                // the body's left boundary — lo at the `{`, hi at the pop's `}`
                match p.expect(Tok::LBrace) {
                    Some(s) => self.body_lo = s.lo,
                    None => {
                        self.recovering_item = true;
                        return self.recover_item(p);
                    }
                }
                self.member_loop(p)
            }
            Some(d) => {
                let d = match d {
                    Done::Fenced(f) => p.item_fenced(f),
                    other => other,
                };
                let h = match d {
                    Done::Item(ItemRef::Error(h), _) => h,
                    Done::Failed => {
                        self.recovering_item = true;
                        return self.recover_item(p);
                    }
                    _ => unreachable!("enum frame pushes no children"),
                };
                if self.recovering_item {
                    return Step::Pop(Done::Item(ItemRef::Error(h), Depth::ZERO));
                }
                if let Some(EnumRecover::MemberError) = self.recover.take() {
                    // THE FENCE BOUND: the member list behind an Error drops the
                    // fence in hand once the budget overflowed
                    let last_is_error = matches!(self.members.last(), Some(MemberRef::Error(_)));
                    if !p.fence_dropped(last_is_error) {
                        self.members.push(MemberRef::Error(h));
                    }
                }
                // a payload group's trailing comma is left by the group
                // boundary; a member-error recovery consumed its own comma
                p.eat_punct(Tok::Comma);
                if !p.at_eof() {
                    self.suppress_eof_member = false;
                }
                self.member_loop(p)
            }
        }
    }

    fn member_loop(&mut self, p: &mut Parser) -> Step {
        loop {
            if p.at_eof() {
                if !self.suppress_eof_member {
                    p.err(p.span(), "expected an enum member");
                }
                self.closed = false;
                break;
            }
            if matches!(p.tok(), Tok::RBrace) {
                let sp = p.span();
                if self.members.is_empty() {
                    p.err(sp, "an enum needs at least one member");
                }
                p.bump();
                self.closed = true;
                break;
            }
            self.entry = FrameEntry::capture(p);
            let Some(m) = p.expect_ident("an enum member") else {
                // the ladder's member tier: a broken member fences
                // IN the list — the enum survives with its hole; the
                // one delimiter-aware recovery skips balanced payloads
                // to the next top-level `,` / `}`
                self.recover = Some(EnumRecover::MemberError);
                self.suppress_eof_member = false;
                return Step::Recover(RecoverReq {
                    kind: FenceKind::Item,
                    region_lo: self.entry.opener.lo,
                    offender: p.span(),
                    boundary: Boundary::Comma,
                });
            };
            let node = with_doc!(
                p,
                crate::EnumMemberNode {
                    span: m.span,
                    name: m,
                    doc: DocData::default(),
                }
            );
            self.members.push(p.alloc(node));
            match p.tok() {
                Tok::Comma => {
                    p.bump();
                }
                Tok::RBrace => {
                    p.bump();
                    self.closed = true;
                    break;
                }
                Tok::LBrace => {
                    let sp = p.span();
                    p.err(sp, "enums declare variants only — no data payloads");
                    self.recover = Some(EnumRecover::Tail);
                    self.suppress_eof_member = true;
                    return Step::Recover(RecoverReq {
                        kind: FenceKind::Item,
                        region_lo: self.entry.opener.lo,
                        offender: sp,
                        boundary: Boundary::BalancedBrace,
                    });
                }
                Tok::LParen => {
                    let sp = p.span();
                    p.err(sp, "enums declare variants only — no data payloads");
                    self.recover = Some(EnumRecover::Tail);
                    self.suppress_eof_member = true;
                    return Step::Recover(RecoverReq {
                        kind: FenceKind::Item,
                        region_lo: self.entry.opener.lo,
                        offender: sp,
                        boundary: Boundary::BalancedParen,
                    });
                }
                _ => {
                    p.err_with(p.span(), |p| {
                        format!("expected `,` or `}}`, found {}", p.describe_here())
                    });
                    self.recover = Some(EnumRecover::Tail);
                    self.suppress_eof_member = true;
                    return Step::Recover(RecoverReq {
                        kind: FenceKind::Item,
                        region_lo: self.entry.opener.lo,
                        offender: p.span(),
                        boundary: Boundary::Comma,
                    });
                }
            }
        }
        let node = with_doc!(
            p,
            EnumNode {
                span: p.span_from(self.lo),
                // braces included — the `{`..`}` region the loop just
                // consumed (a missing brace degenerates to the cut)
                body_span: p.span_from(self.body_lo),
                closed: self.closed,
                modifiers: std::mem::take(&mut self.modifiers),
                name: self
                    .name
                    .expect("the step read the name before the node allocates"),
                members: std::mem::take(&mut self.members),
                doc: DocData::default(),
            }
        );
        Step::Pop(Done::Item(p.alloc(node), Depth::ZERO))
    }
}
