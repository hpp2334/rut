//! The lexer — the frontend's text/token base: the mode-stack
//! tokenizer over the flat token enum, plus the
//! vocabulary shared by every frontend stage — `Span`/`MAX_DEPTH` and
//! `Diag` + renderer. The text layer (`Edit`/`Source`) and the token
//! splice live here too — the edit pipeline's base, consumed by the
//! [`Doc`](crate::Doc).

pub mod diag;
#[allow(clippy::module_inception)]
// the module IS the lexer — the surface law spells `rut_ast::lexer::lexer::`
pub mod lexer;
pub mod source;
pub mod span;
pub use span::MAX_DEPTH;
pub mod splice;
pub mod token;
