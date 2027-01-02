//! The linkage spellings — `host` rows, `intrinsic` rows, and the
//! `intrinsic primitive` dispatch: one frame per spelling, ONE NODE
//! PER KIND (the linkage rides the modifier chain).

use super::params::ParamsFrame;
use super::primitive::PrimitiveFrame;
use super::type_::TypeFrame;
use super::type_body::{BodyMode, TypeBodyFrame};
use super::{Boundary, Depth, Done, FenceKind, Frame, Inbox, RecoverReq, Step};
use crate::lexer::span::Span;
use crate::lexer::token::Tok;
use crate::parser::head::item_lo;
use crate::parser::{with_doc, Name, Parser};
use crate::{DocData, FnNode, Linkage, ModKind, ModifierNode, ParamRef, StructNode, TyRef};

// ---- the linkage spellings (host rows, intrinsic rows, primitives) ----

pub(crate) struct SurfaceFrame {
    /// the dispatch linkage (the modifier chain's derived view stays
    /// the node's truth — the frame needs it before the members parse)
    linkage: Linkage,
    /// the spelled modifiers, in source order — the node's `vis()`/
    /// `linkage()`/`is_async()` derive from them
    modifiers: Vec<ModifierNode>,
    lo: u32,
    stage: SuStage,
    /// the head's name — `None` until the head step reads it
    name: Option<Name>,
    generics: Vec<Name>,
    params: Option<Vec<ParamRef>>,
    ret: Option<TyRef>,
    /// the resume slot (the resume-slot law) — written only by `deliver`
    inbox: Inbox,
}

#[derive(Clone, Copy)]
enum SuStage {
    Params,
    Ret,
    Members,
    /// an intrinsic `primitive` body — the child is the `PrimitiveNode`
    Primitive,
}

impl SurfaceFrame {
    pub(crate) fn new(linkage: Linkage, modifiers: Vec<ModifierNode>) -> Self {
        SurfaceFrame {
            linkage,
            modifiers,
            lo: 0,
            stage: SuStage::Params,
            name: None,
            generics: Vec::new(),
            params: None,
            ret: None,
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
                let sp = p.span();
                // the linkage keyword — `host` / `intrinsic` — is the item's
                // own leading modifier; the bare and `pub <linkage>` keywords
                // are still ahead and land here. Diagnostics aimed at the
                // keyword keep its own span.
                if p.at_kw("host") {
                    self.modifiers.push(ModifierNode {
                        span: sp,
                        kind: ModKind::Host,
                    });
                    p.bump();
                } else if p.at_kw("intrinsic") {
                    self.modifiers.push(ModifierNode {
                        span: sp,
                        kind: ModKind::Intrinsic,
                    });
                    p.bump();
                }
                self.lo = item_lo(&self.modifiers, sp.lo);
                match self.linkage {
                    Linkage::Host => self.host_step(p),
                    Linkage::Intrinsic => self.intrinsic_step(p),
                    // the frame exists only for a spelled linkage
                    Linkage::Plain => {
                        unreachable!("the surface frame dispatches a spelled linkage")
                    }
                }
            }
            Some(d) => {
                let d = match d {
                    Done::Fenced(f) => p.item_fenced(f),
                    other => other,
                };
                if let Done::Item(e, dep) = d {
                    return Step::Pop(Done::Item(e, dep));
                }
                match (self.stage, d) {
                    (SuStage::Params, Done::Members(ps, _)) => {
                        self.params = Some(ps);
                        if p.eat_punct(Tok::Arrow) {
                            self.stage = SuStage::Ret;
                            return Step::Push(Frame::Type(TypeFrame::new(p)));
                        }
                        self.finish_host_sig(p)
                    }
                    (SuStage::Params, Done::Failed) => self.recover(p, Boundary::BalancedBrace),
                    (SuStage::Ret, Done::Ty(t, _)) => {
                        self.ret = Some(t);
                        self.finish_host_sig(p)
                    }
                    (SuStage::Ret, Done::Failed) => self.recover(p, Boundary::BalancedBrace),
                    // the intrinsic struct's body arrives as (fields, methods)
                    (SuStage::Members, Done::Body(fields, methods, body_span, closed, _)) => {
                        // ONE NODE PER KIND: the `intrinsic struct` row is a
                        // `StructNode` — the linkage rides the modifier chain;
                        // it carries bodiless methods only (the body frame
                        // refuses the fields, the fence holes ride along)
                        let node = with_doc!(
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
                                requires: Vec::new(),
                                impls: Vec::new(),
                                fields,
                                methods,
                                doc: DocData::default(),
                            }
                        );
                        Step::Pop(Done::Item(p.alloc(node), Depth::ZERO))
                    }
                    (SuStage::Members, Done::Failed) => self.recover(p, Boundary::NextBoundary),
                    // the intrinsic primitive's body frame answers the whole
                    // item — pass it through (the span already covers
                    // `intrinsic`)
                    (SuStage::Primitive, Done::Item(i, dep)) => Step::Pop(Done::Item(i, dep)),
                    (SuStage::Primitive, Done::Failed) => self.recover(p, Boundary::NextBoundary),
                    (_, d) => unreachable!("surface frame received the wrong child: {d:?}"),
                }
            }
        }
    }

    fn recover(&mut self, p: &mut Parser, boundary: Boundary) -> Step {
        Step::Recover(RecoverReq {
            kind: FenceKind::Item,
            region_lo: self.lo,
            offender: p.span(),
            boundary,
        })
    }

    /// The `intrinsic` spellings: a bodiless `function`, a fieldless
    /// `struct` (bodiless members only), and a `primitive` (the one
    /// spelling of a boot primitive).
    fn intrinsic_step(&mut self, p: &mut Parser) -> Step {
        if p.at_kw("function") {
            p.bump();
            let Some(name) = p.expect_ident("a function name") else {
                return self.recover(p, Boundary::BalancedBrace);
            };
            self.name = Some(name);
            // a generic `intrinsic function` parses: the launcher rows
            // are generic intrinsics (`completer<T>`) — the collector
            // gates the linkage to the engine package, and the lowering
            // table intercepts every call
            if matches!(p.tok(), Tok::Lt) {
                let (gens, pending) = p.generic_params(false, "intrinsic function");
                self.generics = gens;
                debug_assert!(pending.is_none(), "rejected bounds never suspend");
            }
            self.stage = SuStage::Params;
            Step::Push(Frame::Params(ParamsFrame::new()))
        } else if p.at_kw("struct") {
            p.bump();
            let Some(name) = p.expect_ident("a struct name") else {
                return self.recover(p, Boundary::BalancedBrace);
            };
            self.name = Some(name);
            if matches!(p.tok(), Tok::Lt) {
                let (gens, pending) = p.generic_params(false, "intrinsic struct");
                self.generics = gens;
                debug_assert!(pending.is_none(), "rejected bounds never suspend");
            }
            self.stage = SuStage::Members;
            Step::Push(Frame::TypeBody(TypeBodyFrame::new(
                BodyMode::IntrinsicStruct,
            )))
        } else if p.at_kw("primitive") {
            // the boot vocabulary is ambient by kind — no visibility and
            // no modifier may ride the `primitive` item
            if self
                .modifiers
                .iter()
                .any(|m| !matches!(m.kind, ModKind::Intrinsic))
            {
                p.err(
                    Span::new(self.lo, p.span().hi),
                    "an intrinsic primitive is ambient by kind — it takes no visibility or modifiers",
                );
            }
            self.stage = SuStage::Primitive;
            Step::Push(Frame::Primitive(PrimitiveFrame::new(self.lo)))
        } else {
            p.err_with(p.span(), |p| {
                format!(
                    "expected `function`, `struct`, or `primitive` after `intrinsic`, found {}",
                    p.describe_here()
                )
            });
            self.recover(p, Boundary::BalancedBrace)
        }
    }

    fn host_step(&mut self, p: &mut Parser) -> Step {
        if p.at_kw("async") {
            let sp = p.span();
            p.bump();
            self.modifiers.push(ModifierNode {
                span: sp,
                kind: ModKind::Async,
            });
            if p.at_kw("function") {
                self.host_fn_tail(p)
            } else {
                p.err_with(p.span(), |p| {
                    format!(
                        "expected `function` after `host async`, found {}",
                        p.describe_here()
                    )
                });
                self.recover(p, Boundary::BalancedBrace)
            }
        } else if p.at_kw("function") {
            self.host_fn_tail(p)
        } else {
            p.err_with(p.span(), |p| {
                format!(
                    "expected `function` after `host`, found {}",
                    p.describe_here()
                )
            });
            self.recover(p, Boundary::BalancedBrace)
        }
    }

    /// The `function` spelling after `host` (with or without the `async`
    /// marker): the name, then the params. A host row MAY declare type
    /// parameters (the `__builtin_*`-adjacent host-row type-param law:
    /// the values stay concrete, the type parameters are the
    /// compiler's own lane — each crosses as its linked id, prepended
    /// to the argv).
    fn host_fn_tail(&mut self, p: &mut Parser) -> Step {
        p.bump();
        let Some(name) = p.expect_ident("a function name") else {
            return self.recover(p, Boundary::BalancedBrace);
        };
        self.name = Some(name);
        if matches!(p.tok(), Tok::Lt) {
            let (gens, pending) = p.generic_params(false, "host function");
            self.generics = gens;
            debug_assert!(pending.is_none(), "rejected bounds never suspend");
        }
        self.stage = SuStage::Params;
        Step::Push(Frame::Params(ParamsFrame::new()))
    }

    /// The host-signature terminator: a host row is bodiless, so a
    /// `{` body is one row at the brace and swallowed balanced; else
    /// the ordinary `;` signature.
    fn finish_host_sig(&mut self, p: &mut Parser) -> Step {
        if matches!(p.tok(), Tok::LBrace) {
            p.err(
                p.span(),
                "a host function is a bodiless declaration — delete its body, or declare an ordinary `function` with a body",
            );
            p.swallow_body();
        } else {
            p.expect(Tok::Semi);
        }
        self.pop_fn(p)
    }

    fn pop_fn(&mut self, p: &mut Parser) -> Step {
        // ONE NODE PER KIND: the crossing signature (`host fn`) is an
        // `FnNode` — linkage rides the modifier chain, the body stays
        // `None` (the row's body the embedder binds)
        let node = with_doc!(
            p,
            FnNode {
                span: p.span_from(self.lo),
                modifiers: std::mem::take(&mut self.modifiers),
                name: self
                    .name
                    .expect("the step read the name before the node allocates"),
                generics: std::mem::take(&mut self.generics),
                bounds: Vec::new(),
                params: self.params.take().expect("surface fn without params"),
                ret: self.ret.take(),
                body: None,
                closed: true,
                doc: DocData::default(),
            }
        );
        Step::Pop(Done::Item(p.alloc(node), Depth::ZERO))
    }
}
