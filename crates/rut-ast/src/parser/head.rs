//! The one item-head derivation table and its readers: `item_head`
//! derives every declaration head and refused scalar head from the
//! cursor alone; `at_decl_head`/`decl_head_kind` are the boundary
//! readers; `classify_item`/`classify_export` dispatch the frames;
//! `refuse_scope_head` and `scope_after_head` are the visibility
//! head's voice and scope. No consumer re-spells a keyword set.

use super::frame::Frame;
use super::frame::SurfaceFrame;
use super::frame::{
    EnumFrame, ExportFrame, FnFrame, ImportFrame, InterfaceFrame, ModuleConstFrame, TyDeclFrame,
    TypeAliasFrame,
};
use crate::lexer::span::Span;
use crate::lexer::token::Tok;
use crate::parser::Parser;
use crate::{Linkage, ModKind, ModifierNode, Vis};

// ---- item dispatch ----

/// the item-span law's lo: the first modifier's own lo when one is
/// spelled, the keyword's otherwise (v3.1: an item's span starts at
/// its FIRST source token)
pub(crate) fn item_lo(mods: &[ModifierNode], kw_lo: u32) -> u32 {
    mods.first().map(|m| m.span.lo).unwrap_or(kw_lo)
}

/// append one modifier node — the span covers exactly the modifier's
/// spelled tokens
fn with_mod(mut mods: Vec<ModifierNode>, span: Span, kind: ModKind) -> Vec<ModifierNode> {
    mods.push(ModifierNode { span, kind });
    mods
}

/// The one item-head derivation table's kind — every declaration head
/// and refused scalar head the grammar knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ItemHeadKind {
    Import,
    Export,
    Const,
    Type,
    Enum,
    Struct,
    Interface,
    Fn,
    AsyncFn,
    OfferFn,
    HostFn,
    HostAsyncFn,
    IntrinsicFn,
    IntrinsicStruct,
    IntrinsicPrimitive,
    PublicScoped,
    ModuleLet,
    StatementKeyword,
    PrimitiveRefused,
}

impl ItemHeadKind {
    /// Does this head mark a declaration boundary in a block / item
    /// resync? `const` can be a local statement; `let`, statement
    /// keywords and refused heads are not declarations.
    pub(crate) fn is_block_boundary(self) -> bool {
        matches!(
            self,
            ItemHeadKind::Import
                | ItemHeadKind::Export
                | ItemHeadKind::Type
                | ItemHeadKind::Enum
                | ItemHeadKind::Struct
                | ItemHeadKind::Interface
                | ItemHeadKind::Fn
                | ItemHeadKind::AsyncFn
                | ItemHeadKind::OfferFn
                | ItemHeadKind::HostFn
                | ItemHeadKind::HostAsyncFn
                | ItemHeadKind::IntrinsicFn
                | ItemHeadKind::IntrinsicStruct
                | ItemHeadKind::IntrinsicPrimitive
        )
    }

    /// The head's spelling, for diagnostics.
    pub(crate) fn word(self) -> &'static str {
        match self {
            ItemHeadKind::Import => "import",
            ItemHeadKind::Export => "export",
            ItemHeadKind::Const => "const",
            ItemHeadKind::Type => "type",
            ItemHeadKind::Enum => "enum",
            ItemHeadKind::Struct => "struct",
            ItemHeadKind::Interface => "interface",
            ItemHeadKind::Fn => "function",
            ItemHeadKind::AsyncFn => "async function",
            ItemHeadKind::OfferFn => "offer function",
            ItemHeadKind::HostFn => "host function",
            ItemHeadKind::HostAsyncFn => "host async function",
            ItemHeadKind::IntrinsicFn => "intrinsic function",
            ItemHeadKind::IntrinsicStruct => "intrinsic struct",
            ItemHeadKind::IntrinsicPrimitive => "intrinsic primitive",
            ItemHeadKind::PublicScoped => "public",
            ItemHeadKind::ModuleLet => "let",
            ItemHeadKind::StatementKeyword => "statement",
            ItemHeadKind::PrimitiveRefused => "primitive",
        }
    }

    /// The declaration refusal sentence for statement/block position.
    pub(crate) fn decl_message(self) -> &'static str {
        match self {
            ItemHeadKind::Import => IMPORT_SCOPE_MSG,
            ItemHeadKind::Export => EXPORT_SCOPE_MSG,
            ItemHeadKind::Struct | ItemHeadKind::IntrinsicStruct => {
                "a `struct` declaration cannot appear inside a body"
            }
            ItemHeadKind::Interface => "an `interface` declaration cannot appear inside a body",
            ItemHeadKind::Enum => "an `enum` declaration cannot appear inside a body",
            ItemHeadKind::Type => "a `type` declaration cannot appear inside a body",
            ItemHeadKind::Const => "a `const` declaration cannot appear inside a body",
            ItemHeadKind::Fn
            | ItemHeadKind::AsyncFn
            | ItemHeadKind::OfferFn
            | ItemHeadKind::HostFn
            | ItemHeadKind::HostAsyncFn
            | ItemHeadKind::IntrinsicFn => "a `function` declaration cannot appear inside a body",
            ItemHeadKind::IntrinsicPrimitive => {
                "an `intrinsic primitive` declaration cannot appear inside a body"
            }
            ItemHeadKind::PublicScoped
            | ItemHeadKind::ModuleLet
            | ItemHeadKind::StatementKeyword
            | ItemHeadKind::PrimitiveRefused => "a declaration cannot appear inside a body",
        }
    }
}

/// The probe's answer: a declaration head (with whether its name
/// lookahead is present), a refused scalar head, or no head at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ItemHead {
    Declaration { kind: ItemHeadKind, named: bool },
    Refused { kind: ItemHeadKind },
    None,
}

// ---- the import edge ----

/// The top-level law's three sentences. `import` (and its `export …
/// from` re-export) declares at module scope: the statement grammar
/// refuses the head inside any body (stmt.rs), and a struct body
/// refuses the clause at member position (`TypeBodyFrame`). One voice
/// per head, wherever a non-module list would otherwise misread it —
/// a body reads a path, a struct body a field.
pub(crate) const IMPORT_SCOPE_MSG: &str =
    "`import` is a top-level declaration — imports and re-exports live at the top of a file, not inside a body";
pub(crate) const EXPORT_SCOPE_MSG: &str =
    "`export` marks a top-level declaration — exports and re-exports live at the top of a file, not inside a body";
pub(crate) const PUBLIC_STMT_MSG: &str = "`public` marks a struct member — not a statement";

impl Parser<'_> {
    /// The closure head — `function` immediately followed by `(`. The one
    /// expression form that begins with a declaration keyword; the item-head
    /// table asks this predicate, never its own token pair.
    pub(crate) fn at_closure_head(&self) -> bool {
        self.at_kw("function") && matches!(self.peek(1).tok, Tok::LParen)
    }

    /// THE sync boundary: the cursor is on a declaration head that has its
    /// name. The one reader of `item_head`'s answer for "does a skip stop
    /// here / does an open block hand the cursor back to the module frame".
    pub(crate) fn at_decl_head(&self) -> bool {
        matches!(self.item_head(),
            ItemHead::Declaration { kind, named } if kind.is_block_boundary() && named)
    }

    /// THE statement-position refusal: the block-boundary declaration kind at
    /// the cursor, named or not (an unnamed head inside a body is a broken
    /// declaration; the closure head already answers `None`).
    pub(crate) fn decl_head_kind(&self) -> Option<ItemHeadKind> {
        match self.item_head() {
            ItemHead::Declaration { kind, .. } if kind.is_block_boundary() => Some(kind),
            _ => None,
        }
    }

    /// THE item-head table — a read-only probe: derives every item head
    /// and its modifier lookahead from the cursor alone. `classify_item`,
    /// `classify_export`, `at_decl_head`, `decl_head_kind`, `sync_item` and
    /// block boundaries all ask this one derivation; no consumer re-spells
    /// a keyword set.
    pub(crate) fn item_head(&self) -> ItemHead {
        let ident_at = |n: usize| matches!(&self.peek(n).tok, Tok::Ident);
        let at = |n: usize, w: &str| self.peek_ident(n) == Some(w);
        if !matches!(self.tok(), Tok::Ident) {
            return ItemHead::None;
        }
        let w = self.tok_text();
        let decl = |kind, named| ItemHead::Declaration { kind, named };
        match w {
            "import" => decl(ItemHeadKind::Import, true),
            "export" => decl(ItemHeadKind::Export, true),
            "const" => decl(ItemHeadKind::Const, ident_at(1)),
            "type" => decl(ItemHeadKind::Type, ident_at(1)),
            "enum" => decl(ItemHeadKind::Enum, ident_at(1)),
            "struct" => decl(ItemHeadKind::Struct, ident_at(1)),
            "interface" => decl(ItemHeadKind::Interface, ident_at(1)),
            // the closure — an expression, no item head
            "function" if self.at_closure_head() => ItemHead::None,
            "function" => decl(ItemHeadKind::Fn, ident_at(1)),
            "async" if at(1, "function") => decl(ItemHeadKind::AsyncFn, ident_at(2)),
            "offer" if at(1, "function") => decl(ItemHeadKind::OfferFn, ident_at(2)),
            "host" if at(1, "function") => decl(ItemHeadKind::HostFn, ident_at(2)),
            "host" if at(1, "async") && at(2, "function") => {
                decl(ItemHeadKind::HostAsyncFn, ident_at(3))
            }
            "intrinsic" if at(1, "function") => decl(ItemHeadKind::IntrinsicFn, ident_at(2)),
            "intrinsic" if at(1, "struct") => decl(ItemHeadKind::IntrinsicStruct, ident_at(2)),
            "intrinsic" if at(1, "primitive") => {
                decl(ItemHeadKind::IntrinsicPrimitive, ident_at(2))
            }
            "public" => ItemHead::Refused {
                kind: ItemHeadKind::PublicScoped,
            },
            "let" => ItemHead::Refused {
                kind: ItemHeadKind::ModuleLet,
            },
            "if" | "while" | "for" | "return" | "when" | "break" | "continue" | "await" => {
                ItemHead::Refused {
                    kind: ItemHeadKind::StatementKeyword,
                }
            }
            "primitive" => ItemHead::Refused {
                kind: ItemHeadKind::PrimitiveRefused,
            },
            _ => ItemHead::None,
        }
    }

    pub(crate) fn classify_item(&mut self) -> Option<Frame> {
        let sp = self.span();
        match self.item_head() {
            ItemHead::Declaration { kind, .. } => match kind {
                // the import edge — a private import (the re-export
                // spells `export … from`); the keyword rides as the
                // item's head
                ItemHeadKind::Import => Some(Frame::Import(ImportFrame::new(Vec::new(), true))),
                // `export` — the visibility spelling: the frame
                // records the modifier and dispatches the declaration
                // (or the re-export edge) it marks
                ItemHeadKind::Export => Some(Frame::Export(ExportFrame::new())),
                ItemHeadKind::Const => Some(Frame::ModuleConst(ModuleConstFrame::new(Vec::new()))),
                ItemHeadKind::Type => Some(Frame::Alias(TypeAliasFrame::new(Vec::new()))),
                ItemHeadKind::Enum => Some(Frame::Enum(EnumFrame::new(Vec::new()))),
                ItemHeadKind::Struct => Some(Frame::Struct(TyDeclFrame::new(Vec::new()))),
                ItemHeadKind::Interface => Some(Frame::Interface(InterfaceFrame::new(Vec::new()))),
                ItemHeadKind::Fn => Some(Frame::Fn(FnFrame::new(Vec::new()))),
                ItemHeadKind::AsyncFn => {
                    self.bump();
                    Some(Frame::Fn(FnFrame::new(with_mod(
                        Vec::new(),
                        sp,
                        ModKind::Async,
                    ))))
                }
                ItemHeadKind::OfferFn => {
                    self.bump();
                    Some(Frame::Fn(FnFrame::new(with_mod(
                        Vec::new(),
                        sp,
                        ModKind::Offer,
                    ))))
                }
                ItemHeadKind::HostFn | ItemHeadKind::HostAsyncFn => {
                    Some(Frame::Surface(SurfaceFrame::new(Linkage::Host, Vec::new())))
                }
                ItemHeadKind::IntrinsicFn
                | ItemHeadKind::IntrinsicStruct
                | ItemHeadKind::IntrinsicPrimitive => Some(Frame::Surface(SurfaceFrame::new(
                    Linkage::Intrinsic,
                    Vec::new(),
                ))),
                ItemHeadKind::PublicScoped
                | ItemHeadKind::ModuleLet
                | ItemHeadKind::StatementKeyword
                | ItemHeadKind::PrimitiveRefused => unreachable!("refused head"),
            },
            ItemHead::Refused { kind } => match kind {
                // `public` is a MEMBER modifier — at an item head it is
                // refused once, naming `export` (P3). A scoped `public(..)`
                // takes the same refusal (no scope() bypass).
                ItemHeadKind::PublicScoped => {
                    self.err(
                        sp,
                        "`public` marks a struct member — a top-level declaration is exported with `export`",
                    );
                    None
                }
                // the module-constant head: `const` declares, `let` binds
                // locally (the rejected head is CONSUMED so the module
                // frame's recovery sees progress and emits no generic row)
                ItemHeadKind::ModuleLet => {
                    self.err(
                        sp,
                        "`let` is a function-local binding — a module constant is \
                         declared with `const` (`const NAME: T = value;`)",
                    );
                    None
                }
                ItemHeadKind::StatementKeyword => {
                    self.err(
                        sp,
                        "statements are not allowed at module scope — modules contain declarations only",
                    );
                    None
                }
                ItemHeadKind::PrimitiveRefused => {
                    self.err(
                        sp,
                        "a boot primitive is engine-linked — spell `intrinsic primitive <name> { .. }`",
                    );
                    self.bump();
                    None
                }
                _ => unreachable!("declaration / module-let heads"),
            },
            ItemHead::None => {
                self.err_with(sp, |p| {
                    format!("expected a declaration, found {}", p.describe_here())
                });
                None
            }
        }
    }

    /// `export` chases the one item-head table with the accumulated
    /// modifier list: the same rows dispatch the declaration it marks; a
    /// re-export edge (`{`/`*`) rides the same `ImportFrame`.
    pub(crate) fn classify_export(&mut self, mods: Vec<ModifierNode>) -> Option<Frame> {
        match self.item_head() {
            ItemHead::Declaration { kind, .. } => match kind {
                ItemHeadKind::Const => Some(Frame::ModuleConst(ModuleConstFrame::new(mods))),
                ItemHeadKind::Type => Some(Frame::Alias(TypeAliasFrame::new(mods))),
                ItemHeadKind::Enum => Some(Frame::Enum(EnumFrame::new(mods))),
                ItemHeadKind::Struct => Some(Frame::Struct(TyDeclFrame::new(mods))),
                ItemHeadKind::Interface => Some(Frame::Interface(InterfaceFrame::new(mods))),
                ItemHeadKind::AsyncFn => {
                    let sp = self.span();
                    self.bump();
                    Some(Frame::Fn(FnFrame::new(with_mod(mods, sp, ModKind::Async))))
                }
                ItemHeadKind::Fn => Some(Frame::Fn(FnFrame::new(mods))),
                ItemHeadKind::HostFn | ItemHeadKind::HostAsyncFn => {
                    Some(Frame::Surface(SurfaceFrame::new(Linkage::Host, mods)))
                }
                ItemHeadKind::IntrinsicFn
                | ItemHeadKind::IntrinsicStruct
                | ItemHeadKind::IntrinsicPrimitive => {
                    Some(Frame::Surface(SurfaceFrame::new(Linkage::Intrinsic, mods)))
                }
                // `export let` is no declaration (P7)
                ItemHeadKind::ModuleLet => {
                    self.err_here(
                        "`export let` is no declaration — a package constant is declared \
                         with `export const NAME: T = value;`",
                    );
                    self.bump();
                    None
                }
                _ => {
                    self.err_with(self.span(), |_p| {
                        format!(
                            "`export` must precede a declaration, found `{}`",
                            kind.word()
                        )
                    });
                    None
                }
            },
            ItemHead::Refused { kind } => {
                if kind == ItemHeadKind::ModuleLet {
                    self.err_here(
                        "`export let` is no declaration — a package constant is declared \
                         with `export const NAME: T = value;`",
                    );
                    self.bump();
                } else {
                    self.err_with(self.span(), |p| {
                        format!(
                            "`export` must precede a declaration, found {}",
                            p.describe_here()
                        )
                    });
                }
                None
            }
            ItemHead::None => {
                // the re-export edge: `export { A } from "x"` /
                // `export * as x from "x"` — the keyword is consumed, the
                // clause is ahead
                if matches!(self.tok(), Tok::LBrace | Tok::Star) {
                    Some(Frame::Import(ImportFrame::new(mods, false)))
                } else {
                    self.err_with(self.span(), |p| {
                        format!(
                            "`export` must precede a declaration, found {}",
                            p.describe_here()
                        )
                    });
                    None
                }
            }
        }
    }

    /// the law's voice — ONE diag at the head keyword's own span
    pub(crate) fn refuse_scope_head(&mut self, head: &str) {
        let msg = match head {
            "import" => IMPORT_SCOPE_MSG,
            "export" => EXPORT_SCOPE_MSG,
            _ => PUBLIC_STMT_MSG,
        };
        self.err(self.span(), msg);
    }

    /// The optional scope after a visibility head keyword: nothing =
    /// crosses packages, `(pkg)` = package-wide. (P4: any other scope
    /// word is refused — `export(super)`/`public(super)` do not
    /// exist.) The refusal message names the head it sat behind
    /// (`export`/`public`); the head is the caller's spelling, the
    /// verdict is one.
    pub(crate) fn scope_after_head(&mut self, head: &'static str) -> Vis {
        debug_assert!(
            head == "export" || head == "public",
            "a visibility head is `export` or `public` (got {head})"
        );
        if self.eat_punct(Tok::LParen) {
            if !self.at_kw("pkg") {
                let msg = if head == "export" {
                    "expected `pkg` in export(..)"
                } else {
                    "expected `pkg` in public(..)"
                };
                self.err_here(msg);
                self.bump();
                self.expect(Tok::RParen);
                return Vis::Self_;
            }
            self.bump();
            self.expect(Tok::RParen);
            return Vis::Pkg;
        }
        Vis::Pub
    }
}
