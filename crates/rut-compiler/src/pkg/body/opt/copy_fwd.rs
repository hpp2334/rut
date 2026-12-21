//! Producer forwarding: `OP d, ...; mov y, d` where the temp is read once becomes `OP y, ...` — the assignment shape the tree-walking emitter leaves.

use super::def_use::{def_use, dst_slot, mark};
use super::*;

/// Producer forwarding: `OP d, ...; mov y, d` where `d` is defined only by
/// `OP` and read only by the `mov` becomes `OP y, ...` with the `mov`
/// deleted. This is the assignment shape the tree-walking emitter produces
/// for `x = <op>(...)` (the op writes a temp, then a copy lands it in `x`).
pub(super) fn forward_once(
    code: Vec<Op>,
    spans: Vec<(u32, u32, u32)>,
    pools: &mut Pools,
) -> (Vec<Op>, Vec<(u32, u32, u32)>, bool) {
    let n = code.len();
    if n == 0 {
        return (code, spans, false);
    }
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
    let mut retarget: HashMap<usize, u16> = HashMap::new();
    for use_pc in 0..n {
        let Op::Mov { dst: y, src: d } = &code[use_pc] else {
            continue;
        };
        let (y, d) = (*y, *d);
        if y == d || is_target[use_pc] {
            continue;
        }
        // the producer is the unique writer of `d`, and the copy is its only
        // reader (otherwise the other readers would lose the definition)
        let Some(ws) = writes.get(&d) else { continue };
        if ws.len() != 1 {
            continue;
        }
        let Some(rs) = reads.get(&d) else { continue };
        if rs.len() != 1 || rs[0] != use_pc {
            continue;
        }
        let pc = ws[0];
        if pc >= use_pc {
            continue;
        }
        // skip copy chains (handled by `one_round`); ref moves must not
        // have their dst retargeted
        if matches!(code[pc], Op::Mov { .. } | Op::MovRef { .. }) {
            continue;
        }
        // straight-line (pc, use_pc]: no jump target or control transfer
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
        // `y` must not be read or written between the producer and the copy
        if reads
            .get(&y)
            .is_some_and(|rs| rs.iter().any(|&r| r > pc && r < use_pc))
        {
            continue;
        }
        if writes
            .get(&y)
            .is_some_and(|ws| ws.iter().any(|&w| w > pc && w < use_pc))
        {
            continue;
        }
        // only one copy per producer
        if retarget.contains_key(&pc) {
            continue;
        }
        removed[use_pc] = true;
        retarget.insert(pc, y);
    }
    if !removed.iter().any(|&b| b) {
        return (code, spans, false);
    }

    let mut kept = vec![false; n];
    let mut new_code = Vec::with_capacity(n);
    for (pc, op) in code.iter().enumerate() {
        if removed[pc] {
            continue;
        }
        let mut op = op.clone();
        if let Some(&y) = retarget.get(&pc) {
            if let Some(slot) = dst_slot(&mut op) {
                *slot = y;
            }
        }
        kept[pc] = true;
        new_code.push(op);
    }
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
