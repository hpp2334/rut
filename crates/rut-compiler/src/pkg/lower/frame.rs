//! The frame stack: a binding resolves to a register or a cell; a body's
//! cell law and its ancestor captures are derived from its typed IR.

use std::collections::HashSet;

use rut_ir::types::TypeId;

use crate::keyed::CallTarget;
use crate::keyed::{BindingId, BodyKey, TypeKey};
use crate::typed::{AssignTarget, CallIr, IrNode, Kind, LocalRef, PathPlan, RecvIr, TypedIr};

#[derive(Clone, Copy, Debug)]
pub(crate) enum BindingPlace {
    Reg { reg: u16, ty: TypeId },
    Cell { reg: u16, cell: TypeId, ty: TypeId },
}

impl BindingPlace {
    pub(crate) fn reg(self) -> u16 {
        match self {
            BindingPlace::Reg { reg, .. } | BindingPlace::Cell { reg, .. } => reg,
        }
    }
    pub(crate) fn ty(self) -> TypeId {
        match self {
            BindingPlace::Reg { ty, .. } | BindingPlace::Cell { ty, .. } => ty,
        }
    }
    pub(crate) fn cell(self) -> Option<TypeId> {
        match self {
            BindingPlace::Reg { .. } => None,
            BindingPlace::Cell { cell, .. } => Some(cell),
        }
    }
}

/// The stack height before a push; `pop` unwinds to it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct FrameMark(pub(crate) u32);

/// One body's cell law (D13): the bindings its frame allocates as
/// shared-slot cells, in bind order.
#[derive(Clone, Default)]
pub(crate) struct CellLaw {
    cells: Vec<BindingId>,
}

impl CellLaw {
    pub(crate) fn contains(&self, binding: BindingId) -> bool {
        self.cells.contains(&binding)
    }
}

struct Frame {
    body: BodyKey,
    /// binding id -> its place (holes are capture-parameter binding ids,
    /// whose place lives in `captures` under the ancestor LocalRef)
    places: Vec<Option<BindingPlace>>,
    captures: Vec<(LocalRef, BindingPlace)>,
    law: CellLaw,
}

impl Frame {
    fn new(body: BodyKey, captures: Vec<(LocalRef, BindingPlace)>, law: CellLaw) -> Frame {
        Frame {
            body,
            places: Vec::new(),
            captures,
            law,
        }
    }
}

/// The frame stack: a root body's frame, with a child frame pushed for
/// each lambda / async block and popped on return.
pub(crate) struct Frames {
    frames: Vec<Frame>,
}

impl Frames {
    pub(crate) fn new() -> Frames {
        Frames { frames: Vec::new() }
    }

    pub(crate) fn push_root(&mut self, body: BodyKey, law: CellLaw) -> FrameMark {
        let mark = FrameMark(self.frames.len() as u32);
        self.frames.push(Frame::new(body, Vec::new(), law));
        mark
    }

    pub(crate) fn push_child(
        &mut self,
        body: BodyKey,
        captures: Vec<(LocalRef, BindingPlace)>,
        law: CellLaw,
    ) -> FrameMark {
        let mark = FrameMark(self.frames.len() as u32);
        self.frames.push(Frame::new(body, captures, law));
        mark
    }

    pub(crate) fn pop(&mut self, mark: FrameMark) {
        let height = mark.0 as usize;
        assert!(
            height <= self.frames.len(),
            "frame mark above the stack height"
        );
        self.frames.truncate(height);
    }

    pub(crate) fn bind(&mut self, binding: BindingId, place: BindingPlace) {
        let frame = self.frames.last_mut().expect("bind outside a frame");
        let idx = binding.0 as usize;
        if idx >= frame.places.len() {
            frame.places.resize(idx + 1, None);
        }
        frame.places[idx] = Some(place);
    }

    pub(crate) fn cell_backed(&self, binding: BindingId) -> bool {
        self.frames.last().is_some_and(|f| f.law.contains(binding))
    }

    pub(crate) fn place(&self, r: LocalRef) -> &BindingPlace {
        self.try_place(r).unwrap_or_else(|| {
            let body = self.frames.last().map(|f| &f.body);
            panic!("local {r:?} is not placed in frame {body:?}")
        })
    }

    pub(crate) fn try_place(&self, r: LocalRef) -> Option<&BindingPlace> {
        let frame = self.frames.last()?;
        if r.up == 0 {
            return frame
                .places
                .get(r.binding.0 as usize)
                .and_then(|p| p.as_ref());
        }
        frame
            .captures
            .iter()
            .find(|(lr, _)| *lr == r)
            .map(|(_, p)| p)
    }
}

/// One body's cell law (amendment decision 7) over its IR tree.
pub(crate) fn law(ir: &TypedIr, takes_self: bool) -> CellLaw {
    let receiver = takes_self
        .then(|| ir.params.first().map(|p| p.binding))
        .flatten();
    let mut scan = LawScan {
        assigned: HashSet::new(),
        captured: HashSet::new(),
        loop_special: HashSet::new(),
        loop_assigned: HashSet::new(),
    };
    walk(ir, ir.body, 0, false, &mut scan);
    let mut cells = Vec::new();
    for b in &ir.bindings {
        if Some(b.binding) == receiver {
            continue;
        }
        let regular = b.ty.is_ref()
            && scan.assigned.contains(&b.binding)
            && scan.captured.contains(&b.binding);
        let loop_cell = scan.loop_special.contains(&b.binding)
            || (scan.loop_assigned.contains(&b.binding) && b.ty.is_ref());
        if regular || loop_cell {
            cells.push(b.binding);
        }
    }
    CellLaw { cells }
}

/// A body's ancestor references (amendment decision 5): distinct
/// `LocalRef`s with `up > depth`, adjusted to the body's own frame and
/// kept in first-reference order over the whole IR tree.
pub(crate) fn captures(ir: &TypedIr) -> Vec<LocalRef> {
    let mut out = Vec::new();
    let mut scan = CaptureScan { out: &mut out };
    walk(ir, ir.body, 0, false, &mut scan);
    out
}

struct CaptureScan<'a> {
    out: &'a mut Vec<LocalRef>,
}

struct LawScan {
    assigned: HashSet<BindingId>,
    captured: HashSet<BindingId>,
    /// a non-destructured `for..of` loop variable referenced by its body
    loop_special: HashSet<BindingId>,
    /// a destructured `for..of` header's first binder referenced by its body
    loop_assigned: HashSet<BindingId>,
}

trait Visitor {
    fn local(&mut self, lr: LocalRef, depth: u32, inside: bool, assign: bool);
    fn forof(
        &mut self,
        ir: &TypedIr,
        loop_bindings: &[(BindingId, TypeKey)],
        destructure: bool,
        body: IrNode,
        depth: u32,
    ) {
        let _ = (ir, loop_bindings, destructure, body, depth);
    }
}

impl Visitor for CaptureScan<'_> {
    fn local(&mut self, lr: LocalRef, depth: u32, _inside: bool, _assign: bool) {
        if lr.up > depth {
            let r = LocalRef {
                up: lr.up - depth,
                binding: lr.binding,
            };
            if !self.out.contains(&r) {
                self.out.push(r);
            }
        }
    }
}

impl Visitor for LawScan {
    fn local(&mut self, lr: LocalRef, depth: u32, inside: bool, assign: bool) {
        if lr.up == depth {
            if assign {
                self.assigned.insert(lr.binding);
            }
            if inside {
                self.captured.insert(lr.binding);
            }
        }
    }

    fn forof(
        &mut self,
        ir: &TypedIr,
        loop_bindings: &[(BindingId, TypeKey)],
        destructure: bool,
        body: IrNode,
        depth: u32,
    ) {
        if depth == 0 {
            if let Some((binding, _)) = loop_bindings.first() {
                if mentions_binding(ir, body, depth, *binding) {
                    if destructure {
                        self.loop_assigned.insert(*binding);
                    } else {
                        self.loop_special.insert(*binding);
                    }
                }
            }
        }
    }
}

/// Does the subtree hold a reference to body-`binding` (the body at
/// absolute nesting zero)?
fn mentions_binding(ir: &TypedIr, body: IrNode, depth: u32, binding: BindingId) -> bool {
    struct Mention {
        binding: BindingId,
        found: bool,
    }
    impl Visitor for Mention {
        fn local(&mut self, lr: LocalRef, depth: u32, _inside: bool, _assign: bool) {
            if lr.up == depth && lr.binding == self.binding {
                self.found = true;
            }
        }
    }
    let mut m = Mention {
        binding,
        found: false,
    };
    walk(ir, body, depth, false, &mut m);
    m.found
}

fn walk(ir: &TypedIr, node: IrNode, depth: u32, inside: bool, v: &mut impl Visitor) {
    let kind = &ir.node(node).kind;
    match kind {
        Kind::Block {
            stmts,
            tail,
            tail_if,
            ..
        } => {
            for s in stmts {
                walk(ir, *s, depth, inside, v);
            }
            if let Some(t) = tail {
                walk(ir, *t, depth, inside, v);
            }
            if let Some(t) = tail_if {
                walk(ir, *t, depth, inside, v);
            }
        }
        Kind::Lit { .. } | Kind::Typeid { .. } | Kind::Break | Kind::Continue => {}
        Kind::Path { plan } => walk_plan(plan, depth, inside, v),
        Kind::SelfExpr { plan, .. } => walk_plan(plan, depth, inside, v),
        Kind::Call { call } => walk_call_nodes(ir, call, depth, inside, v),
        Kind::Method { call, .. } => walk_call_nodes(ir, call, depth, inside, v),
        Kind::Field { recv, .. } => walk(ir, *recv, depth, inside, v),
        Kind::Index { recv, idx, .. } => {
            walk(ir, *recv, depth, inside, v);
            walk(ir, *idx, depth, inside, v);
        }
        Kind::Assert { operand, .. }
        | Kind::Unary { operand, .. }
        | Kind::Cast { operand, .. }
        | Kind::Await { operand, .. } => walk(ir, *operand, depth, inside, v),
        Kind::Binary { lhs, rhs, .. } => {
            walk(ir, *lhs, depth, inside, v);
            walk(ir, *rhs, depth, inside, v);
        }
        Kind::Assign { target, value, .. } => {
            walk_assign_target(ir, target, depth, inside, v);
            if let Some(val) = value {
                walk(ir, *val, depth, inside, v);
            }
        }
        Kind::Lambda { child } => {
            walk(&child.ir, child.ir.body, depth + 1, true, v);
        }
        Kind::FStr { parts } => walk_fstr(ir, parts, depth, inside, v),
        Kind::Record {
            fields, entries, ..
        } => {
            let mut explicit: Vec<(u32, IrNode)> = fields
                .iter()
                .filter_map(|f| f.value.map(|n| (n.0, n)))
                .collect();
            explicit.sort_by_key(|(idx, _)| *idx);
            for (_, n) in explicit {
                walk(ir, n, depth, inside, v);
            }
            for e in entries {
                walk(ir, e.key, depth, inside, v);
                walk(ir, e.val, depth, inside, v);
            }
        }
        Kind::Tuple { elems } | Kind::ArrayLit { elems, .. } => {
            for e in elems {
                walk(ir, *e, depth, inside, v);
            }
        }
        Kind::ArrayRepeat { value, count, .. } => {
            walk(ir, *value, depth, inside, v);
            walk(ir, *count, depth, inside, v);
        }
        Kind::WhenExpr { scrut, arms, .. } | Kind::When { scrut, arms, .. } => {
            walk(ir, *scrut, depth, inside, v);
            for a in arms {
                walk(ir, a.body, depth, inside, v);
            }
        }
        Kind::IfExpr { cond, rest, .. } | Kind::IfStmt { cond, rest, .. } => {
            walk(ir, *cond, depth, inside, v);
            for n in rest {
                walk(ir, *n, depth, inside, v);
            }
        }
        Kind::AsyncBlock { child, .. } => {
            walk(&child.ir, child.ir.body, depth + 1, inside, v);
        }
        Kind::ErrorExpr | Kind::ErrorStmt => {}
        Kind::Let { init, .. } => walk(ir, *init, depth, inside, v),
        Kind::While { cond, body, .. } => {
            walk(ir, *cond, depth, inside, v);
            walk(ir, *body, depth, inside, v);
        }
        Kind::ForOf {
            iter,
            body,
            loop_bindings,
            destructure,
            ..
        } => {
            walk(ir, *iter, depth, inside, v);
            v.forof(ir, loop_bindings, *destructure, *body, depth);
            walk(ir, *body, depth, true, v);
        }
        Kind::ForC {
            init,
            cond,
            update,
            body,
            ..
        } => {
            walk(ir, *init, depth, inside, v);
            walk(ir, *cond, depth, inside, v);
            walk(ir, *update, depth, inside, v);
            walk(ir, *body, depth, inside, v);
        }
        Kind::Return { value } => {
            if let Some(n) = value {
                walk(ir, *n, depth, inside, v);
            }
        }
        Kind::ExprStmt { expr } => walk(ir, *expr, depth, inside, v),
    }
}

fn walk_plan(plan: &PathPlan, depth: u32, inside: bool, v: &mut impl Visitor) {
    match plan {
        PathPlan::Local(lr) => v.local(*lr, depth, inside, false),
        PathPlan::FieldChain { head, .. } => v.local(*head, depth, inside, false),
        _ => {}
    }
}

fn walk_fstr(
    ir: &TypedIr,
    parts: &[crate::typed::FStrPart],
    depth: u32,
    inside: bool,
    v: &mut impl Visitor,
) {
    for p in parts {
        if let crate::typed::FStrPart::Hole(n) = p {
            walk(ir, *n, depth, inside, v);
        }
    }
}

fn walk_call_nodes(ir: &TypedIr, call: &CallIr, depth: u32, inside: bool, v: &mut impl Visitor) {
    if let Some(recv) = &call.recv {
        match recv {
            RecvIr::Local(lr) => v.local(*lr, depth, inside, false),
            RecvIr::Expr(n) => walk(ir, *n, depth, inside, v),
        }
    }
    if let CallTarget::FnValue { callee, .. } = &call.target {
        walk(ir, *callee, depth, inside, v);
    }
    for n in &call.pre_args {
        walk(ir, *n, depth, inside, v);
    }
    for n in &call.args {
        walk(ir, *n, depth, inside, v);
    }
}

fn walk_assign_target(
    ir: &TypedIr,
    target: &AssignTarget,
    depth: u32,
    inside: bool,
    v: &mut impl Visitor,
) {
    match target {
        AssignTarget::Local { local, .. } => v.local(*local, depth, inside, true),
        AssignTarget::Chain { head, .. } => v.local(*head, depth, inside, false),
        AssignTarget::Field { recv, .. } => walk(ir, *recv, depth, inside, v),
        AssignTarget::IndexMap { recv, idx, .. } | AssignTarget::IndexSeq { recv, idx, .. } => {
            walk(ir, *recv, depth, inside, v);
            walk(ir, *idx, depth, inside, v);
        }
        AssignTarget::Defer => {}
    }
}
