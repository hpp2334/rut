//! The `struct` frame — generics and `requires` bounds, the optional
//! `implement` clause, then the body; a `(` head is refused (one shape
//! grammar).

use super::type_::TypeFrame;
use super::type_body::{BodyMode, TypeBodyFrame};
use super::{Boundary, Depth, Done, FenceKind, Frame, Inbox, RecoverReq, Step};
use crate::lexer::token::Tok;
use crate::parser::head::item_lo;
use crate::parser::{with_doc, Name, Parser};
use crate::{DocData, ModifierNode, StructNode, TyRef};

// ---- struct ----

pub(crate) struct TyDeclFrame {
    modifiers: Vec<ModifierNode>,
    lo: u32,
    stage: TdStage,
    /// the head's name — `None` until `step` reads it
    name: Option<Name>,
    generics: Vec<Name>,
    /// the struct's admission bounds, in `requires` order
    requires: Vec<(Name, TyRef)>,
    /// the generic whose `requires` bound is being parsed (GenBound stage)
    pending: Option<Name>,
    /// the head's declared interfaces, in `implement` clause order
    impls: Vec<TyRef>,
    /// the resume slot (the resume-slot law) — written only by `deliver`
    inbox: Inbox,
}

#[derive(Clone, Copy)]
enum TdStage {
    GenBound,
    /// the `implement` clause's type paths — one per comma
    ImplTy,
    Body,
}

impl TyDeclFrame {
    pub(crate) fn new(modifiers: Vec<ModifierNode>) -> Self {
        TyDeclFrame {
            modifiers,
            lo: 0,
            stage: TdStage::Body,
            name: None,
            generics: Vec::new(),
            requires: Vec::new(),
            pending: None,
            impls: Vec::new(),
            inbox: Inbox::EMPTY,
        }
    }

    /// The driver's one write into this frame (`Frame::deliver`).
    pub(super) fn deliver(&mut self, d: Done) {
        self.inbox.deliver(d)
    }

    pub(crate) fn step(&mut self, p: &mut Parser) -> Step {
        match self.inbox.take() {
            None => {
                self.lo = item_lo(&self.modifiers, p.span().lo);
                p.bump(); // struct
                let Some(name) = p.expect_ident("a struct name") else {
                    return self.recover_item(p);
                };
                self.name = Some(name);
                if matches!(p.tok(), Tok::Lt) {
                    let (gens, pending) = p.generic_params(true, "struct");
                    self.generics = gens;
                    if let Some(n) = pending {
                        self.pending = Some(n);
                        self.stage = TdStage::GenBound;
                        return Step::Push(Frame::Type(TypeFrame::new_bound(p)));
                    }
                }
                self.after_head(p)
            }
            Some(d) => {
                let d = match d {
                    Done::Fenced(f) => p.item_fenced(f),
                    other => other,
                };
                match (self.stage, d) {
                    (_, Done::Item(e, dep)) => Step::Pop(Done::Item(e, dep)),
                    (TdStage::GenBound, Done::Ty(t, _)) => {
                        let g = self.pending.take().expect("bound without a parameter");
                        self.requires.push((g, t));
                        let pending = p.generic_params_more(true, "struct", &mut self.generics);
                        if let Some(n) = pending {
                            self.pending = Some(n);
                            return Step::Push(Frame::Type(TypeFrame::new_bound(p)));
                        }
                        self.after_head(p)
                    }
                    // a broken `requires` bound: the child already diagnosed it.
                    // Drop the rejected bound run, then keep parsing the head so
                    // the declaration (and every following item) survives.
                    (TdStage::GenBound, Done::Failed) => {
                        self.pending = None;
                        while !matches!(
                            p.tok(),
                            Tok::Comma
                                | Tok::Gt
                                | Tok::Shr
                                | Tok::LParen
                                | Tok::LBrace
                                | Tok::Semi
                                | Tok::Eof
                        ) {
                            p.bump();
                        }
                        let owner = "struct";
                        if matches!(p.tok(), Tok::Comma | Tok::Gt | Tok::Shr) {
                            let pending = p.generic_params_more(true, owner, &mut self.generics);
                            if let Some(n) = pending {
                                self.pending = Some(n);
                                self.stage = TdStage::GenBound;
                                return Step::Push(Frame::Type(TypeFrame::new_bound(p)));
                            }
                        }
                        self.after_head(p)
                    }
                    (TdStage::ImplTy, Done::Ty(t, _)) => {
                        self.impls.push(t);
                        if p.eat_punct(Tok::Comma) {
                            return Step::Push(Frame::Type(TypeFrame::new(p)));
                        }
                        self.push_body()
                    }
                    // the target is a parse error the child already diagnosed —
                    // drop the offending run up to the clause's terminator so the
                    // parsed list, the body, and the following items survive
                    (TdStage::ImplTy, Done::Failed) => {
                        while !matches!(p.tok(), Tok::LBrace | Tok::Semi | Tok::Eof | Tok::RBrace)
                            && !p.at_decl_head()
                        {
                            p.bump();
                        }
                        // a malformed bodiless head followed by another item: fail
                        // THIS item and let the module frame resync at the next
                        // declaration (D's body must not become C's body)
                        if p.at_decl_head() {
                            return self.recover_item(p);
                        }
                        self.push_body()
                    }
                    (TdStage::Body, Done::Body(fields, methods, body_span, closed, _)) => {
                        let item = p.alloc(with_doc!(
                            p,
                            StructNode {
                                span: p.span_from(self.lo),
                                body_span,
                                closed,
                                modifiers: std::mem::take(&mut self.modifiers),
                                name: self
                                    .name
                                    .expect("the step read the name before the node allocates"),
                                generics: std::mem::take(&mut self.generics),
                                requires: std::mem::take(&mut self.requires),
                                impls: std::mem::take(&mut self.impls),
                                fields,
                                methods,
                                doc: DocData::default(),
                            }
                        ));
                        Step::Pop(Done::Item(item, Depth::ZERO))
                    }
                    (TdStage::Body, Done::Failed) => self.recover_item(p),
                    _ => unreachable!("type declarations receive a body"),
                }
            }
        }
    }

    fn recover_item(&mut self, p: &mut Parser) -> Step {
        Step::Recover(RecoverReq {
            kind: FenceKind::Item,
            region_lo: self.lo,
            offender: p.span(),
            boundary: Boundary::NextBoundary,
        })
    }

    /// After the generic/`requires` head: the optional `implement` clause
    /// and the body — a `(` is refused (one shape grammar).
    fn after_head(&mut self, p: &mut Parser) -> Step {
        if matches!(p.tok(), Tok::LParen) {
            p.err_here(
                "a struct declares its fields in a braced body — `struct Name { field: Ty }` (the call form `Name(..)` is a `[constructor]` member)",
            );
            return self.recover_item(p);
        }
        self.after_impl(p)
    }

    /// The head's optional `implement I1, I2` clause — first type, then one
    /// per comma; the terminator (`{` / `;`) follows the last type.
    fn after_impl(&mut self, p: &mut Parser) -> Step {
        if p.at_kw("implement") {
            p.bump(); // implement
            if !matches!(p.tok(), Tok::Ident) || p.at_decl_head() {
                p.err_here("expected an interface name after `implement`");
                // drop the offending run without crossing a following
                // item's head, so a bodiless malformed head leaves the
                // next item to the top-level frame
                while !matches!(p.tok(), Tok::LBrace | Tok::Semi | Tok::Eof | Tok::RBrace)
                    && !p.at_decl_head()
                {
                    p.bump();
                }
                if p.at_decl_head() {
                    return self.recover_item(p);
                }
                return self.push_body();
            }
            self.stage = TdStage::ImplTy;
            return Step::Push(Frame::Type(TypeFrame::new(p)));
        }
        self.push_body()
    }

    fn push_body(&mut self) -> Step {
        self.stage = TdStage::Body;
        Step::Push(Frame::TypeBody(TypeBodyFrame::new(BodyMode::Struct)))
    }
}
