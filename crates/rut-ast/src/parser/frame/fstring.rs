//! The f-string frame — one scoped cursor over each interpolation's
//! token window; the reference production (`self` | path) is
//! `parse_interpolation`, a local typed cursor over that window (the
//! outer stream is untouched).

use super::{Depth, Done, Step};
use crate::lexer::span::Span;
use crate::lexer::token::{FPart, FormattedStringTok, InterpolationTok, Tok, Token};
use crate::parser::{is_name_reserved, Name, Parser};
use crate::{FPartAst, FStrNode, InterpolationExpr, InterpolationRef, PathNode, PathSeg, SelfNode};

/// The interpolation-reference grammar's rows.
const INTERP_NEEDS_REF: &str = "an interpolation needs a reference";
const INTERP_HOLDS_ONE: &str = "an interpolation holds one reference — write {name}";
const INTERP_MISSING_CLOSE: &str = "expected '}' to close interpolation";

pub(crate) struct FStrFrame {
    sp: Span,
    parts_in: Vec<FPart>,
}

impl FStrFrame {
    pub(crate) fn new(f: FormattedStringTok, sp: Span) -> Self {
        FStrFrame {
            sp,
            parts_in: f.parts,
        }
    }

    pub(crate) fn opener(&self) -> Span {
        self.sp
    }

    pub(crate) fn step(&mut self, p: &mut Parser) -> Step {
        // the owned parts move out once — no per-part token clone
        let parts = std::mem::take(&mut self.parts_in)
            .into_iter()
            .map(|part| match part {
                FPart::Lit(s) => FPartAst::Lit(s),
                FPart::Interpolation(tok) => FPartAst::Interpolation(p.parse_interpolation(tok)),
            })
            .collect::<Vec<FPartAst>>();
        // The structural FStrNode is the one AST parent; interpolation
        // references are its Path/Self leaf children (no expression
        // frame is pushed for them).
        Step::Pop(Done::Expr(
            FStrNode {
                span: self.sp,
                parts,
            }
            .allocate(&mut p.ast),
            Depth::new(1, self.sp),
        ))
    }

    pub(crate) fn absorb(&mut self, _p: &mut Parser, d: Done) -> Step {
        unreachable!("f-string frame parses its interpolation references directly: {d:?}")
    }
}

/// The interpolation-reference production `Reference := 'self' | Path`
/// over one `InterpolationTok`'s ordinary token window — a scoped typed
/// cursor local to this call; the outer `Parser` token stream/cursor is
/// untouched. One diagnostic at the offending token/opener, an
/// `InterpolationRef::Error` target, never `Lit("")`.
impl Parser<'_> {
    fn parse_interpolation(&mut self, tok: InterpolationTok) -> crate::Handle<InterpolationExpr> {
        let span = tok.span;
        let body = &tok.tokens[..];
        // a closed interpolation's span includes its `}` byte (the lexer
        // leaves the closing brace out of the token list); an unterminated
        // one's span stops at its last token's end.
        let last_end = body.last().map(|t| t.span.hi).unwrap_or(span.lo + 1);
        let closed = span.hi > last_end;

        let mut fail: Option<(Span, &'static str)> = None;
        let mut target: Option<InterpolationRef> = None;
        if !closed {
            fail = Some((Span::new(span.lo, span.lo + 1), INTERP_MISSING_CLOSE));
        } else if body.is_empty() {
            fail = Some((span, INTERP_NEEDS_REF));
        } else {
            let first = &body[0];
            let first_text = self.text(first.span);
            match &first.tok {
                Tok::Ident if first_text == "self" => {
                    if body.len() > 1 {
                        fail = Some((body[1].span, INTERP_HOLDS_ONE));
                    } else {
                        let node = self.ast.alloc(SelfNode { span: first.span });
                        target = Some(InterpolationRef::Self_(node));
                    }
                }
                Tok::Ident if !is_name_reserved(first_text) => {
                    let mut seg_tokens: Vec<&Token> = vec![first];
                    let mut i = 1usize;
                    let mut bad: Option<(Span, &'static str)> = None;
                    while i < body.len() && body[i].tok == Tok::Colon2 {
                        if i + 1 >= body.len() {
                            bad = Some((body[i].span, INTERP_HOLDS_ONE));
                            break;
                        }
                        match &body[i + 1].tok {
                            Tok::Ident => {
                                let seg = self.text(body[i + 1].span);
                                if is_name_reserved(seg) || seg == "self" {
                                    bad = Some((body[i + 1].span, INTERP_HOLDS_ONE));
                                    break;
                                }
                                seg_tokens.push(&body[i + 1]);
                                i += 2;
                            }
                            _ => {
                                bad = Some((body[i + 1].span, INTERP_HOLDS_ONE));
                                break;
                            }
                        }
                    }
                    if bad.is_none() && i < body.len() {
                        bad = Some((body[i].span, INTERP_HOLDS_ONE));
                    }
                    if let Some(b) = bad {
                        fail = Some(b);
                    } else {
                        let segs: Vec<PathSeg> = seg_tokens
                            .iter()
                            .map(|t| {
                                debug_assert!(
                                    matches!(t.tok, Tok::Ident),
                                    "path segments are identifier tokens"
                                );
                                let name = self.text(t.span);
                                PathSeg {
                                    name: Name {
                                        ident: self.names.intern(name),
                                        span: t.span,
                                    },
                                    generics: Vec::new(),
                                }
                            })
                            .collect();
                        let pspan = Span::new(
                            seg_tokens[0].span.lo,
                            seg_tokens.last().expect("a path has a head").span.hi,
                        );
                        let node = self.ast.alloc(PathNode { span: pspan, segs });
                        target = Some(InterpolationRef::Path(node));
                    }
                }
                _ => {
                    fail = Some((first.span, INTERP_HOLDS_ONE));
                }
            }
        }

        let target = if let Some((err_span, msg)) = fail {
            let mark = self.mark();
            self.err(err_span, msg);
            let h = self.fence_span(span, mark).alloc_plain(&mut self.ast);
            InterpolationRef::Error(h)
        } else {
            target.expect("a valid interpolation has a reference target")
        };
        InterpolationExpr { span, target }.alloc_plain(&mut self.ast)
    }
}
