//! Capture discovery over a typed IR tree (the backend's one capture
//! list; parent closure creation and child hidden parameters read the
//! same ordered list).

use crate::typed::{
    AssignTarget, CallIr, FStrPart, IrNode, Kind, LocalRef, PathPlan, RecvIr, TypedIr,
};

pub(crate) fn captures(ir: &TypedIr) -> Vec<LocalRef> {
    let mut out = Vec::new();
    let mut scan = Scan { out: &mut out };
    walk(ir, ir.body, 0, &mut scan);
    out
}

struct Scan<'a> {
    out: &'a mut Vec<LocalRef>,
}

impl Scan<'_> {
    fn local(&mut self, lr: LocalRef, depth: u32) {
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

fn walk(ir: &TypedIr, node: IrNode, depth: u32, scan: &mut Scan<'_>) {
    let kind = &ir.node(node).kind;
    match kind {
        Kind::Block {
            stmts,
            tail,
            tail_if,
            ..
        } => {
            for s in stmts {
                walk(ir, *s, depth, scan);
            }
            if let Some(t) = tail {
                walk(ir, *t, depth, scan);
            }
            if let Some(t) = tail_if {
                walk(ir, *t, depth, scan);
            }
        }
        Kind::Lit { .. }
        | Kind::Typeid { .. }
        | Kind::Break
        | Kind::Continue
        | Kind::ErrorExpr
        | Kind::ErrorStmt
        | Kind::RuntimeIntrinsic { .. } => {}
        Kind::Path { plan } | Kind::SelfExpr { plan, .. } => walk_plan(plan, depth, scan),
        Kind::Call { call } | Kind::Method { call, .. } => walk_call(ir, call, depth, scan),
        Kind::Field { recv, .. } => walk(ir, *recv, depth, scan),
        Kind::Index { recv, idx, .. } => {
            walk(ir, *recv, depth, scan);
            walk(ir, *idx, depth, scan);
        }
        Kind::Assert { operand, .. }
        | Kind::Unary { operand, .. }
        | Kind::Cast { operand, .. }
        | Kind::Await { operand, .. } => walk(ir, *operand, depth, scan),
        Kind::Binary { lhs, rhs, .. } => {
            walk(ir, *lhs, depth, scan);
            walk(ir, *rhs, depth, scan);
        }
        Kind::Assign { target, value, .. } => {
            match target {
                AssignTarget::Local { local, .. } => {
                    scan.local(*local, depth);
                }
                AssignTarget::Chain { head, .. } => {
                    scan.local(*head, depth);
                }
                AssignTarget::Field { recv, .. } => walk(ir, *recv, depth, scan),
                AssignTarget::IndexMap { recv, idx, .. }
                | AssignTarget::IndexSeq { recv, idx, .. } => {
                    walk(ir, *recv, depth, scan);
                    walk(ir, *idx, depth, scan);
                }
                AssignTarget::Defer => {}
            }
            if let Some(v) = value {
                walk(ir, *v, depth, scan);
            }
        }
        Kind::Lambda { child } | Kind::AsyncBlock { child } => {
            walk(&child.ir, child.ir.body, depth + 1, scan);
        }
        Kind::FStr { parts } => {
            for p in parts {
                if let FStrPart::Hole(n) = p {
                    walk(ir, *n, depth, scan);
                }
            }
        }
        Kind::Record {
            fields, entries, ..
        } => {
            let mut explicit: Vec<(u32, IrNode)> = fields
                .iter()
                .filter_map(|f| f.value.map(|n| (n.0, n)))
                .collect();
            explicit.sort_by_key(|(idx, _)| *idx);
            for (_, n) in explicit {
                walk(ir, n, depth, scan);
            }
            for e in entries {
                walk(ir, e.key, depth, scan);
                walk(ir, e.val, depth, scan);
            }
        }
        Kind::Tuple { elems } | Kind::ArrayLit { elems, .. } => {
            for e in elems {
                walk(ir, *e, depth, scan);
            }
        }
        Kind::ArrayRepeat { value, count, .. } => {
            walk(ir, *value, depth, scan);
            walk(ir, *count, depth, scan);
        }
        Kind::WhenExpr { scrut, arms, .. } | Kind::When { scrut, arms, .. } => {
            walk(ir, *scrut, depth, scan);
            for a in arms {
                walk(ir, a.body, depth, scan);
            }
        }
        Kind::IfExpr { cond, rest, .. } | Kind::IfStmt { cond, rest, .. } => {
            walk(ir, *cond, depth, scan);
            for n in rest {
                walk(ir, *n, depth, scan);
            }
        }
        Kind::Let { init, .. } => walk(ir, *init, depth, scan),
        Kind::While { cond, body, .. } => {
            walk(ir, *cond, depth, scan);
            walk(ir, *body, depth, scan);
        }
        Kind::ForOf { iter, body, .. } => {
            walk(ir, *iter, depth, scan);
            walk(ir, *body, depth, scan);
        }
        Kind::ForC {
            init,
            cond,
            update,
            body,
            ..
        } => {
            walk(ir, *init, depth, scan);
            walk(ir, *cond, depth, scan);
            walk(ir, *update, depth, scan);
            walk(ir, *body, depth, scan);
        }
        Kind::Return { value } => {
            if let Some(v) = value {
                walk(ir, *v, depth, scan);
            }
        }
        Kind::ExprStmt { expr } => walk(ir, *expr, depth, scan),
    }
}

fn walk_plan(plan: &PathPlan, depth: u32, scan: &mut Scan<'_>) {
    match plan {
        PathPlan::Local(lr) => scan.local(*lr, depth),
        PathPlan::FieldChain { head, .. } => scan.local(*head, depth),
        _ => {}
    }
}

fn walk_call(ir: &TypedIr, call: &CallIr, depth: u32, scan: &mut Scan<'_>) {
    if let Some(recv) = &call.recv {
        match recv {
            RecvIr::Local(lr) => scan.local(*lr, depth),
            RecvIr::Expr(n) => walk(ir, *n, depth, scan),
        }
    }
    if let crate::keyed::CallTarget::FnValue { callee, .. } = &call.target {
        walk(ir, *callee, depth, scan);
    }
    for n in &call.pre_args {
        walk(ir, *n, depth, scan);
    }
    for n in &call.args {
        walk(ir, *n, depth, scan);
    }
}
