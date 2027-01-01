//! The lexer — the frontend's raw-text/token base: the token/unit-driven
//! scanner over the flat token enum, plus the vocabulary shared by
//! every frontend stage — `Span`/`MAX_DEPTH`, `Diag` + renderer, and
//! the raw line-break/line-table rules. The raw text layer (`Source`)
//! lives here too — the cold parse base, consumed by the
//! [`Doc`](crate::Doc). The `lexer::lexer` subtree is the scanner:
//! `mod` (the `Lexer` core + token/unit loop), `cursor` (raw byte
//! position), `frames` (passive Root/Literal/Interpolation stack),
//! `root` (root context), `interpolation` (interpolation window context
//! and its local quote rule), `literal` (literal vocabulary/header/state,
//! escapes, delimiter and finish helpers), `lexeme` (comment/word/number/suffix/operator
//! lexemes), and `ops` (operator/suffix DFAs).

pub mod diag;
#[allow(clippy::module_inception)]
// the module IS the lexer — the surface law spells `rut_ast::lexer::lexer::`
pub mod lexer;
pub mod source;
pub mod span;
pub use span::MAX_DEPTH;
pub mod token;
