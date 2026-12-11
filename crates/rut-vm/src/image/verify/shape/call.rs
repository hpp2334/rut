//! Control-flow and call shape checks: jump/branch targets, call targets and
//! arity, interface slots, and closure targets.
use rut_core::binary::{FuncCode, Program};
use rut_core::ops::Op;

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
            table_off,
            count,
            default,
            ..
        } => {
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
            // the mirror-stub law's trap, made actual: a bodyless,
            // host-unbound callee is an instantiation the load never
            // materialized — executing it would jump into an empty
            // function and dereference its (dangling) code and tag
            // pointers. Host thunks carry `host_id` and are the one
            // legal bodyless shape.
            if callee.code.is_empty() && callee.host_id.is_none() {
                return Err(format!(
                    "call to bodyless stub `{}` (#{func}) — the instantiation was \
                     never materialized",
                    prog.func_name(callee)
                ));
            }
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
        Op::MakeClosure { func, .. } if *func as usize >= prog.funcs.len() => {
            return Err(format!("closure target #{func} out of range"));
        }
        _ => {}
    }
    Ok(())
}
