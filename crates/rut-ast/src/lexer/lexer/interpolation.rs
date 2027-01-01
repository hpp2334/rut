//! The interpolation window context and its close/terminate rules. The
//! context is plain state; the `Lexer` methods drive closing. Inside an
//! interpolation the lexer emits ordinary code tokens only — never a
//! nested literal token — and a `"` closes the interpolation as an
//! unterminated window at the `{`.

use super::super::token::{InterpolationTok, Token};
use super::frames::LexFrame;
use super::Lexer;

pub(super) struct InterpolationCtx {
    /// The inherited newline policy / hash of the enclosing format string.
    pub(super) level_hash: usize,
    pub(super) open: usize,
    /// brace nesting including the outer `{` (1 at top level)
    pub(super) brace: u32,
    pub(super) tokens: Vec<Token>,
}

impl InterpolationCtx {
    pub(super) fn new(level_hash: usize, open: usize) -> InterpolationCtx {
        InterpolationCtx {
            level_hash,
            open,
            brace: 1,
            tokens: Vec::new(),
        }
    }
}

impl Lexer<'_> {
    pub(super) fn close_interpolation(&mut self, closed: bool) {
        let frame = match self.frames.pop() {
            Some(frame) => frame,
            None => unreachable!("the current interpolation is on the stack"),
        };
        let ctx = match frame {
            LexFrame::Interpolation(ctx) => ctx,
            _ => unreachable!("close_interpolation pops an interpolation frame"),
        };
        let hi = match (closed, ctx.tokens.last()) {
            (true, _) => self.pos(),
            (false, Some(last)) => last.span.hi as usize,
            (false, None) => {
                debug_assert!(
                    self.pos() > ctx.open,
                    "an unterminated interpolation has consumed its opening brace"
                );
                ctx.open + 1
            }
        };
        let span = self.span(ctx.open, hi);
        self.push_interpolation_part(InterpolationTok {
            span,
            tokens: ctx.tokens,
        });
    }

    pub(super) fn terminate_interpolation(&mut self) {
        let frame = match self.frames.pop() {
            Some(frame) => frame,
            None => unreachable!("the current interpolation is on the stack"),
        };
        match frame {
            LexFrame::Interpolation(_) => {}
            _ => unreachable!("terminate_interpolation pops an interpolation frame"),
        }
        debug_assert!(
            matches!(self.frames.last(), Some(LexFrame::Literal(_))),
            "an interpolation terminates directly above its enclosing format string"
        );
        let i = match self.enclosing_literal_index() {
            Some(i) => i,
            None => unreachable!("an interpolation sits inside a format string"),
        };
        debug_assert_eq!(
            i + 1,
            self.frames.len(),
            "an interpolation sits directly above its enclosing format string"
        );
        self.unwind_enclosing_literal(i);
    }
}
