//! The method frame — struct/interface/intrinsic members: generics
//! with optional bounds, params, optional return, and the body lane
//! the member's mode selects (with-body / bodiless-refused).

use super::block::BlockFrame;
use super::params::ParamsFrame;
use super::type_::TypeFrame;
use super::{Boundary, Depth, Done, FenceKind, Frame, Inbox, RecoverReq, Step};
use crate::lexer::token::Tok;
use crate::parser::{with_doc, Name, Parser};
use crate::{BlockNode, DocData, Handle, MethodDeclNode, ModifierNode, ParamRef, TyRef};

// ---- methods ----

pub(crate) struct MethodFrame {
    /// the member's first-token lo — the span law starts the decl there
    /// (the leading modifier when one is spelled, `function` otherwise)
    lo: u32,
    /// the spelled modifiers, in source order
    modifiers: Vec<ModifierNode>,
    with_body: bool,
    allow_bounds: bool,
    stage: MeStage,
    /// the head's name — `None` until `step` reads it
    name: Option<Name>,
    generics: Vec<Name>,
    pending: Option<Name>,
    bounds: Vec<(Name, TyRef)>,
    params: Option<Vec<ParamRef>>,
    ret: Option<TyRef>,
    /// `Some(msg)` when a braced body is refused with this message —
    /// the intrinsic member lane (`intrinsic struct`); `new` leaves it
    /// `None`
    body_refusal: Option<&'static str>,
    /// the resume slot (the resume-slot law) — written only by `deliver`
    inbox: Inbox,
}

#[derive(Clone, Copy)]
enum MeStage {
    GenBound,
    Params,
    Ret,
    Body,
}

impl MethodFrame {
    pub(crate) fn new(
        modifiers: Vec<ModifierNode>,
        member_lo: u32,
        with_body: bool,
        allow_bounds: bool,
    ) -> Self {
        MethodFrame {
            lo: member_lo,
            modifiers,
            with_body,
            allow_bounds,
            stage: MeStage::Params,
            name: None,
            generics: Vec::new(),
            pending: None,
            bounds: Vec::new(),
            params: None,
            ret: None,
            body_refusal: None,
            inbox: Inbox::EMPTY,
        }
    }

    /// the intrinsic member lane — bodiless by law; a `{` body is
    /// diagnosed and swallowed (the member survives, the body does not)
    pub(crate) fn intrinsic(modifiers: Vec<ModifierNode>, member_lo: u32) -> Self {
        let mut f = MethodFrame::new(modifiers, member_lo, false, true);
        f.body_refusal = Some("an intrinsic member is engine-implemented — no body");
        f
    }

    /// the interface member lane — signatures only, never a default
    /// body; a `{` body is diagnosed and swallowed (the member survives
    /// bodiless, the interface continues to its `}`)
    pub(crate) fn interface(modifiers: Vec<ModifierNode>, member_lo: u32) -> Self {
        let mut f = MethodFrame::new(modifiers, member_lo, false, true);
        f.body_refusal =
            Some("interfaces declare method signatures — no body/default implementations");
        f
    }

    /// The driver's one write into this frame (`Frame::deliver`).
    pub(super) fn deliver(&mut self, d: Done) {
        self.inbox.deliver(d)
    }

    pub(crate) fn step(&mut self, p: &mut Parser) -> Step {
        match self.inbox.take() {
            None => {
                p.bump(); // fn — the span already starts at the member's first token
                let Some(name) = p.expect_ident("a method name") else {
                    return Step::Recover(RecoverReq {
                        kind: FenceKind::Item,
                        region_lo: self.lo,
                        offender: p.span(),
                        boundary: Boundary::BalancedBrace,
                    });
                };
                self.name = Some(name);
                if matches!(p.tok(), Tok::Lt) {
                    let (gens, pending) = p.generic_params(self.allow_bounds, "method");
                    self.generics = gens;
                    if let Some(n) = pending {
                        self.pending = Some(n);
                        self.stage = MeStage::GenBound;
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
                    (MeStage::GenBound, Done::Ty(t, _)) => {
                        let g = self.pending.take().expect("bound without a parameter");
                        self.bounds.push((g, t));
                        let pending =
                            p.generic_params_more(self.allow_bounds, "method", &mut self.generics);
                        if let Some(n) = pending {
                            self.pending = Some(n);
                            return Step::Push(Frame::Type(TypeFrame::new_bound(p)));
                        }
                        self.stage = MeStage::Params;
                        Step::Push(Frame::Params(ParamsFrame::new()))
                    }
                    (MeStage::GenBound, Done::Failed) => Step::Pop(Done::Failed),
                    (MeStage::Params, Done::Members(ps, _)) => {
                        self.params = Some(ps);
                        self.after_params(p)
                    }
                    (MeStage::Params, Done::Failed) => Step::Pop(Done::Failed),
                    (MeStage::Ret, Done::Ty(t, _)) => {
                        self.ret = Some(t);
                        self.finish_sig(p)
                    }
                    // the incomplete rung: the return type is being typed —
                    // the method survives with the ABSENT ret
                    (MeStage::Ret, Done::Failed) => self.finish_sig(p),
                    (MeStage::Body, Done::Block(b, _)) => self.pop(p, Some(b)),
                    (MeStage::Body, Done::Failed) if matches!(p.tok(), Tok::Eof) => {
                        // the incomplete rung at EOF: the body is being typed —
                        // the bodiless method keeps a real member at the cursor
                        self.pop(p, None)
                    }
                    (MeStage::Body, Done::Failed) => Step::Pop(Done::Failed),
                    _ => unreachable!("method frame receives params, types, or a body"),
                }
            }
        }
    }

    fn after_params(&mut self, p: &mut Parser) -> Step {
        if p.eat_punct(Tok::Arrow) {
            self.stage = MeStage::Ret;
            return Step::Push(Frame::Type(TypeFrame::new(p)));
        }
        self.finish_sig(p)
    }

    fn finish_sig(&mut self, p: &mut Parser) -> Step {
        if self.with_body {
            self.stage = MeStage::Body;
            return Step::Push(Frame::Block(BlockFrame::lax(p, self.lo)));
        }
        if let Some(msg) = self.body_refusal {
            if matches!(p.tok(), Tok::LBrace) {
                p.err(p.span(), msg);
                // swallow the refused body's balanced `{..}` exactly —
                // a statement `;` must not strand the member's `}`
                p.swallow_body();
                return self.pop(p, None);
            }
        }
        p.expect(Tok::Semi);
        self.pop(p, None)
    }

    fn pop(&mut self, p: &mut Parser, body: Option<Handle<BlockNode>>) -> Step {
        let d = with_doc!(
            p,
            MethodDeclNode {
                span: p.span_from(self.lo),
                modifiers: std::mem::take(&mut self.modifiers),
                name: self
                    .name
                    .expect("the step read the name before the node allocates"),
                generics: std::mem::take(&mut self.generics),
                bounds: std::mem::take(&mut self.bounds),
                params: self.params.take().expect("method without params"),
                ret: self.ret.take(),
                body,
                doc: DocData::default(),
            }
        );
        Step::Pop(Done::Method(p.alloc(d), Depth::ZERO))
    }
}
