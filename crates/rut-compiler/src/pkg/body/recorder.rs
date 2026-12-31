//! The Recorder capsule: the walk's second output — the typed IR of
//! the body being compiled (arena nodes, binding rows, spans, marks),
//! plus the walk's typecheck control state (loop depth and
//! definite-return verdict).

use super::*;
use crate::keyed::{BindingId, CallTarget, TypeKey};
use crate::session::files::ModuleFileSpan;
use crate::typed::*;

struct MarkFrame {
    children: Vec<IrNode>,
    call_facts: CallFacts,
    call_target: Option<CallTarget>,
    path: Option<PathPlan>,
    pre_args: usize,
    init_fields: Vec<(u32, crate::typed::FieldInitIr)>,
    patterns: Vec<PatternPlan>,
    assign_accum: Option<bool>,
    for_bindings: Vec<(BindingId, TypeKey)>,
    for_destructure: Option<bool>,
    for_map: Option<bool>,
    lambda_child: Option<ChildIr>,
    async_child: Option<ChildIr>,
}

impl MarkFrame {
    fn new() -> MarkFrame {
        MarkFrame {
            children: Vec::new(),
            call_facts: CallFacts::default(),
            call_target: None,
            path: None,
            pre_args: 0,
            init_fields: Vec::new(),
            patterns: Vec::new(),
            assign_accum: None,
            for_bindings: Vec::new(),
            for_destructure: None,
            for_map: None,
            lambda_child: None,
            async_child: None,
        }
    }
}

/// The Recorder capsule (private state, doors only).
pub(crate) struct Recorder {
    nodes: Vec<IrNodeData>,
    spans: Vec<ModuleFileSpan>,
    bindings: Vec<BindingInfo>,
    marks: Vec<MarkFrame>,
    params: Vec<ParamBinding>,
    /// typecheck loop nesting (break/continue legality)
    loop_depth: u32,
    /// typecheck definite-return verdict (missing-return diagnostics)
    terminated: bool,
}

impl Recorder {
    pub(crate) fn new() -> Recorder {
        Recorder {
            nodes: Vec::new(),
            spans: Vec::new(),
            bindings: Vec::new(),
            marks: Vec::new(),
            params: Vec::new(),
            loop_depth: 0,
            terminated: false,
        }
    }

    pub(crate) fn mark(&mut self) -> Mark {
        self.marks.push(MarkFrame::new());
        Mark((self.marks.len() - 1) as u32)
    }

    fn assert_top(&self, m: Mark) {
        assert_eq!(
            m.0 as usize,
            self.marks.len().saturating_sub(1),
            "recorder mark does not name the active frame"
        );
    }

    pub(crate) fn peek_children(&self, m: Mark) -> Vec<IrNode> {
        self.assert_top(m);
        self.marks[m.0 as usize].children.clone()
    }

    pub(crate) fn abort(&mut self, m: Mark) {
        self.assert_top(m);
        self.marks.pop();
    }

    pub(crate) fn node(&mut self, kind: Kind, ty: TypeKey, m: Mark, at: ModuleFileSpan) -> IrNode {
        self.assert_top(m);
        self.marks.pop();
        let node = IrNode(self.nodes.len() as u32);
        self.nodes.push(IrNodeData {
            kind,
            ty,
            expected: None,
        });
        self.spans.push(at);
        if let Some(parent) = self.marks.last_mut() {
            parent.children.push(node);
        }
        node
    }

    pub(crate) fn note_param(&mut self, binding: BindingId, ty: TypeKey) {
        self.params.push(ParamBinding { binding, ty });
    }

    pub(crate) fn take_params_ref(&self) -> Vec<ParamBinding> {
        self.params.clone()
    }

    pub(crate) fn bind(&mut self, binding: BindingId, name: crate::vocab::Name, ty: TypeKey) {
        if !self.bindings.iter().any(|b| b.binding == binding) {
            self.bindings.push(BindingInfo { binding, name, ty });
        }
    }

    /// Enter/leave a typecheck loop body.
    pub(crate) fn push_loop(&mut self) {
        self.loop_depth += 1;
    }

    pub(crate) fn pop_loop(&mut self) {
        self.loop_depth -= 1;
    }

    pub(crate) fn in_loop(&self) -> bool {
        self.loop_depth > 0
    }

    /// The walk's definite-return verdict after the node just checked.
    pub(crate) fn terminated(&self) -> bool {
        self.terminated
    }

    pub(crate) fn set_terminated(&mut self, verdict: bool) {
        self.terminated = verdict;
    }

    pub(crate) fn or_terminated(&mut self, saved: bool) {
        self.terminated |= saved;
    }

    pub(crate) fn node_ty(&self, at: IrNode) -> TypeKey {
        self.nodes[at.0 as usize].ty.clone()
    }

    pub(crate) fn node_kind(&self, at: IrNode) -> &Kind {
        &self.nodes[at.0 as usize].kind
    }

    pub(crate) fn last_child(&self) -> Option<IrNode> {
        self.marks.last().and_then(|f| f.children.last().copied())
    }

    pub(crate) fn last_node(&self) -> Option<IrNode> {
        (!self.nodes.is_empty()).then(|| IrNode((self.nodes.len() - 1) as u32))
    }

    pub(crate) fn set_expected(&mut self, from: usize, expected: Option<TypeKey>) {
        if self.nodes.len() > from {
            let idx = self.nodes.len() - 1;
            self.nodes[idx].expected = expected;
        }
    }

    pub(crate) fn finish(
        self,
        params: Vec<ParamBinding>,
        ret: TypeKey,
        body: IrNode,
        owner: &crate::pkg::scope::PkgScope<'_>,
    ) -> TypedIr {
        let files = owner.files();
        let pos = self
            .spans
            .iter()
            .map(|at| {
                if at.is_none() {
                    (0, 0)
                } else {
                    (
                        files.line_of(*at) + 1,
                        at.value.lo - files.line_start_of(*at) + 1,
                    )
                }
            })
            .collect();
        TypedIr {
            params,
            bindings: self.bindings,
            ret,
            nodes: self.nodes,
            body,
            spans: self.spans,
            pos,
        }
    }

    pub(crate) fn nodes_len(&self) -> usize {
        self.nodes.len()
    }

    fn frame_mut(&mut self) -> &mut MarkFrame {
        self.marks.last_mut().expect("a recorder mark is active")
    }

    pub(crate) fn note_type_args(&mut self, type_args: Vec<TypeKey>) {
        self.frame_mut().call_facts.type_args = type_args;
    }
    pub(crate) fn note_folded_bool(&mut self, bits: bool) {
        self.frame_mut().call_facts.folded_bool = Some(bits);
    }
    pub(crate) fn take_facts(&mut self) -> CallFacts {
        self.marks
            .last_mut()
            .map(|f| std::mem::take(&mut f.call_facts))
            .unwrap_or_default()
    }
    pub(crate) fn first_child(&self) -> Option<IrNode> {
        self.marks.last().and_then(|f| f.children.first().copied())
    }
    pub(crate) fn note_target(&mut self, t: CallTarget) {
        self.frame_mut().call_target = Some(t);
    }
    pub(crate) fn take_target(&mut self) -> Option<CallTarget> {
        self.marks.last_mut().and_then(|f| f.call_target.take())
    }
    pub(crate) fn note_pre_args(&mut self, n: usize) {
        self.frame_mut().pre_args = n;
    }
    pub(crate) fn take_pre_args(&mut self) -> usize {
        self.marks
            .last_mut()
            .map(|f| std::mem::take(&mut f.pre_args))
            .unwrap_or(0)
    }
    pub(crate) fn note_path(&mut self, plan: PathPlan) {
        self.frame_mut().path = Some(plan);
    }
    pub(crate) fn take_path(&mut self) -> Option<PathPlan> {
        self.marks.last_mut().and_then(|f| f.path.take())
    }
    pub(crate) fn note_pattern(&mut self, plan: PatternPlan) {
        self.frame_mut().patterns.push(plan);
    }
    pub(crate) fn patterns_len(&self) -> usize {
        self.marks.last().map(|f| f.patterns.len()).unwrap_or(0)
    }
    pub(crate) fn take_patterns(&mut self, from: usize) -> Vec<PatternPlan> {
        self.marks
            .last_mut()
            .map(|f| f.patterns.drain(from..).collect())
            .unwrap_or_default()
    }
    pub(crate) fn note_init_field(&mut self, idx: u32, init: crate::typed::FieldInitIr) {
        self.frame_mut().init_fields.push((idx, init));
    }
    pub(crate) fn take_init_fields(&mut self) -> Vec<(u32, crate::typed::FieldInitIr)> {
        self.marks
            .last_mut()
            .map(|f| std::mem::take(&mut f.init_fields))
            .unwrap_or_default()
    }
    pub(crate) fn note_assign_accum(&mut self, b: bool) {
        self.frame_mut().assign_accum = Some(b);
    }
    pub(crate) fn take_assign_accum(&mut self) -> Option<bool> {
        self.marks.last_mut().and_then(|f| f.assign_accum.take())
    }
    pub(crate) fn note_for_bindings(
        &mut self,
        b: Vec<(BindingId, TypeKey)>,
        destructure: bool,
        map: bool,
    ) {
        let f = self.frame_mut();
        f.for_bindings = b;
        f.for_destructure = Some(destructure);
        f.for_map = Some(map);
    }
    #[allow(clippy::type_complexity)] // the loop header's three facts ride one answer
    pub(crate) fn take_for_bindings(&mut self) -> Option<(Vec<(BindingId, TypeKey)>, bool, bool)> {
        let f = self.marks.last_mut()?;
        if f.for_destructure.is_some() {
            Some((
                std::mem::take(&mut f.for_bindings),
                f.for_destructure.take().unwrap_or(false),
                f.for_map.take().unwrap_or(false),
            ))
        } else {
            None
        }
    }
    pub(crate) fn note_lambda_child(&mut self, child: ChildIr) {
        self.frame_mut().lambda_child = Some(child);
    }
    pub(crate) fn take_lambda_child(&mut self) -> Option<ChildIr> {
        self.marks.last_mut().and_then(|f| f.lambda_child.take())
    }
    pub(crate) fn note_async_child(&mut self, child: ChildIr) {
        self.frame_mut().async_child = Some(child);
    }
    pub(crate) fn take_async_child(&mut self) -> Option<ChildIr> {
        self.marks.last_mut().and_then(|f| f.async_child.take())
    }
}

impl<'a, 'b> FnCompiler<'a, 'b> {
    pub(crate) fn compile_assign(
        &mut self,
        node: ExprRef,
        op: Option<rut_ast::BinOp>,
        target: ExprRef,
        value: ExprRef,
        sp: ModuleFileSpan,
    ) -> TcResult<()> {
        let m = self.recorder.mark();
        let saved_value = value;
        if let Err(e) = self.compile_assign_inner(node, op, target, value, sp) {
            self.recorder.abort(m);
            return Err(e);
        }
        let ch = self.recorder.peek_children(m);
        let accum = self.recorder.take_assign_accum();
        let (assign_target, value_node, acc_parts) =
            self.assign_plan(target, ch, saved_value, accum);
        let kind = crate::typed::Kind::Assign {
            op: op.map(super::ops::bin_kind),
            target: assign_target,
            value: value_node,
            acc_parts,
        };
        let key = self.compile.types.key_of(TY_NIL);
        self.recorder.node(kind, key, m, sp);
        Ok(())
    }

    fn assign_plan(
        &self,
        target: ExprRef,
        ch: Vec<crate::typed::IrNode>,
        value_ast: ExprRef,
        accum: Option<bool>,
    ) -> (
        crate::typed::AssignTarget,
        Option<crate::typed::IrNode>,
        Option<Vec<crate::typed::FStrPart>>,
    ) {
        use crate::typed::{AssignTarget, FStrPart, SliceKindIr};
        let look_local = |name: &rut_ast::Name| -> Option<crate::typed::LocalRef> {
            self.fn_scope.lookup(name.ident).map(|(lr, _)| lr)
        };
        if let ExprRef::Path(ph) = target {
            let segs = &ph.get(self.ast()).segs;
            if segs.len() == 1 {
                if let Some(local) = look_local(&segs[0].name) {
                    let ty = self
                        .fn_scope
                        .lookup(segs[0].name.ident)
                        .map(|(_, l)| self.compile.types.key_of(l.ty()))
                        .unwrap_or_else(|| self.compile.types.key_of(TY_NIL));
                    if accum == Some(true) {
                        if let ExprRef::FStr(fsh) = value_ast {
                            let parts = fsh.get(self.ast()).parts.clone();
                            let mut ci = 0usize;
                            let mut out = Vec::new();
                            for p in parts.iter().skip(1) {
                                match p {
                                    FPartAst::Lit(s) => out.push(FStrPart::Lit(s.clone().into())),
                                    FPartAst::Interpolation(ih) => {
                                        if matches!(
                                            &ih.get(self.ast()).target,
                                            InterpolationRef::Error(_)
                                        ) {
                                            continue;
                                        }
                                        let n = ch.get(ci).copied().unwrap_or(ch[0]);
                                        ci += 1;
                                        out.push(FStrPart::Interpolation(n));
                                    }
                                }
                            }
                            return (
                                AssignTarget::Local {
                                    local,
                                    ty,
                                    accumulate_fstr: true,
                                },
                                None,
                                Some(out),
                            );
                        }
                    }
                    return (
                        AssignTarget::Local {
                            local,
                            ty,
                            accumulate_fstr: false,
                        },
                        ch.first().copied(),
                        None,
                    );
                }
            } else if segs.len() >= 2 {
                if let Some((local, mut cur_ty)) = self
                    .fn_scope
                    .lookup(segs[0].name.ident)
                    .map(|(lr, l)| (lr, l.ty()))
                {
                    let mut hops = Vec::new();
                    let mut ok = true;
                    let mut placeholder = self.placeholder_head(cur_ty);
                    for seg in &segs[1..segs.len() - 1] {
                        if placeholder {
                            break;
                        }
                        let TyKind::Struct { fields } =
                            self.compile.types.table().kind(cur_ty).clone()
                        else {
                            ok = false;
                            break;
                        };
                        let Some(fidx) = fields.iter().position(|f| f.name.id == seg.name.ident)
                        else {
                            ok = false;
                            break;
                        };
                        let fty = fields[fidx].ty;
                        hops.push(crate::typed::FieldHop {
                            index: fidx as u32,
                            ty: self.compile.types.key_of(fty),
                        });
                        cur_ty = fty;
                        if self.placeholder_head(cur_ty) {
                            placeholder = true;
                        }
                    }
                    if ok && !placeholder {
                        let last_seg = segs.last().unwrap();
                        if let TyKind::Struct { fields } =
                            self.compile.types.table().kind(cur_ty).clone()
                        {
                            if let Some(fidx) =
                                fields.iter().position(|f| f.name.id == last_seg.name.ident)
                            {
                                let fty = fields[fidx].ty;
                                return (
                                    AssignTarget::Chain {
                                        head: local,
                                        hops,
                                        last: crate::typed::FieldHop {
                                            index: fidx as u32,
                                            ty: self.compile.types.key_of(fty),
                                        },
                                    },
                                    ch.first().copied(),
                                    None,
                                );
                            }
                        }
                    }
                    return (AssignTarget::Defer, ch.first().copied(), None);
                }
            }
        } else if let ExprRef::Field(fh) = target {
            let recv = ch[0];
            let recv_key = self.recorder.node_ty(recv);
            let recv_ty = self.compile.types.lookup_key(&recv_key).unwrap_or(TY_ERR);
            let name = fh.get(self.ast()).name.ident;
            if self.placeholder_head(recv_ty) {
                return (AssignTarget::Defer, ch.get(1).copied(), None);
            }
            if let TyKind::Struct { fields } = self.compile.types.table().kind(recv_ty).clone() {
                if let Some(fidx) = fields.iter().position(|f| f.name.id == name) {
                    let fty = fields[fidx].ty;
                    return (
                        AssignTarget::Field {
                            recv,
                            index: fidx as u32,
                            ty: self.compile.types.key_of(fty),
                        },
                        ch.get(1).copied(),
                        None,
                    );
                }
            }
            return (AssignTarget::Defer, ch.get(1).copied(), None);
        } else if let ExprRef::Index(_) = target {
            let recv = ch[0];
            let idx_node = ch.get(1).copied().unwrap_or(ch[0]);
            let recv_key = self.recorder.node_ty(recv);
            let recv_ty = self.compile.types.lookup_key(&recv_key).unwrap_or(TY_ERR);
            let value_node = ch.get(2).copied();
            if self.placeholder_head(recv_ty) {
                return (AssignTarget::Defer, value_node, None);
            }
            match self.compile.types.table().kind(recv_ty).clone() {
                TyKind::Map { key, val } => {
                    return (
                        AssignTarget::IndexMap {
                            recv,
                            idx: idx_node,
                            key: self.compile.types.key_of(key),
                            val: self.compile.types.key_of(val),
                        },
                        value_node,
                        None,
                    );
                }
                TyKind::Array { elem } => {
                    return (
                        AssignTarget::IndexSeq {
                            recv,
                            idx: idx_node,
                            elem: self.compile.types.key_of(elem),
                            source: SliceKindIr::Array,
                        },
                        value_node,
                        None,
                    );
                }
                TyKind::Str => {
                    return (
                        AssignTarget::IndexSeq {
                            recv,
                            idx: idx_node,
                            elem: self.compile.types.key_of(TY_STR),
                            source: SliceKindIr::Str,
                        },
                        value_node,
                        None,
                    );
                }
                TyKind::Bytes => {
                    return (
                        AssignTarget::IndexSeq {
                            recv,
                            idx: idx_node,
                            elem: self.compile.types.key_of(TY_U8),
                            source: SliceKindIr::Bytes,
                        },
                        value_node,
                        None,
                    );
                }
                _ => {}
            }
            return (AssignTarget::Defer, value_node, None);
        }
        (AssignTarget::Defer, ch.first().copied(), None)
    }
}
