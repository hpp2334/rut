//! The token pass — structs from the lexed stream alone: keywords and
//! primitives by text, literals, operators, f-string tiling.

use rut_ast::lexer::span::Span;
use rut_ast::lexer::token::{FPart, Tok, Token};
use rut_ast::Doc;

use super::legend::{is_keyword, is_primitive_ty, TokenType};

/// Token-level classification — no AST needed. `FormattedString` is tiled
/// separately (`classify_token`); structural punctuation stays unclassified
/// (themes already paint it, and it keeps token streams small).
pub(crate) fn token_type(tok: &Tok, text: &str) -> Option<TokenType> {
    match tok {
        Tok::Bool(_) => Some(TokenType::Keyword),
        Tok::Int(..) | Tok::Float(..) => Some(TokenType::Number),
        Tok::Str(_) | Tok::RawStr(_) => Some(TokenType::String),
        Tok::Ident => {
            // keyword first: `nil` is reserved AND a type spelling — the
            // literal reads as a keyword constant, like `true`/`false`
            if is_keyword(text) {
                Some(TokenType::Keyword)
            } else if text == "Self" || is_primitive_ty(text) {
                Some(TokenType::Type)
            } else {
                None
            }
        }
        Tok::Eof => None,
        Tok::LParen
        | Tok::RParen
        | Tok::LBrace
        | Tok::RBrace
        | Tok::LBracket
        | Tok::RBracket
        | Tok::Comma
        | Tok::Semi
        | Tok::Colon
        | Tok::Dot => None,
        // arrows, `?`, and the arithmetic/bitwise families
        //
        _ => Some(TokenType::Operator),
    }
}

/// One token; f-strings tile exactly — string for the literal gaps, then
/// recursion into each interpolation's ordinary token stream (real spans
/// inside the literal's span).
pub(crate) fn classify_token(t: &Token, doc: &Doc, out: &mut Vec<(Span, TokenType)>) {
    if let Tok::FormattedString(f) = &t.tok {
        let mut cursor = t.span.lo;
        for part in &f.parts {
            if let FPart::Interpolation(dtok) = part {
                if dtok.span.lo > cursor {
                    out.push((Span::new(cursor, dtok.span.lo), TokenType::String));
                }
                for ht in &dtok.tokens {
                    classify_token(ht, doc, out);
                }
                cursor = dtok.span.hi;
            }
        }
        if t.span.hi > cursor {
            out.push((Span::new(cursor, t.span.hi), TokenType::String));
        }
    } else if let Some(ty) = token_type(&t.tok, doc.text(t.span)) {
        out.push((t.span, ty));
    }
}
