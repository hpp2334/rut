//! Structs, classes, interfaces, primitives — and their member
//! satellites: field and method declarations. Field/method lists are
//! SLOTS: a broken member region is an `ErrorNode` beside the
//! survivors. The linkage vocabulary (the `host`/`builtin` modifier
//! rows' derived view) lives here too — one node per kind, linkage
//! rides the modifier chain.

use crate::ast::doc::DocData;
use crate::ast::error::ErrorNode;
use crate::ast::expr::{BlockNode, ExprRef};
use crate::ast::handle::{AnyHandle, Handle};
use crate::ast::item::{ItemRef, Vis};
use crate::ast::ty::TyRef;
use crate::slot_alloc;
use crate::Name;
use rut_core::IdentId;
use rut_lexer::span::Span;

/// Who implements a declaration — the modifier chain's derived view.
/// One node per kind; the linkage never splits the node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Linkage {
    /// no linkage modifier spelled — the ordinary form
    Plain,
    /// `host` — the embedding Rust (a registered `NativeModule`)
    Host,
    /// `builtin` — the engine itself, compiler-lowered (core only).
    /// `ambient: true` is `prelude builtin` (binds without `use`);
    /// `false` is `pub builtin` (import-gated).
    Builtin { ambient: bool },
}

impl Linkage {
    /// THE VIS LAW — one accessor branch: a crossing decl
    /// (`Builtin`/`Host` linkage) is the engine's/embedder's own
    /// contract, public by construction — `Vis::Pub` unless it spelled
    /// a narrower scope of its own. The type views and the member
    /// views derive through this one statement; a `Plain` decl keeps
    /// its spelled (or module-private default) vis.
    pub fn forces_pub(self) -> bool {
        !matches!(self, Linkage::Plain)
    }
}

/// the spelled linkage — the item accessors' shared derivation
/// (`Linkage::Plain` when no linkage modifier rides the chain)
pub fn item_linkage(modifiers: &[ModifierNode]) -> Linkage {
    for m in modifiers {
        match m.kind {
            ModKind::Host => return Linkage::Host,
            ModKind::Builtin { ambient } => return Linkage::Builtin { ambient },
            _ => {}
        }
    }
    Linkage::Plain
}

/// the spelled ambient gate — `prelude builtin` (ambient); the item
/// accessors' shared derivation (`false` = a plain or import-gated decl)
pub fn item_ambient(modifiers: &[ModifierNode]) -> bool {
    modifiers
        .iter()
        .any(|m| matches!(m.kind, ModKind::Builtin { ambient: true }))
}

/// `struct Name<..> { fields; methods }` — fields first, then methods.
#[derive(Clone, Debug)]
pub struct StructNode {
    pub span: Span,
    /// the `{..}` region, braces included — the head slice's right cut
    /// (the LSP verbatim law: decl text is a span×src slice)
    pub body_span: Span,
    /// did the body frame eat the decl's own `}`? `false` when the
    /// parse closed the body at EOF — the decl is still open (the
    /// edit lane's survivor rule asks exactly this)
    pub closed: bool,
    /// the modifier chain in source order — `vis()` derives from it
    pub modifiers: Vec<ModifierNode>,
    pub name: Name,
    pub generics: Vec<IdentId>,
    /// admission-only bounds on the struct's own generics
    /// (`struct Box<K requires Hash>`)
    pub requires: Vec<(IdentId, TyRef)>,
    pub fields: Vec<FieldRef>,
    pub methods: Vec<MethodRef>,
    pub doc: DocData,
}

impl StructNode {
    /// the spelled item visibility — `Vis::Self_` when unannotated
    pub fn vis(&self) -> Vis {
        item_vis(&self.modifiers)
    }
    /// the spelled linkage — `Plain` / `Host` (a `host struct`)
    pub fn linkage(&self) -> Linkage {
        item_linkage(&self.modifiers)
    }
    /// spelled `prelude builtin`? (no grammar spells it on a struct
    /// today — the accessor derives, so a future spelling needs no
    /// second read lane)
    pub fn ambient(&self) -> bool {
        item_ambient(&self.modifiers)
    }
}

/// `class Name<..> { fields; methods }` — or the positional newtype
/// `class Name(Wrapped);` (the desugared one-`inner`-field shape).
#[derive(Clone, Debug)]
pub struct ClassNode {
    pub span: Span,
    /// the `{..}` region, braces included — the head slice's right cut.
    /// The newtype spelling (`class Name(Wrapped);`) has no braces: the
    /// span degenerates to the decl's own terminator cut
    pub body_span: Span,
    /// the modifier chain in source order — `vis()` derives from it
    pub modifiers: Vec<ModifierNode>,
    pub name: Name,
    pub generics: Vec<IdentId>,
    /// admission-only bounds on the class's own generics
    /// (`class HashMap<K requires Hashable, V>`)
    pub requires: Vec<(IdentId, TyRef)>,
    /// the positional one-field decl (`class JsonI64(i64);`) — arms the
    /// call construction at the checker
    pub newtype: bool,
    /// did the body frame eat the decl's own `}`? `false` when the
    /// parse closed the body at EOF — the decl is still open (the
    /// edit lane's survivor rule asks exactly this); `true` for the
    /// newtype spelling, whose terminator is the `;`
    pub closed: bool,
    pub fields: Vec<FieldRef>,
    pub methods: Vec<MethodRef>,
    pub doc: DocData,
}

impl ClassNode {
    /// the spelled item visibility — `Vis::Self_` when unannotated
    pub fn vis(&self) -> Vis {
        item_vis(&self.modifiers)
    }
    /// the spelled linkage — `Plain` / `Builtin { ambient }` (a
    /// `builtin class`)
    pub fn linkage(&self) -> Linkage {
        item_linkage(&self.modifiers)
    }
    /// `prelude builtin` (ambient) — binds without `use`
    pub fn ambient(&self) -> bool {
        item_ambient(&self.modifiers)
    }
}

/// `interface Name<..> { fn sig(..) -> T; .. }` — signatures only;
/// satisfaction is structural.
#[derive(Clone, Debug)]
pub struct InterfaceNode {
    pub span: Span,
    /// the `{..}` region, braces included — the head slice's right cut
    pub body_span: Span,
    /// did the body frame eat the interface's own `}`? `false` when
    /// the parse closed the body at EOF — the interface is still open
    /// (the edit lane's survivor rule asks exactly this)
    pub closed: bool,
    /// the modifier chain in source order — `vis()` derives from it
    pub modifiers: Vec<ModifierNode>,
    pub name: Name,
    pub generics: Vec<IdentId>,
    pub methods: Vec<MethodRef>,
    pub doc: DocData,
}

impl InterfaceNode {
    /// the spelled item visibility — `Vis::Self_` when unannotated
    pub fn vis(&self) -> Vis {
        item_vis(&self.modifiers)
    }
}

/// one modifier — a SPANNED child node riding the decl in source
/// order; the decl's flags are the DERIVED view (the node's
/// accessors), never the storage
#[derive(Clone, Debug)]
pub struct ModifierNode {
    pub span: Span,
    pub kind: ModKind,
}

impl ModifierNode {
    /// the `pub(..)` visibility this modifier spells, if any
    pub fn vis(&self) -> Option<Vis> {
        match self.kind {
            ModKind::Pub(v) => Some(v),
            _ => None,
        }
    }
}

/// the spelled item visibility — `Vis::Self_` (module-private) when
/// unannotated; the item accessors' shared derivation
pub fn item_vis(modifiers: &[ModifierNode]) -> Vis {
    modifiers
        .iter()
        .find_map(ModifierNode::vis)
        .unwrap_or(Vis::Self_)
}

/// spelled `async`? — the item accessors' shared derivation
pub fn item_is_async(modifiers: &[ModifierNode]) -> bool {
    modifiers.iter().any(|m| matches!(m.kind, ModKind::Async))
}

/// the item modifier set. Member kinds (`static`/`marker`) land on the
/// decls inside type bodies; the item kinds (`entry`/`host`/`builtin`)
/// belong to the module-level item decls and land with them.
#[derive(Clone, Debug)]
pub enum ModKind {
    /// `pub`, `pub(super)`, `pub(pkg)` — the span covers the parens
    Pub(Vis),
    /// `async`
    Async,
    /// `static`
    Static,
    /// `[disposal]` etc. — the span covers the brackets
    Marker(IdentId),
    /// `entry fn` — the host-callable declaration surface
    Entry,
    /// `host` — the native linkage (the embedding Rust)
    Host,
    /// `builtin` with its ambient gate — the span covers the whole
    /// spelling (`prelude builtin` ambient / `pub builtin` import-gated)
    Builtin { ambient: bool },
}

/// struct/class field: `pub(..)`? `static`? name: ty (= init)?
#[derive(Clone, Debug)]
pub struct FieldDeclNode {
    pub span: Span,
    /// the modifier chain in source order — `vis()`/`is_static()`
    /// derive from it
    pub modifiers: Vec<ModifierNode>,
    pub name: Name,
    pub ty: TyRef,
    pub init: Option<ExprRef>,
    pub doc: DocData,
}

impl FieldDeclNode {
    /// the spelled member visibility, if any
    pub fn vis(&self) -> Option<Vis> {
        self.modifiers.iter().find_map(|m| match m.kind {
            ModKind::Pub(v) => Some(v),
            _ => None,
        })
    }
    /// spelled `static`?
    pub fn is_static(&self) -> bool {
        self.modifiers
            .iter()
            .any(|m| matches!(m.kind, ModKind::Static))
    }
}

/// `pub(..)`? `[marker]`? `async`? fn name<..>(self, ..) -> T { .. }`
#[derive(Clone, Debug)]
pub struct MethodDeclNode {
    /// starts at the member's FIRST token — the leading modifier when
    /// one is spelled, `fn` otherwise
    pub span: Span,
    /// the modifier chain in source order — `vis()`/`is_async()`/
    /// `marker()` derive from it
    pub modifiers: Vec<ModifierNode>,
    pub name: Name,
    pub generics: Vec<IdentId>,
    /// inline admission-only bounds on the method's own generics
    pub bounds: Vec<(IdentId, TyRef)>,
    pub params: Vec<crate::ast::item::ParamRef>,
    pub ret: Option<TyRef>,
    /// `None` in interfaces / surface classes / diagnosed bodiless forms
    pub body: Option<Handle<BlockNode>>,
    pub doc: DocData,
}

impl MethodDeclNode {
    /// the spelled member visibility, if any
    pub fn vis(&self) -> Option<Vis> {
        self.modifiers.iter().find_map(|m| match m.kind {
            ModKind::Pub(v) => Some(v),
            _ => None,
        })
    }
    /// spelled `async`?
    pub fn is_async(&self) -> bool {
        self.modifiers
            .iter()
            .any(|m| matches!(m.kind, ModKind::Async))
    }
    /// the designated surface the member fills (`[disposal]` /
    /// `[iterable]` / `[constructor]`) — validated by the checker
    pub fn marker(&self) -> Option<IdentId> {
        self.modifiers.iter().find_map(|m| match m.kind {
            ModKind::Marker(w) => Some(w),
            _ => None,
        })
    }
}

/// the field slot — a field or an ErrorNode in its place
#[derive(Clone, Copy, Debug)]
pub enum FieldRef {
    Field(Handle<FieldDeclNode>),
    Error(Handle<ErrorNode>),
}

impl FieldRef {
    /// the universal address — the tree index's walk currency
    pub fn any(self) -> AnyHandle {
        crate::slot_any!(self, FieldRef::Field, FieldRef::Error)
    }
    pub fn span(self, ctx: &crate::Ast) -> Span {
        match self {
            FieldRef::Field(h) => h.span(ctx),
            FieldRef::Error(h) => h.span(ctx),
        }
    }
    pub fn is_error(self) -> bool {
        matches!(self, FieldRef::Error(_))
    }
    pub fn as_field(self) -> Option<Handle<FieldDeclNode>> {
        match self {
            FieldRef::Field(h) => Some(h),
            FieldRef::Error(_) => None,
        }
    }
}

/// the method slot — a method or an ErrorNode in its place
#[derive(Clone, Copy, Debug)]
pub enum MethodRef {
    Method(Handle<MethodDeclNode>),
    Error(Handle<ErrorNode>),
}

impl MethodRef {
    /// the universal address — the tree index's walk currency
    pub fn any(self) -> AnyHandle {
        crate::slot_any!(self, MethodRef::Method, MethodRef::Error)
    }
    pub fn span(self, ctx: &crate::Ast) -> Span {
        match self {
            MethodRef::Method(h) => h.span(ctx),
            MethodRef::Error(h) => h.span(ctx),
        }
    }
    pub fn is_error(self) -> bool {
        matches!(self, MethodRef::Error(_))
    }
    pub fn as_method(self) -> Option<Handle<MethodDeclNode>> {
        match self {
            MethodRef::Method(h) => Some(h),
            MethodRef::Error(_) => None,
        }
    }
}

slot_alloc!(FieldDeclNode, FieldRef::Field);
slot_alloc!(MethodDeclNode, MethodRef::Method);
slot_alloc!(StructNode, ItemRef::Struct);
slot_alloc!(ClassNode, ItemRef::Class);
slot_alloc!(InterfaceNode, ItemRef::Interface);
slot_alloc!(PrimitiveNode, ItemRef::Primitive);

/// `builtin primitive <name> { .. }` — a boot primitive's surface
/// statement (`str`/`bytes`/`opaque`): NOT a class.
#[derive(Clone, Debug)]
pub struct PrimitiveNode {
    /// starts at the item's FIRST token — the leading modifier when
    /// one is spelled, the linkage keyword otherwise
    pub span: Span,
    /// the `{..}` region, braces included — the head slice's right cut
    pub body_span: Span,
    /// did the frame eat the member list's own `}`? `false` when the
    /// parse closed the list at EOF — the item is still open (the
    /// edit lane's survivor rule asks exactly this)
    pub closed: bool,
    /// the modifier chain in source order — `vis()`/`ambient()` derive
    /// from it
    pub modifiers: Vec<ModifierNode>,
    pub name: Name,
    pub members: Vec<MethodRef>,
    pub doc: DocData,
}

impl PrimitiveNode {
    /// the spelled item visibility — `Vis::Self_` when unannotated
    pub fn vis(&self) -> Vis {
        item_vis(&self.modifiers)
    }
    /// the spelled linkage — always `Builtin { ambient }` (the
    /// grammar spells `primitive` only behind `builtin`)
    pub fn linkage(&self) -> Linkage {
        item_linkage(&self.modifiers)
    }
    /// `prelude builtin` (ambient) — binds without `use`
    pub fn ambient(&self) -> bool {
        item_ambient(&self.modifiers)
    }
}
