//! The generic-parameter-list production: `<T requires A | B, ..>` —
//! one door (`generic_params`) and its continuation
//! (`generic_params_more`), asked by every generic owner the grammar
//! knows. A bound suspends the enclosing frame at its GenBound stage —
//! the bound itself is a child Type frame.

use crate::lexer::token::Tok;
use crate::parser::Name;
use crate::parser::Parser;

impl Parser<'_> {
    // fn/method generic parameters may carry inline admission
    // bounds (`<T requires A | B>`), and so do CLASS and STRUCT generics;
    // interface/surface generics reject them. A bound suspends the
    // enclosing frame at a GenBound stage — the bound itself is a child
    // Type frame.
    pub(super) fn generic_params(
        &mut self,
        allow_bounds: bool,
        owner: &str,
    ) -> (Vec<Name>, Option<Name>) {
        self.bump(); // < (the caller checked)
        let mut out = Vec::new();
        let pending = self.generic_params_more(allow_bounds, owner, &mut out);
        (out, pending)
    }

    /// Continue the list at a parameter name — after `<`, a comma, or an
    /// absorbed bound. `Some(n)` when `n requires` suspends the list.
    pub(super) fn generic_params_more(
        &mut self,
        allow_bounds: bool,
        owner: &str,
        out: &mut Vec<Name>,
    ) -> Option<Name> {
        self.eat_punct(Tok::Comma); // after an absorbed bound the separator is still ahead
        loop {
            if self.eat_punct(Tok::Gt) {
                return None;
            }
            let n = self.expect_ident("a generic parameter")?;
            out.push(n);
            if self.at_kw("requires") {
                self.bump();
                if allow_bounds {
                    return Some(n);
                }
                self.err_with(self.span(), |_p| {
                    format!(
                        "`{owner}` generic parameters take no `requires` bounds — inline bounds bind function/method/struct generics only"
                    )
                });
                // skip the rejected bound so the list continues cleanly
                while !matches!(
                    self.tok(),
                    Tok::Comma | Tok::Gt | Tok::Shr | Tok::LParen | Tok::LBrace | Tok::Eof
                ) {
                    self.bump();
                }
            }
            if !self.eat_punct(Tok::Comma) {
                self.expect_gt();
                return None;
            }
        }
    }
}
