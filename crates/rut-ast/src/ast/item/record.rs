//! Structs, interfaces, primitives — and their member
//! satellites: field and method declarations. Field/method lists are
//! SLOTS: a broken member region is an `ErrorNode` beside the
//! survivors. The linkage vocabulary (the `host` modifier row's
//! derived view) lives here too — one node per kind, linkage rides the
//! modifier chain.

use crate::ast::doc::DocData;
use crate::ast::error::ErrorNode;
use crate::ast::expr::{BlockNode, ExprRef};
use crate::ast::handle::{AnyHandle, Handle};
use crate::ast::item::{ItemRef, Vis};
use crate::ast::ty::TyRef;
use crate::lexer::span::Span;
use crate::slot_alloc;
use crate::Name;

/// Who implements a declaration — the modifier chain's derived view.
/// One node per kind; the linkage never splits the node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Linkage {
    /// no linkage modifier spelled — the ordinary form
    Plain,
    /// `host` — a bodiless signature row the embedding Rust binds
    /// under the package-name scope
    Host,
    /// `intrinsic` — the engine implements the declaration (legal only
    /// in the engine package; it keeps the spelled `export`/private dial)
    Intrinsic,
}

/// the spelled linkage — the item accessors' shared derivation
/// (`Linkage::Plain` when no linkage modifier rides the chain)
pub fn item_linkage(modifiers: &[ModifierNode]) -> Linkage {
    for m in modifiers {
        match m.kind {
            ModKind::Host => return Linkage::Host,
            ModKind::Intrinsic => return Linkage::Intrinsic,
            _ => {}
        }
    }
    Linkage::Plain
}

/// `struct Name<..> { fields; methods }`
#[derive(Clone, Debug)]
pub struct StructNode {
    pub span: Span,
    /// the `{..}` region, braces included — the head slice's right cut
    pub body_span: Span,
    /// the modifier chain in source order — `vis()` derives from it
    pub modifiers: Vec<ModifierNode>,
    pub name: Name,
    pub generics: Vec<Name>,
    /// admission-only bounds on the struct's own generics
    /// (`struct HashMap<K requires Hashable, V>`)
    pub requires: Vec<(Name, TyRef)>,
    /// the head's declared interfaces, in source order — signatures
    /// only, the members stay in the body
    pub impls: Vec<TyRef>,
    /// did the body frame eat the decl's own `}`? `false` when the
    /// parse closed the body at EOF — the decl is still open (the
    /// edit lane's survivor rule asks exactly this)
    pub closed: bool,
    pub fields: Vec<FieldRef>,
    pub methods: Vec<MethodRef>,
    pub doc: DocData,
}

impl StructNode {
    /// the spelled item visibility — `Vis::Self_` when unannotated
    pub fn vis(&self) -> Vis {
        item_vis(&self.modifiers)
    }
    /// the spelled linkage — `Plain` / `Intrinsic` (an `intrinsic
    /// struct` is the engine's hidden-layout type)
    pub fn linkage(&self) -> Linkage {
        item_linkage(&self.modifiers)
    }
}

/// `interface Name<..> { function sig(..) -> T; .. }` — signatures only;
/// a type conforms by naming the interface on its own head.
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
    pub generics: Vec<Name>,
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
    /// the spelled visibility this modifier carries, if any — both
    /// the item dial (`export(..)`) and the member dial (`public(..)`)
    pub fn vis(&self) -> Option<Vis> {
        match self.kind {
            ModKind::Export(v) | ModKind::Public(v) => Some(v),
            _ => None,
        }
    }
}

/// the spelled item visibility — `Vis::Self_` (file-private) when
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

/// the item modifier set. The visibility dials are two: `Export`
/// rides ROOT items only (`export`, `export(pkg)`); `Public` rides
/// struct members only (`public`, `public(pkg)`) — the member dial.
/// The other member kinds (`static`/`const`/`marker`) land on the
/// decls inside type bodies; the item kinds (`offer`/`host`/
/// `intrinsic`) belong to the module-level item decls and land with
/// them.
#[derive(Clone, Debug)]
pub enum ModKind {
    /// `export`, `export(pkg)` — the ROOT item's visibility spelling
    /// (the span covers the parens)
    Export(Vis),
    /// `public`, `public(pkg)` — the struct MEMBER's visibility
    /// spelling (the span covers the parens)
    Public(Vis),
    /// `async`
    Async,
    /// `static`
    Static,
    /// `const` — the member's const dial, the const law's member half
    Const,
    /// `[disposal]` etc. — the span covers the brackets; the inner
    /// `Name` carries the WORD's own token span (the source door:
    /// `Doc::text(word.span)` reads the marker's spelling)
    Marker(Name),
    /// `offer function` — the host-callable declaration surface
    Offer,
    /// `host` — the native linkage (the embedding host package)
    Host,
    /// `intrinsic` — the engine linkage (the engine package's own rows)
    Intrinsic,
}

/// struct field: `public(..)`? `static`? name: ty (= init)?
#[derive(Clone, Debug)]
pub struct FieldDeclNode {
    pub span: Span,
    /// the modifier chain in source order — `vis()`/`is_static()`/
    /// `is_const()` derive from it
    pub modifiers: Vec<ModifierNode>,
    pub name: Name,
    pub ty: TyRef,
    pub init: Option<ExprRef>,
    pub doc: DocData,
}

impl FieldDeclNode {
    /// the spelled member visibility, if any — the member dial
    /// (`public`/`public(pkg)`) only
    pub fn vis(&self) -> Option<Vis> {
        self.modifiers.iter().find_map(|m| match m.kind {
            ModKind::Public(v) => Some(v),
            _ => None,
        })
    }
    /// spelled `static`?
    pub fn is_static(&self) -> bool {
        self.modifiers
            .iter()
            .any(|m| matches!(m.kind, ModKind::Static))
    }
    /// spelled `const`?
    pub fn is_const(&self) -> bool {
        self.modifiers
            .iter()
            .any(|m| matches!(m.kind, ModKind::Const))
    }
}

/// `public(..)`? `[marker]`? `async`? function name<..>(self, ..) -> T { .. }`
#[derive(Clone, Debug)]
pub struct MethodDeclNode {
    /// starts at the member's FIRST token — the leading modifier when
    /// one is spelled, `function` otherwise
    pub span: Span,
    /// the modifier chain in source order — `vis()`/`is_async()`/
    /// `marker()` derive from it
    pub modifiers: Vec<ModifierNode>,
    pub name: Name,
    pub generics: Vec<Name>,
    /// inline admission-only bounds on the method's own generics
    pub bounds: Vec<(Name, TyRef)>,
    pub params: Vec<crate::ast::item::ParamRef>,
    pub ret: Option<TyRef>,
    /// `None` in interfaces / intrinsic members / bodiless signatures
    pub body: Option<Handle<BlockNode>>,
    pub doc: DocData,
}

impl MethodDeclNode {
    /// the spelled member visibility, if any — the member dial
    /// (`public`/`public(pkg)`) only
    pub fn vis(&self) -> Option<Vis> {
        self.modifiers.iter().find_map(|m| match m.kind {
            ModKind::Public(v) => Some(v),
            _ => None,
        })
    }
    /// spelled `async`?
    pub fn is_async(&self) -> bool {
        self.modifiers
            .iter()
            .any(|m| matches!(m.kind, ModKind::Async))
    }
    /// the designated surface the member fills (`[disposal]`) —
    /// validated by the checker
    pub fn marker(&self) -> Option<Name> {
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
slot_alloc!(InterfaceNode, ItemRef::Interface);
slot_alloc!(PrimitiveNode, ItemRef::Primitive);

/// `intrinsic primitive <boot> { .. }` — a boot primitive's surface
/// statement (`str`/`bytes`/`opaque`): NOT a struct. Ambient by kind:
/// the grammar takes no visibility and no modifiers; `intrinsic` is the
/// one linkage spelling.
#[derive(Clone, Debug)]
pub struct PrimitiveNode {
    /// starts at the item's FIRST token — the `intrinsic` keyword
    pub span: Span,
    /// the `{..}` region, braces included — the head slice's right cut
    pub body_span: Span,
    /// did the frame eat the member list's own `}`? `false` when the
    /// parse closed the list at EOF — the item is still open (the
    /// edit lane's survivor rule asks exactly this)
    pub closed: bool,
    pub name: Name,
    /// the primitive's type parameters (`primitive map<K, V>`) — bounds
    pub generics: Vec<Name>,
    pub members: Vec<MethodRef>,
    pub doc: DocData,
}
