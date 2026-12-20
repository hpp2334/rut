//! The seed-group assembly — the owner side of consumer instantiation
//! requests, one group per requester.

use std::collections::HashMap;

use rut_ir::program::Program;

use super::{Request, Unit};
use crate::identity::Spec;

/// The reachable descriptor closure of `args` in `prog`'s table, as
/// one sparse block per scope: rows at their exact locals (padding
/// shells fill gaps), so the owner registering the block reproduces
/// the requester's id space — the two sides spell every argument the
/// same way. Boot rows pass through and carry no descriptor. Rows
/// under `owner_scope` skip entirely: those are the owner's OWN
/// types as the requester spelled them — the owner's recompile
/// re-derives them from its own source at the same locals, and a
/// seed copy would collide with the fresh rows (same scope number).
fn descriptor_closure(
    prog: &Program,
    args: &[rut_ir::types::TypeId],
    owner_scope: rut_ir::ScopeId,
) -> std::collections::BTreeMap<(rut_ir::ScopeId, u32), rut_ir::types::RutType> {
    let mut out = std::collections::BTreeMap::new();
    let mut stack: Vec<rut_ir::types::TypeId> = args.to_vec();
    while let Some(id) = stack.pop() {
        if id == rut_ir::types::HOST_BOX_TID {
            continue;
        }
        let s = id.scope_id();
        if s == owner_scope {
            continue;
        }
        if s == rut_ir::BOOT_SCOPE {
            continue;
        }
        let l = id.local_id();
        if out.contains_key(&(s, l)) {
            continue;
        }
        let Some(row) = prog.types.try_type_at(id) else {
            continue;
        };

        out.insert((s, l), row.clone());
        // a carried instantiation's structural identity names its
        // base template row and its arguments: the owner's
        // structural re-spell reads them off the mounted block, so
        // the closure must carry them — a base left uncarried lands
        // on the mount's pad shell and the owner's ledger key
        // diverges from the requester's (the mirror's claim never
        // lands, and the bodyless stub ships)
        if let Some(inst) = &row.inst {
            stack.push(inst.base);
            stack.extend(inst.args.iter().copied());
        }
        match &row.kind {
            rut_ir::types::TyKind::Array { elem } | rut_ir::types::TyKind::Opt { elem } => {
                stack.push(*elem)
            }
            rut_ir::types::TyKind::Map { key, val } => {
                stack.push(*key);
                stack.push(*val);
            }
            // record cells: a frame's fields reach the ckpt enum,
            // the answer type, the child frames — the walk must
            // reach them or the link drops rows
            rut_ir::types::TyKind::Struct { fields }
            | rut_ir::types::TyKind::AsyncFrame { fields, .. } => {
                for f in fields {
                    stack.push(f.ty);
                }
            }
            rut_ir::types::TyKind::Fn { params, ret } => {
                stack.extend_from_slice(params);
                stack.push(*ret);
            }
            _ => {}
        }
    }
    out
}

/// One seed group per requester: the descriptor closure of every
/// request's arguments, sparse at the requester's locals — the attach
/// side merges the groups into one padded run per scope. The owner-side
/// input shared by both recompile arms (a directory owner and a
/// source-riding compiled owner alike).
pub(super) fn seed_groups_for<'a>(
    programs: &'a [Program],
    units: &HashMap<Spec, Unit>,
    owner: &Spec,
    seeds: &'a [Request],
) -> Vec<crate::compile::SeedGroup> {
    // one seed group per requester: the descriptor closure of every
    // request's arguments, sparse at the requester's locals
    let mut per_requester: std::collections::BTreeMap<
        Spec,
        std::collections::BTreeMap<(rut_ir::ScopeId, u32), rut_ir::types::RutType>,
    > = std::collections::BTreeMap::new();
    for request in seeds {
        let Some((ridx, _)) = units.get(&request.requester).map(|u| (u.idx, ())) else {
            continue;
        };
        let r = &request.instantiation;
        let entry = per_requester.entry(request.requester.clone()).or_default();
        let owner_scope = units.get(owner).map(|u| u.scope).unwrap_or(0);
        let closure = descriptor_closure(&programs[ridx], &r.args, owner_scope);
        for ((s, l), row) in closure {
            entry.insert((s, l), row);
        }
    }
    let mut groups: Vec<crate::compile::SeedGroup> = Vec::new();
    for (requester, rows) in &per_requester {
        let Some((ridx, _requester_scope)) = units.get(requester).map(|u| (u.idx, u.scope)) else {
            continue;
        };
        let prog = &programs[ridx];
        let rows: Vec<((rut_ir::ScopeId, u32), rut_ir::types::RutType)> =
            rows.iter().map(|(k, v)| (*k, v.clone())).collect();
        let mine: Vec<&Request> = seeds
            .iter()
            .filter(|request| request.requester == *requester)
            .collect();
        // the ids pass through — one session interner interned the
        // requester and the owner, so the ids resolve on the owner's
        // side unchanged; ledger request keys canon them structurally
        let insts = mine
            .iter()
            .filter(|request| !request.instantiation.is_fn)
            .map(|request| {
                let r = &request.instantiation;
                (r.decl, r.args.clone(), r.methods.clone())
            })
            .collect();
        let fns = mine
            .iter()
            .filter(|request| request.instantiation.is_fn)
            .map(|request| {
                let r = &request.instantiation;
                (r.decl, r.args.clone())
            })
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
