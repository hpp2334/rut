//! Load-time verification: corrupted binaries never execute.
//! Structural re-checks per function: register indices vs the signature,
//! jump targets in range, call arities vs callee signatures, native/type
//! operands present. A failure is a load error naming the function.
//!
//! `mod.rs` is the entry and the shared lane calls: the signature lane in
//! `signature`, the operand helpers in `operands`, and the op-shape checks
//! by family in `shape`.

use rut_core::binary::Program;

mod operands;
mod shape;
mod signature;

pub(crate) use operands::spelling_same;

use operands::{regs_of, tys_of};

#[cfg(test)]
mod tests;

pub(crate) fn verify(prog: &Program) -> Result<(), String> {
    let ntypes = prog.types.types.len() as u32;
    // the declared-conformance pairs: both halves name real table rows
    for &(ty, iface) in &prog.type_impls {
        if ty >= ntypes {
            return Err(format!(
                "type_impls: type id {ty} out of range ({ntypes} rows)"
            ));
        }
        if iface as usize >= prog.ifaces.len() {
            return Err(format!(
                "type_impls: interface id {iface} out of range ({} rows)",
                prog.ifaces.len()
            ));
        }
    }
    for (fi, f) in prog.funcs.iter().enumerate() {
        let ctx = |m: String| format!("function {} (#{fi}): {m}", prog.func_name(f));
        // the signature's type ids must be in the table — the op loop checks
        // only its own operands, and `Interp::new`'s ref-register scan indexes
        // the table with every one of these
        // the signature check runs for EVERY function — a host thunk's and a
        // stub's ids included — before the no-code skip
        signature::check(f, ntypes).map_err(ctx)?;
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
            // type operands must be in the table
            for t in tys_of(op) {
                if t != u32::MAX && t >= ntypes {
                    return Err(bad(format!("type id {t} out of range")));
                }
            }
            shape::check(prog, f, op).map_err(bad)?;
        }
        match f.code.last() {
            Some(rut_core::ops::Op::Ret { .. }) => {}
            _ => return Err(ctx("function must end in Ret".into())),
        }
    }
    Ok(())
}
