//! The seed-group assembly — the owner side of consumer instantiation
//! requests, one group per requester.

use std::collections::HashMap;

use rut_core::binary::Program;

use super::compiler::{GraphCompiler, Unit};

/// One seed group per requester: the descriptor closure of every
/// request's arguments, sparse at the requester's locals — the attach
/// side merges the groups into one padded run per scope. The owner-side
/// input shared by both reseed arms (a directory owner and a
/// source-riding compiled owner alike).
pub(super) fn build_seed_groups<'a>(
    programs: &'a [Program],
    done: &HashMap<String, Unit>,
    owner: &str,
    seeds: &'a [(String, rut_lir::check::InstRequest)],
) -> Vec<crate::compile::SeedGroup<'a>> {
    // one seed group per requester: the descriptor closure of every
    // request's arguments, sparse at the requester's locals
    let mut per_requester: std::collections::BTreeMap<
        String,
        std::collections::BTreeMap<(rut_core::ScopeId, u32), rut_core::types::RutType>,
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
        let rows: Vec<((rut_core::ScopeId, u32), rut_core::types::RutType)> =
            rows.iter().map(|(k, v)| (*k, v.clone())).collect();
        let mine: Vec<_> = seeds.iter().filter(|(rq, _)| rq == requester).collect();
        let insts = mine
            .iter()
            .filter(|(_, r)| !r.is_fn)
            .map(|(_, r)| {
                (
                    prog.interner.name(r.decl).to_string(),
                    r.args.clone(),
                    r.methods
                        .iter()
                        .map(|&m| prog.interner.name(m).to_string())
                        .collect::<Vec<_>>(),
                )
            })
            .collect();
        let fns = mine
            .iter()
            .filter(|(_, r)| r.is_fn)
            .map(|(_, r)| (prog.interner.name(r.decl).to_string(), r.args.clone()))
            .collect();
        // the requester's declared-conformance rows: the carried-row
        // proof crosses with the seed block (the owner mirror body reads
        // it by type/interface NAME, independent of local ids)
        let impls = prog
            .type_impls
            .iter()
            .filter_map(|&(ty, iface)| {
                let desc = prog.ifaces.get(iface as usize)?;
                Some((
                    prog.type_name(ty).to_string(),
                    prog.name_of(desc.name).to_string(),
                ))
            })
            .collect();
        groups.push(crate::compile::SeedGroup {
            rows,
            requester: requester.clone(),
            names: &prog.interner,
            insts,
            fns,
            impls,
        });
    }
    groups
}
