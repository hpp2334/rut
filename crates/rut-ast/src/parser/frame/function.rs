//! The free-function frame — `fn Name<..>(params) -> T { body }` and
//! the bodiless signature lane (`fn f(..);` is the legal spelling in
//! every file).

use super::block::BlockFrame;
use super::params::ParamsFrame;
use super::type_::TypeFrame;
use super::{Boundary, Depth, Done, FenceKind, Frame, Inbox, RecoverReq, Step};
use crate::lexer::token::Tok;
use crate::parser::head::item_lo;
use crate::parser::{with_doc, Name, Parser};
use crate::{DocData, FnNode, ModifierNode, ParamRef, TyRef};

// ---- free functions ----

pub(crate) struct FnFrame {
    /// the item's first-token lo — the span law starts the decl there
    /// (the leading modifier when one is spelled, `function` otherwise)
    lo: u32,
    /// the spelled modifiers, in source order — the node's `vis()`/
    /// `is_async()`/`entry()` derive from them
    modifiers: Vec<ModifierNode>,
    stage: FnSStage,
    /// the head's name — `None` until `step` reads it
    name: Option<Name>,
    generics: Vec<Name>,
    pending: Option<Name>,
    bounds: Vec<(Name, TyRef)>,
    params: Option<Vec<ParamRef>>,
    ret: Option<TyRef>,
    /// the resume slot (the resume-slot law) — written only by `deliver`
    inbox: Inbox,
}

#[derive(Clone, Copy)]
enum FnSStage {
    GenBound,
    Params,
    Ret,
    Body,
}

impl FnFrame {
    pub(crate) fn new(modifiers: Vec<ModifierNode>) -> Self {
        FnFrame {
            lo: 0,
            modifiers,
            stage: FnSStage::Params,
            name: None,
            generics: Vec::new(),
            pending: None,
            bounds: Vec::new(),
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
                self.lo = item_lo(&self.modifiers, p.span().lo);
                p.bump(); // fn — the lo already covers a leading modifier
                let Some(name) = p.expect_ident("a function name") else {
                    return self.recover_item(p);
                };
                self.name = Some(name);
                if matches!(p.tok(), Tok::Lt) {
                    let (gens, pending) = p.generic_params(true, "function");
                    self.generics = gens;
                    if let Some(n) = pending {
                        self.pending = Some(n);
                        self.stage = FnSStage::GenBound;
                        return Step::Push(Frame::Type(TypeFrame::new_bound(p)));
                    }
                }
                Step::Push(Frame::Params(ParamsFrame::new()))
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
                    (FnSStage::GenBound, Done::Ty(t, _)) => {
                        let g = self.pending.take().expect("bound without a parameter");
                        self.bounds.push((g, t));
                        let pending = p.generic_params_more(true, "function", &mut self.generics);
                        if let Some(n) = pending {
                            self.pending = Some(n);
                            return Step::Push(Frame::Type(TypeFrame::new_bound(p)));
                        }
                        self.stage = FnSStage::Params;
                        Step::Push(Frame::Params(ParamsFrame::new()))
                    }
                    (FnSStage::GenBound, Done::Failed) => self.recover_item(p),
                    (FnSStage::Params, Done::Members(ps, _)) => {
                        self.params = Some(ps);
                        self.after_params(p)
                    }
                    (FnSStage::Params, Done::Failed) => self.recover_item(p),
                    (FnSStage::Ret, Done::Ty(t, _)) => {
                        self.ret = Some(t);
                        self.body(p)
                    }
                    // the incomplete rung: the return type is being typed —
                    // the fn survives with the ABSENT ret (a normal absent
                    // slot); the body stage decides the rest
                    (FnSStage::Ret, Done::Failed) => self.body(p),
                    (FnSStage::Body, Done::Block(body, _)) => {
                        let closed = p.get(body).closed;
                        let f = with_doc!(
                            p,
                            FnNode {
                                span: p.span_from(self.lo),
                                modifiers: std::mem::take(&mut self.modifiers),
                                name: self
                                    .name
                                    .expect("the step read the name before the node allocates"),
                                generics: std::mem::take(&mut self.generics),
                                params: self.params.take().expect("function without params"),
                                ret: self.ret.take(),
                                bounds: std::mem::take(&mut self.bounds),
                                body: Some(body),
                                closed,
                                doc: DocData::default(),
                            }
                        );
                        Step::Pop(Done::Item(p.alloc(f), Depth::ZERO))
                    }
                    (FnSStage::Body, Done::Failed) if matches!(p.tok(), Tok::Eof) => {
                        // the incomplete rung at EOF: the body is being typed —
                        // the synthesized bodiless fn (the `fn f(..);`
                        // precedent) keeps a real item at the cursor
                        self.pop(p)
                    }
                    (FnSStage::Body, Done::Failed) => Step::Pop(Done::Failed),
                    _ => unreachable!("function frame receives params, types, or a body"),
                }
            }
        }
    }

    fn after_params(&mut self, p: &mut Parser) -> Step {
        if p.eat_punct(Tok::Arrow) {
            self.stage = FnSStage::Ret;
            return Step::Push(Frame::Type(TypeFrame::new(p)));
        }
        self.body(p)
    }

    /// The fn body. A bodiless signature (`fn f(..);`) is the legal
    /// spelling in every file — the checker gates the bodyless *plain*
    /// fn (it is builtin's compiler-lowered intrinsic surface and the
    /// host rows' shape). A braced body rides the block frame.
    fn body(&mut self, p: &mut Parser) -> Step {
        if matches!(p.tok(), Tok::Semi) {
            p.bump();
            return self.pop(p);
        }
        self.stage = FnSStage::Body;
        Step::Push(Frame::Block(BlockFrame::lax(p, self.lo)))
    }

    /// The bodiless pop (a `fn f(..);` signature and the EOF rung):
    /// the fn node carries NO body (`fn f(..);` is the whole signature).
    fn pop(&mut self, p: &mut Parser) -> Step {
        let f = with_doc!(
            p,
            FnNode {
                span: p.span_from(self.lo),
                modifiers: std::mem::take(&mut self.modifiers),
                name: self
                    .name
                    .expect("the step read the name before the node allocates"),
                generics: std::mem::take(&mut self.generics),
                params: self.params.take().expect("function without params"),
                ret: self.ret.take(),
                bounds: std::mem::take(&mut self.bounds),
                body: None,
                closed: true,
                doc: DocData::default(),
            }
        );
        Step::Pop(Done::Item(p.alloc(f), Depth::ZERO))
    }

    fn recover_item(&mut self, p: &mut Parser) -> Step {
        Step::Recover(RecoverReq {
            kind: FenceKind::Item,
            region_lo: self.lo,
            offender: p.span(),
            boundary: Boundary::NextBoundary,
        })
    }
}
