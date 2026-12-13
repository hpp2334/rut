//! Load-time verification: corrupted binaries never execute.
//! Structural re-checks per function: register indices vs the signature,
//! jump targets in range, call arities vs callee signatures, native/type
//! operands present. A failure is a load error naming the function.
//!
//! `mod.rs` is the entry and the shared lane calls: the signature lane in
//! `signature`, the operand helpers in `operands`, and the op-shape checks
//! by family in `shape`.

use rut_ir::id::{ScopeId, MAX_SCOPE};
use rut_ir::program::Program;
use rut_ir::types::{Block, TypeId, HOST_BOX_TID};

mod operands;
mod shape;
mod signature;

pub(crate) use operands::spelling_same;

use operands::{regs_of, tys_of};

#[cfg(test)]
mod tests;

/// The id law's bounds check: `t` names a mounted row — its scope's
/// block is carried and the local sits inside it. Per-block bounds,
/// never a flat table length: the 0-base trap class (an id densified
/// through base 0 into the boot prefix, silently reading an unrelated
/// row) dies here as a refusal. Scope [`MAX_SCOPE`] is the RESERVED
/// sentinel scope — never mounted, so the `u32::MAX` sentinels refuse
/// here too; the two sanctioned sentinel spellings (`TY_ANY` op
/// operands, `HOST_BOX_TID`) are skipped by their lanes before this
/// runs.
fn check_ty(blocks: &[Option<Block>], t: TypeId) -> Result<(), String> {
    let s = t.scope_id() as usize;
    let mounted = t.scope_id() as u32 != MAX_SCOPE
        && blocks
            .get(s)
            .and_then(|b| b.as_ref())
            .is_some_and(|b| (t.local_id() as usize) < b.rows.len());
    if mounted {
        Ok(())
    } else {
        Err(format!(
            "type id {t} (scope {}, local {}) names no mounted row",
            t.scope_id(),
            t.local_id()
        ))
    }
}

pub(crate) fn verify(prog: &Program) -> Result<(), String> {
    let blocks = &prog.types.blocks;
    // the declared-conformance pairs: both halves name real rows — the
    // type half per-block (the id law), the interface half by count
    for &(ty, iface) in &prog.type_impls {
        check_ty(blocks, ty).map_err(|m| format!("type_impls: {m}"))?;
        if iface as usize >= prog.ifaces.len() {
            return Err(format!(
                "type_impls: interface id {iface} out of range ({} rows)",
                prog.ifaces.len()
            ));
        }
    }
    // the vtable and disposal keys: every (scope, local) row the tables
    // spell names a mounted type row — a dispatch into a hole is a
    // refusal at load, never a silent miss at run
    for (s, rows) in prog.vtables.iter().enumerate() {
        for l in 0..rows.len() {
            check_ty(blocks, TypeId::pack(s as ScopeId, l as u32))
                .map_err(|m| format!("vtables: {m}"))?;
        }
    }
    for (s, rows) in prog.disposal_impls.iter().enumerate() {
        for l in 0..rows.len() {
            check_ty(blocks, TypeId::pack(s as ScopeId, l as u32))
                .map_err(|m| format!("disposal_impls: {m}"))?;
        }
    }
    for (fi, f) in prog.funcs.iter().enumerate() {
        let ctx = |m: String| format!("function {} (#{fi}): {m}", prog.func_name(f));
        // the signature's type ids must be in the table — the op loop checks
        // only its own operands, and `Interp::new`'s ref-register scan indexes
        // the table with every one of these
        // the signature check runs for EVERY function — a host thunk's and a
        // stub's ids included — before the no-code skip
        signature::check(blocks, f).map_err(ctx)?;
        // bodyless host functions have no code to verify; a BODYLESS
        // mirror stub (empty code, no params — every compiled body ends
        // in its implicit Ret) that lost the ledger claim was
        // redirected at link, and one nothing claimed is refused at
        // its call site (the Call arm below — never executed)
        if f.host_id.is_some() || (f.code.is_empty() && f.params.is_empty()) {
            continue;
        }
        let nregs = f.regs.len();
        for (pc, op) in f.code.iter().enumerate() {
            let bad = |m: String| ctx(format!("op @{pc}: {m}"));
            // every register operand must be in range
            for r in regs_of(op, f) {
                if r as usize >= nregs {
                    return Err(bad(format!("register r{r} out of range ({nregs} regs)")));
                }
            }
            // pooled operand spans must be in range
            if let Some((off, argc)) = op.argv_span() {
                if off as usize + argc as usize > f.argv.len() {
                    return Err(bad(format!(
                        "argv span {off}+{argc} out of range ({} entries)",
                        f.argv.len()
                    )));
                }
            }
            if let Some((off, count)) = op.label_span() {
                if off as usize + count as usize > f.labels.len() {
                    return Err(bad(format!(
                        "label span {off}+{count} out of range ({} entries)",
                        f.labels.len()
                    )));
                }
            }
            // type operands must be in the table — the untyped sentinel
            // is the one sanctioned spelling (the ops' `TY_ANY`), the
            // reserved sentinel scope refuses for everything else
            for t in tys_of(op) {
                if t != HOST_BOX_TID {
                    check_ty(blocks, t).map_err(&bad)?;
                }
            }
            shape::check(prog, f, op).map_err(bad)?;
        }
        match f.code.last() {
            Some(rut_ir::ops::Op::Ret { .. }) => {}
            _ => return Err(ctx("function must end in Ret".into())),
        }
    }
    Ok(())
}
