//! The one recovery owner: the driver's `RecoverFrame` transaction and
//! the skipper family it drives (`skip_boundary` and the `sync_*` /
//! `skip_to_group` resyncs, plus `swallow_body`). The depth refusal's
//! skims live with the driver; this file owns the grammar fence.

use super::frame::{Boundary, Depth, Done, Fenced, RecoverReq, Step};
use crate::lexer::span::Span;
use crate::lexer::token::Tok;
use crate::parser::Parser;
use crate::ErrorNode;

/// The driver's recovery transaction. It consumes the balanced region
/// once through the one delimiter-aware skipper and answers the typed
/// `ErrorNode` fence; the parent `absorb`s it and never re-expects the
/// consumed boundary.
pub(crate) struct RecoverFrame {
    req: RecoverReq,
    diag_mark: usize,
    start_pos: usize,
}

impl RecoverFrame {
    pub(crate) fn new(req: RecoverReq, diag_mark: usize, start_pos: usize) -> Self {
        RecoverFrame {
            req,
            diag_mark,
            start_pos,
        }
    }

    pub(super) fn step(&mut self, p: &mut Parser) -> Step {
        p.skip_boundary(self.req.boundary);
        // progress guarantee: a boundary sitting on the offending token
        // itself (a stray `}` at module scope) consumes that one token
        if p.pos == self.start_pos && !p.at_eof() && p.span().lo == self.req.region_lo {
            p.bump();
        }
        debug_assert!(
            p.pos >= self.start_pos,
            "a skim never moves the cursor backwards"
        );
        let hi = p.prev_end.max(self.req.region_lo);
        let span = Span::new(self.req.region_lo, hi);
        let diags = p.diags_since(self.diag_mark);
        // the recovery transaction allocates nothing: the fence rides
        // its `Done` as a VALUE and the keeping frame lands it
        let error = ErrorNode { span, diags };
        // a grammar fence: the recovery transaction carries no depth of
        // its own — the hand-off Depth is ZERO
        let fenced = Fenced {
            error,
            kind: self.req.kind,
            depth: Depth::ZERO,
        };
        debug_assert!(
            !fenced.depth.is_poisoned(),
            "a recovery fence hands off Depth::ZERO"
        );
        Step::Pop(Done::Fenced(fenced))
    }

    pub(super) fn absorb(&mut self, _p: &mut Parser, _d: Done) -> Step {
        unreachable!("the recovery frame pushes no children")
    }

    pub(crate) fn opener(&self) -> Span {
        self.req.offender
    }
}

impl Parser<'_> {
    /// The one skipper dispatch: consume up to the requested boundary.
    fn skip_boundary(&mut self, boundary: Boundary) {
        match boundary {
            Boundary::Semicolon => self.sync_stmt(),
            Boundary::NextBoundary => self.sync_item(),
            Boundary::BalancedBrace => {
                self.skip_to_group(Tok::LBrace, true);
            }
            Boundary::BalancedParen => {
                self.skip_to_group(Tok::LParen, false);
            }
            Boundary::Comma => {
                self.sync_comma();
            }
        }
    }

    /// The statement-level resync: to the `;` at top level (balanced
    /// `{..}`/`(..)`/`[..]` skipped wholesale — an inner `;` never stops).
    fn sync_stmt(&mut self) {
        loop {
            match self.tok() {
                Tok::Eof => return,
                Tok::Semi => {
                    self.bump();
                    return;
                }
                Tok::LParen | Tok::LBracket | Tok::LBrace => self.skim_delimited(),
                Tok::RParen | Tok::RBracket | Tok::RBrace => return,
                _ => {
                    self.bump();
                }
            }
        }
    }

    /// The item-level resync: stops BEFORE the next declaration head the
    /// one table recognizes, consumes a top-level `;` or one balanced
    /// `{..}` group, and skips balanced `(..)`/`[..]`/`{..}` wholesale so
    /// no inner `;` ever splits a body. A bare contextual word that is not
    /// a head never stops it.
    fn sync_item(&mut self) {
        loop {
            if self.at_eof() {
                return;
            }
            if self.at_decl_head() {
                return;
            }
            match self.tok() {
                Tok::Semi => {
                    self.bump();
                    return;
                }
                Tok::LBrace => {
                    self.skim_delimited();
                    return;
                }
                Tok::LParen | Tok::LBracket => self.skim_delimited(),
                Tok::RParen | Tok::RBracket | Tok::RBrace => return,
                _ => {
                    self.bump();
                }
            }
        }
    }

    /// A comma/field boundary: top-level `,` or `;` consumed, top-level
    /// `)`/`}`/`]` left for the enclosing list. Angle brackets are balanced
    /// so a generic type's inner comma never splits a parameter/field.
    fn sync_comma(&mut self) {
        let mut angle = 0i32;
        loop {
            match self.tok() {
                Tok::Eof => return,
                Tok::LParen | Tok::LBracket | Tok::LBrace => self.skim_delimited(),
                Tok::RParen | Tok::RBracket | Tok::RBrace => return,
                Tok::Semi if angle <= 0 => {
                    self.bump();
                    return;
                }
                Tok::Comma if angle <= 0 => {
                    self.bump();
                    return;
                }
                Tok::Lt => {
                    angle += 1;
                    self.bump();
                }
                Tok::Shl => {
                    angle += 2;
                    self.bump();
                }
                Tok::Gt => {
                    angle = (angle - 1).max(0);
                    self.bump();
                }
                Tok::Shr => {
                    angle = (angle - 2).max(0);
                    self.bump();
                }
                _ => {
                    self.bump();
                }
            }
        }
    }

    /// Skip to and consume one balanced delimiter group whose opener is
    /// `opener`; `stop_semi` also consumes a top-level `;` when the group
    /// never arrives (a bodiless signature). Enclosing closers stay.
    fn skip_to_group(&mut self, opener: Tok, stop_semi: bool) {
        loop {
            if self.at_eof() {
                return;
            }
            if *self.tok() == opener {
                self.skim_delimited();
                return;
            }
            match self.tok() {
                Tok::Semi if stop_semi => {
                    self.bump();
                    return;
                }
                Tok::RParen | Tok::RBracket | Tok::RBrace => return,
                Tok::LParen | Tok::LBracket | Tok::LBrace => self.skim_delimited(),
                _ => {
                    self.bump();
                }
            }
        }
    }

    /// Consume a balanced `{..}` body starting at its opening `{` — the
    /// shared helper for host-body/interface-default/intrinsic-body
    /// refusals. The cursor must sit on the `{`; it lands after its `}`.
    pub(crate) fn swallow_body(&mut self) {
        if matches!(self.tok(), Tok::LBrace) {
            self.skim_delimited();
        }
    }
}
