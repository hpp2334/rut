//! rut-ast — the tree and its grammar, one crate.
//!
//! Four modules, one law each:
//! - `lexer` — the raw-text/token base: source, token, lexer, span,
//!   diag. Every frontend stage's vocabulary. The lexer parses the raw
//!   source in place (one leading BOM skipped as trivia, `\n`/`\r\n`/lone
//!   `\r` as one logical line break each) and never produces a normalized
//!   copy: every span indexes the raw text the [`lexer::source::Source`] holds.
//! - `ast` (SEALED `mod`) — PURE STRUCTURE: the typed-arena AST.
//!   The module is private — the same privacy wall as rut-lsp's
//!   `doc`: consumers get the flat re-exports at the crate
//!   root and `parser::`, never an `ast::` module path. `Ast` is a
//!   CAPSULE whose construction doors are `pub(crate)` — only the
//!   in-crate parse lane builds a tree; every other consumer reads,
//!   and the tree is immutable after parse.
//!   The artifact is the [`Doc`] (law v6): the tree holds no text,
//!   `Doc` owns ONE file's raw text every span indexes — its own
//!   single-file `Source` — and `Doc::text(span)` is the join over the
//!   raw slice. A package is the compiler's concern: one `Doc` per
//!   module file.
//! - [`parser`] — the grammar: the explicit-frame machine that
//!   turns text into that tree. The ONE public entry is [`Doc::parse`]
//!   — always a tree, paired by the lane with `ast.is_clean()` /
//!   `ast.errors()` — and the ONE engine entry is the constructor and
//!   the verb, `Parser::new(..).parse()` (law 13), crate-internal:
//!   the cold parse rides it over the whole file.
//! - [`Doc`] — THE document pipeline: text + tokens + tree, cold-only:
//!   constructed by `Doc::parse` and immutable afterwards. ONE file —
//!   text, tokens, tree.
//!
//! The tree vocabulary is re-exported FLAT at the crate root —
//! consumers never spell a module path; file layout stays free to
//! move. The grammar's public tables live under `parser::` on
//! purpose (the keyword set, the specifier/primitive checks), while
//! the parse lane itself has ONE entry, [`Doc::parse`], so hosts
//! that only read trees (the LSP wasm rides `rut-lsp`) never drive
//! the grammar directly.

// the `arenas!` inventory munches one expansion per node kind (~63)
// to stamp each `NodeKind` id — the default limit (128) is too tight
#![recursion_limit = "256"]

mod ast;
mod document;
pub mod lexer;
pub mod parser;
pub mod sym;

pub use ast::*;
pub use document::Doc;
pub use sym::{IdentId, Interner};
// the specifier law's one spelling check — the grammar's own
// vocabulary, root-reachable beside the tree it validates
pub use parser::{spec_kind, SpecKind};

// the parse lane's construction macros, crate-root reachable for the
// `use crate::slot_alloc;` house style — never public
pub(crate) use ast::{plain_alloc, slot_alloc, slot_any, slot_children, slot_span};
