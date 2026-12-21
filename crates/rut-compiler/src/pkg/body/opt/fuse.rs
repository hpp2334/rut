//! Field-array fusion: `getf f, obj, k` feeding an `arrget`/`arrset` becomes one `arrgetf`/`arrsetf` — the field handle borrowed, not retained per element.

use super::def_use::{def_use, mark};
use super::*;

/// Field-array fusion: `getf f, obj, k; arrget d, f, i` (or `arrset`), where
/// `f` is a fresh temp read exactly once by that consumer, becomes
/// `arrgetf d, obj, k, i` / `arrsetf obj, k, i, …`. The field handle is then
/// borrowed, not retained/released per element — `record.field[i]` costs one
/// op per element, not a field read plus an RC pair.
pub(super) fn fuse_once(
    code: Vec<Op>,
    spans: Vec<(u32, u32, u32)>,
    pools: &mut Pools,
    types: &rut_ir::types::TypeTable,
    regs: &[rut_ir::types::TypeId],
) -> (Vec<Op>, Vec<(u32, u32, u32)>, bool) {
    let n = code.len();
    if n < 2 {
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
    let mut replace: HashMap<usize, Op> = HashMap::new();
    for pc in 0..n - 1 {
        if is_target[pc] || is_target[pc + 1] {
            continue;
        }
        let Op::GetF {
            dst: f,
            obj,
            field,
            repr,
        } = code[pc]
        else {
            continue;
        };
        if !repr.is_ref() {
            continue;
        }
        if writes.get(&f).is_none_or(|w| w.len() != 1 || w[0] != pc) {
            continue;
        }
        if reads.get(&f).is_none_or(|r| r.len() != 1 || r[0] != pc + 1) {
            continue;
        }
        // the fused field-array op's shape is a positive
        // `TyKind::Array` field on a record cell (`TyKind::Struct` |
        // `TyKind::AsyncFrame` — a frame's array local restored after
        // an await rides the same fusion). An optional unwrap
        // (`?[T]`'s `GetF` on the opt box) is NOT a record field —
        // fusing it would emit a field-array op over a non-record
        // register, a shape the compiler never emits.
        let field_is_array = match regs.get(obj as usize).map(|&t| types.kind(t)) {
            Some(rut_ir::types::TyKind::Struct { fields })
            | Some(rut_ir::types::TyKind::AsyncFrame { fields, .. }) => fields
                .get(field as usize)
                .is_some_and(|f| matches!(types.kind(f.ty), rut_ir::types::TyKind::Array { .. })),
            _ => false,
        };
        if !field_is_array {
            continue;
        }
        let fused = match &code[pc + 1] {
            Op::ArrGet {
                dst,
                arr,
                idx,
                repr: er,
            } if *arr == f => Some(Op::ArrGetF {
                dst: *dst,
                obj,
                field,
                idx: *idx,
                repr: *er,
            }),
            Op::ArrSet {
                arr,
                idx,
                val,
                repr: er,
            } if *arr == f => Some(Op::ArrSetF {
                obj,
                field,
                idx: *idx,
                val: *val,
                repr: *er,
            }),
            _ => None,
        };
        if let Some(op) = fused {
            removed[pc] = true;
            replace.insert(pc + 1, op);
        }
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
        kept[pc] = true;
        new_code.push(replace.remove(&pc).unwrap_or_else(|| op.clone()));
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
