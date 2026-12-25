//! LIR peephole — follow-through (the planned `regalloc.rs`
//! neighbourhood): remove the copy flood the tree-walking emitter leaves
//! behind. Today every variable read materialises into a fresh register
//! with `mov`, so straight-line code is full of single-use copies.
//!
//! This pass removes a non-ref `mov dst, src` when:
//!   * `dst` is read exactly once in the whole function,
//!   * that read is after the `mov`, in the same straight-line run
//!     (no control transfer or jump target in between),
//!   * neither `src` nor `dst` is written before the read,
//!   * neither the `mov` nor the read is a jump target.
//!
//! It rewrites the read to `src` and deletes the `mov`, then remaps all
//! labels and spans so the code stays consistent. Ref moves (`movref`)
//! are left alone — their retain/release is not yet provably removable.

use super::Pools;
use rut_ir::ops::*;
use std::collections::HashMap;

/// A pass-step's outcome: the reworked code plus its span/pos maps and
/// whether anything changed.
pub(super) type StepOut = (Vec<Op>, Vec<(u32, u32, u32)>, Vec<(u32, u32)>, bool);

/// Run the peephole to a fixed point on one function.
pub(crate) fn run(
    mut code: Vec<Op>,
    mut spans: Vec<(u32, u32, u32)>,
    mut pools: Pools,
    types: &rut_ir::types::TypeTable,
    regs: &[rut_ir::types::TypeId],
) -> (Vec<Op>, Vec<(u32, u32, u32)>, Pools) {
    // a handful of rounds catches chains (a copy feeding a copy)
    for _ in 0..6 {
        let (c, s, changed) = one_round(code, spans, &mut pools);
        code = c;
        spans = s;
        let (c, s, changed2) = forward_once(code, spans, &mut pools);
        code = c;
        spans = s;
        let (c, s, changed3) = fuse_once(code, spans, &mut pools, types, regs);
        code = c;
        spans = s;
        let (c, s, _p, changed4) = opt_prim_once(code, spans, Vec::new(), &mut pools);
        code = c;
        spans = s;
        if !changed && !changed2 && !changed3 && !changed4 {
            break;
        }
    }
    (code, spans, pools)
}
use super::copy_fwd::forward_once;
use super::def_use::{def_use, mark, replace_reads};
use super::fuse::fuse_once;
use super::prim::opt_prim_once;

fn one_round(
    code: Vec<Op>,
    spans: Vec<(u32, u32, u32)>,
    pools: &mut Pools,
) -> (Vec<Op>, Vec<(u32, u32, u32)>, bool) {
    let n = code.len();
    if n == 0 {
        return (code, spans, false);
    }

    // per-register reads and writes (pc lists, ascending)
    let mut reads: HashMap<u16, Vec<usize>> = HashMap::new();
    let mut writes: HashMap<u16, Vec<usize>> = HashMap::new();
    for (pc, op) in code.iter().enumerate() {
        let (d, u) = def_use(op, &pools.argv);
        for r in d {
            writes.entry(r).or_default().push(pc);
        }
        for r in u {
            reads.entry(r).or_default().push(pc);
        }
    }

    // jump targets must not be moved onto or off
    let mut is_target = vec![false; n + 1];
    for op in &code {
        match op {
            Op::Jmp { target } => mark(&mut is_target, *target, n),
            Op::Br { then_t, else_t, .. } => {
                mark(&mut is_target, *then_t, n);
                mark(&mut is_target, *else_t, n);
            }
            Op::BrTable {
                table_off,
                count,
                default,
                ..
            } => {
                let arms =
                    &pools.labels[*table_off as usize..*table_off as usize + *count as usize];
                for t in arms {
                    mark(&mut is_target, *t, n);
                }
                mark(&mut is_target, *default, n);
            }
            _ => {}
        }
    }

    let mut removed = vec![false; n];
    let mut replace_at: HashMap<usize, Vec<(u16, u16)>> = HashMap::new();

    for pc in 0..n {
        let Op::Mov { dst, src } = &code[pc] else {
            continue;
        };
        let (dst, src) = (*dst, *src);
        if dst == src {
            continue;
        }
        let Some(rd) = reads.get(&dst) else { continue };
        if rd.len() != 1 {
            continue;
        }
        let use_pc = rd[0];
        if use_pc <= pc || is_target.get(use_pc).copied().unwrap_or(false) {
            continue;
        }
        // don't chain copies: rewriting another `mov`'s source would change
        // that op's own removal analysis below
        if matches!(
            &code[use_pc],
            Op::Mov { src, .. } | Op::MovRef { src, .. } if *src == dst
        ) {
            continue;
        }
        // straight-line only: no branch/ret/loophead and no jump target
        // anywhere after the `mov` up to the read. The `mov` itself may be a
        // jump target: deleting it collapses every branch to it onto the next
        // kept op, and the read has already been rewritten to `src`.
        let mut safe = true;
        for k in (pc + 1)..=use_pc {
            if is_target[k]
                || matches!(
                    code[k],
                    Op::Jmp { .. }
                        | Op::Br { .. }
                        | Op::BrTable { .. }
                        | Op::Ret { .. }
                        | Op::LoopHead
                )
            {
                safe = false;
                break;
            }
        }
        if !safe {
            continue;
        }
        // src must not be clobbered before the read; dst must not be
        // written before the read (so the read really sees the copy)
        if writes
            .get(&src)
            .is_some_and(|ws| ws.iter().any(|&w| w > pc && w < use_pc))
        {
            continue;
        }
        if writes
            .get(&dst)
            .is_some_and(|ws| ws.iter().any(|&w| w > pc && w <= use_pc))
        {
            continue;
        }
        removed[pc] = true;
        replace_at.entry(use_pc).or_default().push((dst, src));
    }

    if !removed.iter().any(|&b| b) {
        return (code, spans, false);
    }

    // compact + rewrite the single read at each import site
    let mut kept = vec![false; n];
    let mut new_code = Vec::with_capacity(n);
    for (pc, op) in code.iter().enumerate() {
        if removed[pc] {
            continue;
        }
        let mut op = op.clone();
        if let Some(pairs) = replace_at.get(&pc) {
            for &(from, to) in pairs {
                replace_reads(&mut op, pools, from, to);
            }
        }
        kept[pc] = true;
        new_code.push(op);
    }

    // old pc -> new pc (removed ops collapse onto the next kept op)
    let mut old_to_new = vec![0u32; n + 1];
    let mut c = 0u32;
    for pc in 0..n {
        old_to_new[pc] = c;
        if kept[pc] {
            c += 1;
        }
    }
    old_to_new[n] = c;

    for op in new_code.iter_mut() {
        match op {
            Op::Jmp { target } => *target = old_to_new[(*target as usize).min(n)],
            Op::Br { then_t, else_t, .. } => {
                *then_t = old_to_new[(*then_t as usize).min(n)];
                *else_t = old_to_new[(*else_t as usize).min(n)];
            }
            Op::BrTable {
                table_off,
                count,
                default,
                ..
            } => {
                let arms =
                    &mut pools.labels[*table_off as usize..*table_off as usize + *count as usize];
                for t in arms.iter_mut() {
                    *t = old_to_new[(*t as usize).min(n)];
                }
                *default = old_to_new[(*default as usize).min(n)];
            }
            _ => {}
        }
    }

    let mut new_spans = Vec::with_capacity(spans.len());
    for (pc, module_file, lo) in spans {
        let pc = pc as usize;
        if pc < n && kept[pc] {
            new_spans.push((old_to_new[pc], module_file, lo));
        }
    }

    (new_code, new_spans, true)
}
