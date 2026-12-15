//! The test facade — the ONE sanctioned test-adjacent src file: free
//! wrappers over the crate's `pub(crate)` doors for the integration
//! suites in `tests/`. Compiled only under the `test-internal` feature
//! (the self dev-dependency enables it for this crate's own test
//! targets), so a normal build never compiles the module and no
//! public path to a wrapped door exists. No `#[test]` fns live here —
//! every pin lives in `tests/`.

use crate::ast::Ast;
use crate::lexer::span::Span;
use crate::{AnyHandle, Arena, Handle};

// ---- the arena — handle.rs's pub(crate) slot-map doors ----

/// an empty arena — [`Arena::empty`]
pub fn arena_empty<T>() -> Arena<T> {
    Arena::empty()
}

/// land a node — [`Arena::insert`] with the landed slot index as a
/// typed [`Handle<T>`]
pub fn arena_insert<T>(arena: &mut Arena<T>, node: T) -> Handle<T> {
    Handle::new(arena.insert(node))
}

/// remove a node — [`Arena::remove`] verbatim: the node out, or `None`
/// when the slot was already a hole (the suite pins both)
pub fn arena_remove<T>(arena: &mut Arena<T>, h: Handle<T>) -> Option<T> {
    arena.remove(h.index())
}

/// the node at a handle — [`Arena::get`] verbatim: `None` for a dead
/// hole (the suite pins that)
pub fn arena_get<T>(arena: &Arena<T>, h: Handle<T>) -> Option<&T> {
    arena.get(h.index())
}

/// a typed handle at a raw slot index — [`Handle::new`], its real
/// signature mirrored
pub fn handle_new<T>(idx: u32) -> Handle<T> {
    Handle::new(idx)
}

// ---- the tree index — store.rs/index.rs's pub(crate) doors ----

// The tree index's type, re-exported as the tests' nameable handle
// (door kind (a)): `TreeIndex` is `pub` in the crate-internal
// `ast → index` chain, so this `pub use` is the ONLY public path —
// without the facade feature no consumer can reach the type.
pub use crate::ast::index::TreeIndex;

/// the derived tree index — [`Ast::index`]
pub fn ast_index(ast: &Ast) -> &TreeIndex {
    ast.index()
}

/// the index's cursor rows — the `rows` field's read door (the field
/// is `pub(crate)`, flipped for exactly this facade read)
pub fn index_rows(idx: &TreeIndex) -> &[(Span, AnyHandle)] {
    &idx.rows
}

/// the index's parent row — [`TreeIndex::parent`]
pub fn index_parent(idx: &TreeIndex, h: AnyHandle) -> Option<AnyHandle> {
    idx.parent(h)
}
