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
//!   turns text into that tree. Its public face is the entry pair
//!   (`parse` fail-fast / `parse_with_recover` always a tree), both
//!   wrappers over [`Doc::parse`]; the ONE engine entry
//!   (`parse_item_window`) is crate-internal — the cold parse rides it
//!   over the whole file.
//! - [`Doc`] — THE document pipeline: text + tokens + tree, cold-only:
//!   constructed by `Doc::parse` and immutable afterwards. ONE file —
//!   text, tokens, tree.
//!
//! The tree vocabulary is re-exported FLAT at the crate root —
//! consumers never spell a module path; file layout stays free to
//! move. The grammar's entries live under `parser::` on purpose:
//! the parse lane is reachable by name, so hosts that only read
//! trees (the LSP wasm rides `rut-lsp`) can be checked to
//! never drive it directly.

// the `arenas!` inventory munches one expansion per node kind (~63)
// to stamp each `NodeKind` id — the default limit (128) is too tight
#![recursion_limit = "256"]

mod ast;
mod bindings;
mod document;
pub mod lexer;
mod names;
pub mod parser;
pub mod sym;

pub use ast::*;
pub use bindings::{expr_children, resolve as resolve_binding, BindKind, Binding};
pub use document::Doc;
pub use names::name_positions;
pub use sym::{IdentId, Interner};
// the specifier law's one spelling check — the grammar's own
// vocabulary, root-reachable beside the tree it validates
pub use parser::{spec_kind, SpecKind};

// the parse lane's construction macros, crate-root reachable for the
// `use crate::slot_alloc;` house style — never public
pub(crate) use ast::{plain_alloc, slot_alloc, slot_any, slot_span};
