//! The seed-group assembly — the owner side of consumer instantiation
//! requests, one group per requester.

use std::collections::HashMap;

use rut_ir::program::Program;

use super::compiler::{GraphCompiler, Unit};
use crate::identity::Spec;

/// One seed group per requester: the descriptor closure of every
/// request's arguments, sparse at the requester's locals — the attach
/// side merges the groups into one padded run per scope. The owner-side
/// input shared by both reseed arms (a directory owner and a
/// source-riding compiled owner alike).
pub(super) fn build_seed_groups<'a>(
    programs: &'a [Program],
    done: &HashMap<Spec, Unit>,
    owner: &Spec,
    seeds: &'a [(Spec, crate::check::InstRequest)],
) -> Vec<crate::compile::SeedGroup> {
    // one seed group per requester: the descriptor closure of every
    // request's arguments, sparse at the requester's locals
    let mut per_requester: std::collections::BTreeMap<
        Spec,
        std::collections::BTreeMap<(rut_ir::ScopeId, u32), rut_ir::types::RutType>,
    > = std::collections::BTreeMap::new();
    for (requester, r) in seeds {
        let Some((ridx, _)) = done.get(requester).map(|u| (u.idx, ())) else {
            continue;
        };
        let entry = per_requester.entry(requester.clone()).or_default();
        let owner_scope = done.get(owner).map(|u| u.scope).unwrap_or(0);
        let closure = GraphCompiler::desc_closure(&programs[ridx], &r.args, owner_scope);
        for ((s, l), row) in closure {
            entry.insert((s, l), row);
        }
    }
    let mut groups: Vec<crate::compile::SeedGroup> = Vec::new();
    for (requester, rows) in &per_requester {
        let Some((ridx, _requester_scope)) = done.get(requester).map(|u| (u.idx, u.scope)) else {
            continue;
        };
        let prog = &programs[ridx];
        let rows: Vec<((rut_ir::ScopeId, u32), rut_ir::types::RutType)> =
            rows.iter().map(|(k, v)| (*k, v.clone())).collect();
        let mine: Vec<_> = seeds.iter().filter(|(rq, _)| rq == requester).collect();
        // the ids pass through — one session interner interned the
        // requester and the owner, so the ids resolve on the owner's
        // side unchanged; ledger request keys canon them structurally
        let insts = mine
            .iter()
            .filter(|(_, r)| !r.is_fn)
            .map(|(_, r)| (r.decl, r.args.clone(), r.methods.clone()))
            .collect();
        let fns = mine
            .iter()
            .filter(|(_, r)| r.is_fn)
            .map(|(_, r)| (r.decl, r.args.clone()))
            .collect();
        // the requester's declared-conformance rows: the carried-row
        // proof crosses with the seed block — structural canonical keys
        let impls = prog
            .type_impls
            .iter()
            .filter_map(|&(ty, iface)| {
                let desc = prog.ifaces.get(iface as usize)?;
                Some((
                    rut_ir::program::canon(&prog.types, ty),
                    desc.base,
                    desc.args
                        .iter()
                        .map(|&a| rut_ir::program::canon(&prog.types, a))
                        .collect(),
                ))
            })
            .collect();
        groups.push(crate::compile::SeedGroup {
            rows,
            requester: requester.clone(),
            insts,
            fns,
            impls,
        });
    }
    groups
}
