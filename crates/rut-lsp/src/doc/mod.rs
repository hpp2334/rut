//! Semantic tokens + document symbols — the M1 classifier (rut-semantic). Pure rut-side, no LSP types: token-level structs come from the
//! lexed stream (keywords by text; literals; f-string
//! tiling with interpolation token streams), identifier structs from
//! a walk of the slot tree. Names are interner ids whose nodes record
//! the name token's own span, so the AST walk emits each name at its
//! recorded position — the one guard left: texts the token layer owns
//! by word shape (keywords, `Self`) do not emit, and the token pass's
//! struct stands. `::` paths spell name resolution — their
//! segments classify as the law's heads and members (modules read as
//! `namespace`, never properties); value access after `.` rides the
//! Field/Method nodes and keeps its own structs.

#[allow(clippy::module_inception)]
// the document module inside the document layer — the plan's target tree spells `doc/doc.rs`
mod doc;
mod legend;
mod names;
mod recover;
mod symbols;
mod tokens;

use rut_ast::Doc;

use self::names::classify_ast;
use self::recover::finalize;
use self::tokens::classify_token;

pub use self::doc::Document;
pub(crate) use self::doc::{node_at_caret, on_name};
pub(crate) use self::legend::is_cap;
pub use self::legend::{is_keyword, is_primitive_ty, TokenType};
pub(crate) use self::symbols::symbols;
pub use self::symbols::{SymKind, Symbol};

mod line_index;
pub use self::line_index::LineIndex;

// the document layer's vocabulary re-exports — ONLY what this crate's
// own API hands out, so the layer above (`rut-lsp-wasm`) needs no
// direct frontend Cargo dep to spell what Document returns
pub use rut_ast::lexer::diag::Diag;
pub use rut_ast::lexer::lexer::canonical;
pub use rut_ast::lexer::span::Span;
pub use rut_ast::lexer::token::{FloatSuffix, IntSuffix};
pub use rut_ast::parser::{PRIMITIVE_TYS, RESERVED_KW};

/// Classify a whole document: token-level structs, then AST-level name
/// structs at their recorded spans (which win at equal positions).
/// Output is sorted by start and guaranteed non-overlapping — LSP's
/// semantic-token contract. The classifier's lane: `Document::spans`
/// rides it lazily; no consumer calls it by hand. The name texts are
/// span reads on the pipeline's own src — the interner is never read
/// backwards (the one-way interner law).
pub(crate) fn classify(doc: &Doc) -> Vec<(Span, TokenType)> {
    let mut out: Vec<(Span, TokenType)> = Vec::new();
    for t in doc.tokens_in(doc.span()) {
        classify_token(t, &mut out);
    }
    classify_ast(doc, &mut out);
    finalize(out)
}
