//! The modifier chain — `ModifierNode`/`ModKind` and the derived
//! views every decl reads (`Vis`, `Linkage`, `item_vis`/
//! `item_is_async`/`item_linkage`): the chain is the one storage, the
//! flags are its reads.

use crate::lexer::span::Span;

/// module-item visibility — the three flat tiers
/// (`export`/`public` spellings; members keep the member dial)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Vis {
    /// `export` (an item) / `public` (a member) — crosses packages
    Pub,
    /// `export(pkg)` / `public(pkg)` — package-wide, no further
    Pkg,
    /// unannotated module items **and members** — file-private
    /// (the default)
    Self_,
}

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
/// The other member kinds (`static`/`const`) land on the decls inside
/// type bodies; the item kinds (`offer`/`host`/`intrinsic`) belong to
/// the module-level item decls and land with them.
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
    /// `offer function` — the host-callable declaration surface
    Offer,
    /// `host` — the native linkage (the embedding host package)
    Host,
    /// `intrinsic` — the engine linkage (the engine package's own rows)
    Intrinsic,
}
