//! Handles, arenas, and the NodeStore law.
//!
//! Every node kind is its own struct stored in its own private arena on
//! [`crate::Ast`]. A `Handle<T>` is a typed index into T's arena — Copy,
//! zero-cost, and the only way to reference a node. The grammar-blind
//! walk surface is the SLOT enums (`ItemRef`, `StmtRef`, `ExprRef`, …),
//! each a small tagged-handle enum with an `Error` variant — an
//! `ErrorNode` may occupy ANY child position (the uniform recovery law,
//! D10).
//!
//! The arena is APPEND-ONLY: a handle is stable for the tree's lifetime
//! and a live tree never contains a hole (nothing is removed from a
//! tree). The grammar-blind ADDRESS is [`AnyHandle`] — `{ kind, idx }`,
//! the pair the tree index and the printer speak — with a kind-checked
//! `downcast` back to a typed handle (never a handle into the wrong
//! arena).

use crate::lexer::span::Span;
use std::marker::PhantomData;

// the arena kind — the CLOSED enum the `arenas!` macro stamps (one
// variant per row of the inventory), defined beside the store it
// indexes; the generic lanes match on it (`AnyHandle::kind`)
use crate::ast::store::NodeKindId;

/// The kind identity — `const KIND` (the arena's id) and `const NAME`
/// (the printable label) stamped by the `arenas!` macro beside every
/// arena. One inventory: a new kind cannot lack an id or a name — the
/// macro's arity forces both.
pub trait NodeKind {
    const KIND: NodeKindId;
    const NAME: &'static str;
}

/// The generic completeness query, absence-derived per kind: a node
/// whose optional slots are absent (`MethodNode` without its member,
/// a call without its `rparen`, a use without leaf names) answers
/// `true`. The default is complete; kinds with optional slots
/// override — the `arenas!` inventory stamps the impl beside the
/// arena, so a new kind answers the question from the day it exists.
pub trait IsIncomplete {
    fn is_incomplete(&self) -> bool {
        false
    }
}

/// A typed index into one per-kind arena. Zero-sized marker; `Copy`.
pub struct Handle<T> {
    pub(crate) idx: u32,
    _ty: PhantomData<fn() -> T>,
}

impl<T> Handle<T> {
    pub(crate) fn new(idx: u32) -> Self {
        Handle {
            idx,
            _ty: PhantomData,
        }
    }
}
impl<T> Clone for Handle<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for Handle<T> {}
impl<T> PartialEq for Handle<T> {
    fn eq(&self, other: &Self) -> bool {
        self.idx == other.idx
    }
}
impl<T> Eq for Handle<T> {}
impl<T> std::hash::Hash for Handle<T> {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.idx.hash(state);
    }
}
impl<T> std::fmt::Debug for Handle<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "#{}", self.idx)
    }
}

/// One per-kind arena — an APPEND-ONLY slot map: a handle is stable for
/// the tree's lifetime and no live tree contains a hole. Exact per-kind
/// slot sizing: no node pays for another kind's payload.
pub struct Arena<T> {
    slots: Vec<T>,
}

impl<T: NodeKind> Arena<T> {
    pub(crate) fn empty() -> Self {
        Arena { slots: Vec::new() }
    }
    /// land a node at the next fresh slot (the index IS the handle:
    /// stable for the tree's lifetime). A tree past `u32::MAX` slots is
    /// the one boundary the types cannot exclude: release panics too
    /// (the lexer's `offset_u32` form).
    pub(crate) fn insert(&mut self, node: T) -> u32 {
        let idx = u32::try_from(self.slots.len()).expect("an arena holds at most u32::MAX nodes");
        self.slots.push(node);
        idx
    }
    /// the node at `idx` — every handle is minted by the tree, so the
    /// slot exists; debug names the dead address (kind included) and
    /// the index panic stays for release
    pub(crate) fn get(&self, idx: u32) -> &T {
        debug_assert!(
            (idx as usize) < self.slots.len(),
            "arena slot #{idx} holds a {} node — every handle is minted by the tree",
            T::NAME
        );
        &self.slots[idx as usize]
    }
}

/// The grammar-blind node address — `{ kind, idx }`, one pair that
/// names a node in ANY arena. The tree index (`node_at`/`parent`/
/// `ancestors`) and the printer speak it; the typed world is one
/// kind-checked `downcast` away.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AnyHandle {
    pub kind: NodeKindId,
    pub idx: u32,
}

impl AnyHandle {
    /// the typed handle — `None` unless the kind matches T's arena
    /// (the kind check comes FIRST: never a handle into the wrong
    /// arena)
    pub fn downcast<T: NodeKind>(self) -> Option<Handle<T>> {
        if self.kind == T::KIND {
            Some(Handle::new(self.idx))
        } else {
            None
        }
    }
    /// is this address into T's arena?
    pub fn is<T: NodeKind>(self) -> bool {
        self.kind == T::KIND
    }
    /// the node's span (the store dispatches the kind) — every
    /// address is minted by the tree, so the read is total
    pub fn span(self, ast: &crate::Ast) -> Span {
        ast.span_of(self)
    }
}

impl<T: NodeKind> Handle<T> {
    /// the universal address — the handle's arena kind plus its slot
    pub fn any(self) -> AnyHandle {
        AnyHandle {
            kind: T::KIND,
            idx: self.idx,
        }
    }
}

impl<T: NodeKind> From<Handle<T>> for AnyHandle {
    fn from(h: Handle<T>) -> AnyHandle {
        h.any()
    }
}

/// every node carries its own span (D6) — the field is public on the
/// node; this trait exposes it to generic code (Handle::span, the
/// slot enums' span dispatch).
pub trait HasSpan {
    fn span(&self) -> Span;
}

/// Maps a node kind to its arena on the store — the one trait every
/// node implements, wiring `Allocate`/`get`.
pub trait NodeStore: HasSpan + NodeKind + Sized {
    fn arena(ast: &crate::Ast) -> &Arena<Self>;
    fn arena_mut(ast: &mut crate::Ast) -> &mut Arena<Self>;
}

/// THE EDGE LAW: a node's structural children, declared once beside the
/// node's fields. `h` is the node's own handle (expression nodes hand it
/// to [`crate::ast::expr::expr_children`]); `visit` receives every child
/// in source order. Sealed like the module itself: never re-exported, so
/// the world sees the doors (`Handle::children`, `AnyHandle::children`,
/// the slot enums' methods), not the trait.
pub trait NodeChildren: NodeStore {
    fn children(h: Handle<Self>, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle));
}

impl<T: NodeChildren> Handle<T> {
    /// the typed children door — the trait's face over the node's own
    /// declaration
    pub(crate) fn children(self, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        T::children(self, ast, visit)
    }
}

impl AnyHandle {
    /// the node's structural children — every walker's one recursion
    /// door (the kind dispatch lives in the store's inventory, so a
    /// kind without a declaration fails to compile)
    pub fn children(self, ast: &crate::Ast, visit: &mut dyn FnMut(AnyHandle)) {
        crate::ast::store::children_of_any(ast, self, visit)
    }
}

impl<T: NodeStore> Handle<T> {
    /// the typed read — the capsule law says callers hold handles
    /// minted by the tree, so the read is total
    pub fn get(self, ctx: &crate::Ast) -> &T {
        NodeStore::arena(ctx).get(self.idx)
    }
    /// the node's own span (spans live IN the node — D6)
    pub fn span(self, ctx: &crate::Ast) -> Span {
        self.get(ctx).span()
    }
}

/// construction behind ONE door: `p.alloc(node)` (the Parser's only
/// allocation door). Every node type implements it through the two
/// macros below — slot-returning (`XNode { .. }` → `ExprRef::X`) and
/// handle-returning (closed positions) — so a frame never holds the
/// store. The span-is-ordered sentence lives in `Ast::alloc`.
pub(crate) trait Allocate {
    type Out;
    fn allocate_into(self, ctx: &mut crate::Ast) -> Self::Out;
}

/// slot-returning `Allocate` impl: the trait impl is born HERE, at the
/// node type's one invocation — landing the node in its arena hands
/// back its slot (`ExprRef::X`), every node knowing its own slot. A
/// frame never calls this: construction goes through the ONE door,
/// `p.alloc(node)` (the Parser's `Allocate` door).
macro_rules! slot_alloc {
    ($ty:ty, $slot:ident :: $var:ident) => {
        impl crate::ast::handle::Allocate for $ty {
            type Out = $slot;
            fn allocate_into(self, ctx: &mut $crate::Ast) -> $slot {
                $slot::$var($crate::Ast::alloc(ctx, self))
            }
        }
    };
}
pub(crate) use slot_alloc;

/// handle-returning `Allocate` impl for closed slots (BlockNode
/// bodies, WhenArmNode arms — positions that hold exactly one kind and
/// never an Error): the trait impl is born HERE, at the node type's
/// one invocation, handing back the node's own `Handle`. A frame never
/// calls this: construction goes through the ONE door, `p.alloc(node)`.
macro_rules! plain_alloc {
    ($ty:ty) => {
        impl crate::ast::handle::Allocate for $ty {
            type Out = $crate::ast::handle::Handle<$ty>;
            fn allocate_into(self, ctx: &mut $crate::Ast) -> Self::Out {
                ctx.alloc(self)
            }
        }
    };
}
pub(crate) use plain_alloc;

/// generate a slot enum's `span(ctx)` — one arm per variant, each a
/// typed handle read (or-patterns can't unify distinct handle types).
///
/// Same laws as the alloc macros: the re-export chain stays
/// `pub(crate)` (a macro_rules definition is module-private, so `pub`
/// is not a legal spelling), and the `span` methods it expands into
/// keep their own visibility marker — it rides the re-exported type,
/// not the sealed module.
macro_rules! slot_span {
    ($self:expr, $ctx:expr, $( $slot:ident :: $var:ident ),* $(,)?) => {
        match $self {
            $( $slot::$var(h) => h.span($ctx), )*
        }
    };
}
pub(crate) use slot_span;

/// generate a slot enum's `any()` — one arm per variant, each the
/// typed handle's universal address (the tree index's walk currency).
/// Same macro laws as `slot_span` (the re-export chain stays
/// `pub(crate)`; the generated method keeps its own marker).
macro_rules! slot_any {
    ($self:expr, $( $slot:ident :: $var:ident ),* $(,)?) => {
        match $self {
            $( $slot::$var(h) => h.any(), )*
        }
    };
}
pub(crate) use slot_any;

/// generate a slot enum's `children(ast, visit)` — one arm per variant,
/// each the bound's own `children` declaration (a typed handle's
/// `NodeChildren` impl; a variant that embeds another slot enum,
/// `StmtRef::Expr(ExprRef)`, rides that enum's method).
///
/// Same macro laws as `slot_span` (the re-export chain stays
/// `pub(crate)`; the generated method keeps its own marker).
macro_rules! slot_children {
    ($self:expr, $ast:expr, $visit:expr, $( $slot:ident :: $var:ident ),* $(,)?) => {
        match $self {
            $( $slot::$var(h) => h.children($ast, $visit), )*
        }
    };
}
pub(crate) use slot_children;
