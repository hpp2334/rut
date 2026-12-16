//! Control-flow and call shape checks: jump/branch targets, call targets and
//! arity, interface slots, closure targets, the branch-table dispatch
//! register, and the panic's message operand.
use rut_ir::ops::Op;
use rut_ir::program::{FuncCode, Program};
use rut_ir::types::TyKind;

pub(super) fn check(prog: &Program, f: &FuncCode, op: &Op) -> Result<(), String> {
    match op {
        Op::Jmp { target } => {
            if *target as usize >= f.code.len() {
                return Err(format!("jump target {target} out of range"));
            }
        }
        Op::Br { then_t, else_t, .. } => {
            for t in [then_t, else_t] {
                if *t as usize >= f.code.len() {
                    return Err(format!("branch target {t} out of range"));
                }
            }
        }
        Op::BrTable {
            idx,
            table_off,
            count,
            default,
        } => {
            // the dispatch register: an enum — or an opt over one —
            // with one member per arm. The only emitter is the async
            // weave's checkpoint dispatch, whose enum is patched to
            // exactly the table length (`lir/asyncfn.rs` `patch_members`).
            let members = match prog.types.kind(f.regs[*idx as usize]) {
                TyKind::Enum { members } => members.len(),
                TyKind::Opt { elem } => match prog.types.kind(*elem) {
                    TyKind::Enum { members } => members.len(),
                    _ => return Err("BrTable over a non-enum register".into()),
                },
                _ => return Err("BrTable over a non-enum register".into()),
            };
            if members != *count as usize {
                return Err(format!(
                    "BrTable arm count {count} does not match the enum's {members} members"
                ));
            }
            let arms = &f.labels[*table_off as usize..*table_off as usize + *count as usize];
            for t in arms.iter().chain(std::iter::once(default)) {
                if *t as usize >= f.code.len() {
                    return Err(format!("brtable target {t} out of range"));
                }
            }
        }
        Op::Call {
            func,
            argv_off,
            argc,
            ..
        } => {
            let callee = prog
                .funcs
                .get(*func as usize)
                .ok_or_else(|| format!("call target #{func} out of range"))?;
            // the pool span is the callee's whole parameter list
            // (a method's receiver is `argv[0]` — params[0])
            let n = *argc as usize;
            if n != callee.params.len() {
                return Err(format!(
                    "call arity: {n} args for {} params",
                    callee.params.len()
                ));
            }
            let _ = (argv_off, n);
        }
        Op::CallI { slot, .. } => {
            if *slot as usize >= prog.iface_slots.len() {
                return Err(format!("interface slot {slot} out of range"));
            }
        }
        Op::CallFn { fval, .. } => {
            // the body extracts the closure cell directly — the
            // register's static type is the `fn` spelling
            if !matches!(prog.types.kind(f.regs[*fval as usize]), TyKind::Fn { .. }) {
                return Err("CallFn on a non-fn register".into());
            }
        }
        Op::MakeClosure { func, .. } if *func as usize >= prog.funcs.len() => {
            return Err(format!("closure target #{func} out of range"));
        }
        Op::MakeClosure { .. } => {}
        Op::Panic { msg }
            // the abort reads the message as a `str`
            if !matches!(prog.types.kind(f.regs[*msg as usize]), TyKind::Str) =>
        {
            return Err("Panic on a non-str register".into());
        }
        Op::Panic { .. } => {}
        // only this family's ops are routed here (the dispatcher is
        // exhaustive over `Op`)
        _ => {}
    }
    Ok(())
}
