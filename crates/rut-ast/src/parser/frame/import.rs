//! The import edge — `import { A, b as c } from "x";` and the same
//! shapes behind `export`/`export(pkg)` (the re-export): the named
//! clause, the namespace clause, the specifier validated once by
//! `spec_kind`, and the partial/incomplete rungs the editor rides.

use super::{Boundary, Depth, Done, FenceKind, RecoverReq, Step};
use crate::lexer::span::Span;
use crate::lexer::token::Tok;
use crate::parser::head::item_lo;
use crate::parser::{spec_kind, with_doc, Name, Parser};
use crate::{DocData, ImportClause, ImportName, ImportNode, ItemRef, ModifierNode, Specifier};

/// The refusal of a `*` on an edge — a `*` names a namespace (`* as
/// x`); bare, or inside a named list, it is refused (P5).
const STAR_MSG: &str = "a `*` names a namespace — `import * as name from \"…\"`";

/// `import { A, b as c } from "x";` / `import * as x from "x";` — and
/// the same shapes behind `export`/`export(pkg)`, the re-export (the
/// keyword is the visibility; the export frame hands the edge here
/// with its modifier already recorded — `after_export`). The
/// specifier is a string literal validated once by `spec_kind` (P8);
/// the named clause binds its LOCAL names (each alias, else each
/// name) under the one-name law. The span starts at the item's FIRST
/// token (`export(pkg)` when spelled, `import` otherwise).
pub(crate) struct ImportFrame {
    modifiers: Vec<ModifierNode>,
    /// the `import` keyword is still ahead — `at_keyword` spells true,
    /// `after_export` false (the export frame consumed the keyword)
    kw_ahead: bool,
    lo: u32,
    names: Vec<ImportName>,
    namespace: Option<Name>,
    /// the specifier, once its string literal landed
    spec: Option<Specifier>,
    /// a brace was opened and its `}` never landed — the edge is
    /// still open at EOF
    brace_open: bool,
}

impl ImportFrame {
    /// THE ENTRY at the `import` keyword: the keyword is still ahead
    /// (`step` consumes it; the lo already covers a leading modifier)
    pub(crate) fn at_keyword(modifiers: Vec<ModifierNode>) -> Self {
        ImportFrame {
            modifiers,
            kw_ahead: true,
            lo: 0,
            names: Vec::new(),
            namespace: None,
            spec: None,
            brace_open: false,
        }
    }

    /// THE ENTRY behind `export`/`export(pkg)` — the re-export edge: the
    /// export frame consumed the keyword, the clause is ahead
    pub(crate) fn after_export(modifiers: Vec<ModifierNode>) -> Self {
        ImportFrame {
            modifiers,
            kw_ahead: false,
            lo: 0,
            names: Vec::new(),
            namespace: None,
            spec: None,
            brace_open: false,
        }
    }

    pub(crate) fn step(&mut self, p: &mut Parser) -> Step {
        self.lo = item_lo(&self.modifiers, p.span().lo);
        if self.kw_ahead {
            p.bump(); // import — the lo already covers a leading modifier
        }
        if matches!(p.tok(), Tok::Star) {
            // the namespace clause: `* as name`
            let star_span = p.span();
            p.bump();
            if !p.at_kw("as") {
                // the clause never completed — the edge stays open at
                // the star (the partial rung's real node, incomplete)
                p.err(star_span, STAR_MSG);
                self.brace_open = true;
                return self.recover_partial(p);
            }
            p.bump(); // as
                      // `from` after `as` is the edge's own keyword — the name
                      // is missing, not spelled (`as`/`from` stay contextual)
            if p.at_kw("from") {
                p.err(
                    p.span(),
                    "expected a namespace name after `as`, found `from`",
                );
                self.brace_open = true;
                return self.recover_partial(p);
            }
            let Some(n) = p.expect_ident("a namespace name after `as`") else {
                return self.recover_partial(p);
            };
            self.namespace = Some(n);
        } else if matches!(p.tok(), Tok::LBrace) {
            // the named clause: `{}`, `{ A }`, `{ a as b, C, }`
            if !self.named_list(p) {
                return self.recover_partial(p);
            }
        } else {
            // no default import: the clause is the edge's first piece
            p.err_with(p.span(), |p| {
                format!("expected an imported name, found {}", p.describe_here())
            });
            return self.recover_partial(p);
        }
        if !p.at_kw("from") {
            p.err_here("expected `from` before the specifier");
            return self.recover_partial(p);
        }
        p.bump(); // from
        let spec_span = p.span();
        let Tok::Str(text) = p.tok() else {
            p.err_with(p.span(), |p| {
                format!(
                    "expected an import specifier (a string literal), found {}",
                    p.describe_here()
                )
            });
            return self.recover_partial(p);
        };
        // the literal payload is the one owned capture
        let text = text.clone();
        p.bump();
        // the one spelling check (P8) — the edge still forms; the diag
        // rides the panel and the graph refuses the unresolved head
        if let Err(why) = spec_kind(&text) {
            p.err(spec_span, why);
        }
        p.expect(Tok::Semi);
        self.spec = Some(Specifier {
            span: spec_span,
            text,
        });
        self.pop(p)
    }

    /// the named clause — `{ A, b as c, }` — with the `*` refused
    /// inside (P5, skipped so the names around it survive). `false`
    /// when the list failed to parse (the caller resyncs). The frame's
    /// `brace_open` clears exactly when the list's own `}` lands.
    fn named_list(&mut self, p: &mut Parser) -> bool {
        p.bump(); // {
        self.brace_open = true;
        loop {
            if p.eat_punct(Tok::RBrace) {
                self.brace_open = false;
                return true;
            }
            if matches!(p.tok(), Tok::Star) {
                // a bare `*` is no list member: one diag at the star,
                // the star is skipped — the names around it survive
                p.err(p.span(), STAR_MSG);
                p.bump();
            } else {
                let Some(name) = p.expect_ident("an imported name") else {
                    return false;
                };
                // the optional alias — `as`/`from` stay contextual;
                // `as from` reads the edge's own keyword where the
                // alias belongs, the missing-alias refusal
                let alias = if p.at_kw("as") {
                    p.bump();
                    if p.at_kw("from") {
                        p.err(p.span(), "expected an alias after `as`, found `from`");
                        None
                    } else {
                        p.expect_ident("an alias after `as`")
                    }
                } else {
                    None
                };
                self.names.push(ImportName { name, alias });
            }
            if !p.eat_punct(Tok::Comma) {
                if p.expect(Tok::RBrace).is_some() {
                    self.brace_open = false;
                }
                return true;
            }
        }
    }

    /// the complete edge — the clause settled, the specifier in hand
    fn pop(&mut self, p: &mut Parser) -> Step {
        let clause = match self.namespace.take() {
            Some(n) => ImportClause::Namespace(n),
            None => ImportClause::Named(std::mem::take(&mut self.names)),
        };
        let node = with_doc!(
            p,
            ImportNode {
                span: p.span_from(self.lo),
                modifiers: std::mem::take(&mut self.modifiers),
                clause,
                spec: self.spec.take().expect("the specifier was parsed"),
                closed: !self.brace_open,
                doc: DocData::default(),
            }
        );
        Step::Pop(Done::Item(p.alloc(node), Depth::ZERO))
    }

    /// The partial rung's recovery: one driver transaction consumes
    /// the rest of the malformed edge, then `absorb` emits the partial
    /// edge node the tests pin (never a fence).
    fn recover_partial(&mut self, p: &mut Parser) -> Step {
        Step::Recover(RecoverReq {
            kind: FenceKind::Item,
            region_lo: self.lo,
            offender: p.span(),
            boundary: Boundary::NextBoundary,
        })
    }

    /// the incomplete rung: the edge is being typed (the clause, the
    /// `from`, or the specifier never materialized) — emit the partial
    /// edge instead of fencing; the span runs to the cursor's token
    /// (the sync point — the region the typing continues in) so the
    /// cursor's walk lands on a real node, and the diag rows stay
    fn partial(&mut self, p: &mut Parser) -> Step {
        let clause = match self.namespace.take() {
            Some(n) => ImportClause::Namespace(n),
            None => ImportClause::Named(std::mem::take(&mut self.names)),
        };
        let end = p.span().lo.max(self.lo);
        let node = with_doc!(
            p,
            ImportNode {
                span: Span::new(self.lo, end),
                modifiers: std::mem::take(&mut self.modifiers),
                clause,
                spec: Specifier {
                    span: Span::new(0, 0),
                    text: String::new(),
                },
                closed: !self.brace_open,
                doc: DocData::default(),
            }
        );
        Step::Pop(Done::Item(p.alloc(node), Depth::ZERO))
    }

    pub(crate) fn absorb(&mut self, p: &mut Parser, d: Done) -> Step {
        let d = match d {
            Done::Fenced(f) => p.item_fenced(f),
            other => other,
        };
        match d {
            Done::Item(ItemRef::Error(_), _) => self.partial(p),
            _ => unreachable!("import frame receives its recovery result only"),
        }
    }
}
