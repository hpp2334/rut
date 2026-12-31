//! Emitted-copy placement: insert `RuntimeIntrinsic` typed nodes into a
//! body copy before wasm codegen. Fuel ticks sit at every typed function
//! entry and loop body entry; async bodies also get self-cancellation
//! checks at their return boundaries.

use crate::vocab::types::TY_NIL;

use crate::keyed::TypeKey;
use crate::session::files::ModuleFileSpan;
use crate::typed::{IrNode, IrNodeData, Kind, RuntimeIntrinsic, TypedIr};

/// Place the intrinsic nodes into one emitted body copy (and its nested
/// lambda/async child copies). `async_body` marks an async child body,
/// the one transformed into a poll function.
pub(crate) fn place_runtime_intrinsics(ir: &mut TypedIr, async_body: bool) {
    let original = ir.nodes.len();
    for node in ir.nodes.iter_mut() {
        let mut kind = std::mem::replace(&mut node.kind, Kind::ErrorExpr);
        match &mut kind {
            Kind::Lambda { child } => place_runtime_intrinsics(&mut child.ir, false),
            Kind::AsyncBlock { child } => place_runtime_intrinsics(&mut child.ir, true),
            _ => {}
        }
        node.kind = kind;
    }
    for i in 0..original {
        if !matches!(
            ir.nodes[i].kind,
            Kind::While { .. } | Kind::ForOf { .. } | Kind::ForC { .. }
        ) {
            continue;
        }
        let mut kind = std::mem::replace(&mut ir.nodes[i].kind, Kind::ErrorExpr);
        let body = match &kind {
            Kind::While { body, .. } | Kind::ForOf { body, .. } | Kind::ForC { body, .. } => *body,
            _ => unreachable!(),
        };
        let new_body = place_loop_body_tick(ir, body);
        match &mut kind {
            Kind::While { body, .. } | Kind::ForOf { body, .. } | Kind::ForC { body, .. } => {
                *body = new_body;
            }
            _ => unreachable!(),
        }
        ir.nodes[i].kind = kind;
    }
    if async_body {
        for i in 0..original {
            if !matches!(ir.nodes[i].kind, Kind::Block { .. }) {
                continue;
            }
            let mut kind = std::mem::replace(&mut ir.nodes[i].kind, Kind::ErrorExpr);
            if let Kind::Block { stmts, .. } = &mut kind {
                let mut out = Vec::with_capacity(stmts.len());
                for s in stmts.iter().copied() {
                    if matches!(ir.nodes[s.0 as usize].kind, Kind::Return { .. }) {
                        let sp = ir.spans[s.0 as usize];
                        let pos = ir.pos[s.0 as usize];
                        out.push(push_intrinsic(ir, RuntimeIntrinsic::CancelCheck, sp, pos));
                    }
                    out.push(s);
                }
                *stmts = out;
            }
            ir.nodes[i].kind = kind;
        }
        let root = ir.body;
        let sp = ir.spans[root.0 as usize];
        let pos = ir.pos[root.0 as usize];
        let cancel = push_intrinsic(ir, RuntimeIntrinsic::CancelCheck, sp, pos);
        ir.body = append_root_statement(ir, root, cancel);
    }
    let root = ir.body;
    let sp = ir.spans[root.0 as usize];
    let pos = ir.pos[root.0 as usize];
    let tick = push_intrinsic(ir, RuntimeIntrinsic::FuelTick { cost: 1 }, sp, pos);
    ir.body = prepend_root_statement(ir, root, tick);
}

fn push_intrinsic(
    ir: &mut TypedIr,
    intrinsic: RuntimeIntrinsic,
    span: ModuleFileSpan,
    pos: (u32, u32),
) -> IrNode {
    let node = IrNode(ir.nodes.len() as u32);
    ir.nodes.push(IrNodeData {
        kind: Kind::RuntimeIntrinsic { intrinsic },
        ty: TypeKey::Fixed(TY_NIL),
        expected: None,
    });
    ir.spans.push(span);
    ir.pos.push(pos);
    node
}

fn place_loop_body_tick(ir: &mut TypedIr, body: IrNode) -> IrNode {
    let sp = ir.spans[body.0 as usize];
    let pos = ir.pos[body.0 as usize];
    let tick = push_intrinsic(ir, RuntimeIntrinsic::FuelTick { cost: 1 }, sp, pos);
    if let Kind::Block { stmts, .. } = &mut ir.nodes[body.0 as usize].kind {
        stmts.insert(0, tick);
        return body;
    }
    let wrapped = IrNode(ir.nodes.len() as u32);
    ir.nodes.push(IrNodeData {
        kind: Kind::Block {
            value: false,
            stmts: vec![tick, body],
            tail: None,
            tail_if: None,
        },
        ty: TypeKey::Fixed(TY_NIL),
        expected: None,
    });
    ir.spans.push(sp);
    ir.pos.push(pos);
    wrapped
}

fn append_root_statement(ir: &mut TypedIr, root: IrNode, stmt: IrNode) -> IrNode {
    let sp = ir.spans[root.0 as usize];
    let pos = ir.pos[root.0 as usize];
    if let Kind::Block { stmts, .. } = &mut ir.nodes[root.0 as usize].kind {
        stmts.push(stmt);
        return root;
    }
    let ty = ir.nodes[root.0 as usize].ty.clone();
    let wrapped = IrNode(ir.nodes.len() as u32);
    ir.nodes.push(IrNodeData {
        kind: Kind::Block {
            value: true,
            stmts: vec![stmt],
            tail: Some(root),
            tail_if: None,
        },
        ty,
        expected: None,
    });
    ir.spans.push(sp);
    ir.pos.push(pos);
    wrapped
}

fn prepend_root_statement(ir: &mut TypedIr, root: IrNode, stmt: IrNode) -> IrNode {
    let sp = ir.spans[root.0 as usize];
    let pos = ir.pos[root.0 as usize];
    if let Kind::Block { stmts, .. } = &mut ir.nodes[root.0 as usize].kind {
        stmts.insert(0, stmt);
        return root;
    }
    let ty = ir.nodes[root.0 as usize].ty.clone();
    let wrapped = IrNode(ir.nodes.len() as u32);
    ir.nodes.push(IrNodeData {
        kind: Kind::Block {
            value: true,
            stmts: vec![stmt],
            tail: Some(root),
            tail_if: None,
        },
        ty,
        expected: None,
    });
    ir.spans.push(sp);
    ir.pos.push(pos);
    wrapped
}
