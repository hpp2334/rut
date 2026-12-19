//! Instantiate — the consumer-side codegen stage: the consumer's
//! instantiation requests routed to their OWNING package, and the
//! repr-dependent refolds the source owner's recompile re-runs.
//!
//! This is the first half of the post-compile chain — instantiate, then
//! the merge (`crate::link`, arithmetic only), then the load gate's
//! final verify pass. Everything here serves a consumer's instantiation
//! requests against the OWNING package: a source owner recompiles with
//! the requesters' descriptors as seeds (`reseed_source_owner`). It is
//! pure code motion from the walk ([`super::compiler`]) — the seam, not
//! a new behavior.

use rut_ast::lexer::diag::Diag;
use rut_ast::lexer::span::Span;

use super::build_seed_groups;
use super::compiler::{attribute_diags, GraphCompiler};
use crate::compile::Seeds;
use crate::identity::Spec;

impl<'a> GraphCompiler<'a> {
    /// A request's structural canonical key — owner, declaration id,
    /// argument canon through the requester's table, method ids and the
    /// fn flag. The sort order of these keys is the resolution order:
    /// deterministic for the same source, byte-stable for the same pack.
    fn request_key(
        &self,
        requester: &Spec,
        r: &crate::check::InstRequest,
    ) -> rut_ir::program::InstKey {
        let args = match self
            .done
            .get(requester)
            .and_then(|u| self.programs.get(u.idx))
        {
            Some(prog) => r
                .args
                .iter()
                .map(|&a| rut_ir::program::canon(&prog.types, a))
                .collect(),
            None => Vec::new(),
        };
        rut_ir::program::InstKey {
            owner: r.owner.to_string().into(),
            decl: r.decl,
            args,
            methods: r.methods.clone(),
            is_fn: r.is_fn,
        }
    }

    /// Resolve the consumer requests: instantiation is owned by the
    /// declaring package, and each request routes to its owner. A SOURCE
    /// owner recompiles with the seeds (the requesters' descriptors as
    /// sparse blocks — the locals match the requester's layout — plus
    /// the instantiations to materialize before its compile roots).
    /// Seeds cascade — a seeded owner's compile may request from further
    /// owners — until the queue drains; every round processes in
    /// canonical (sorted) order.
    pub(super) fn resolve_requests(&mut self) {
        for _round in 0..32 {
            if self.requests.is_empty() {
                break;
            }
            let mut requests = std::mem::take(&mut self.requests);
            requests.sort_by_cached_key(|(requester, r)| self.request_key(requester, r));
            for (requester, r) in requests {
                let key = self.request_key(&requester, &r);
                if self.seeded_keys.contains(&key) {
                    continue;
                }
                self.seeded_keys.insert(key);
                self.fresh_owners.insert(r.owner.clone());
                self.seed_pool
                    .entry(r.owner.clone())
                    .or_default()
                    .push((requester, r));
            }
            // only owners that received NEW seeds this round re-resolve:
            // a reseed re-emits its own mirrors' requests, and re-running
            // an unchanged owner would feed the loop forever
            let mut owners: Vec<Spec> = self.fresh_owners.drain().collect();
            owners.sort();
            for owner in owners {
                let Some(seeds) = self.seed_pool.get(&owner).cloned() else {
                    continue;
                };
                // ONE body kind: every owner is a source unit — the
                // recompile is the reseed (the compile law; the old
                // host-module refusal died with the kind)
                self.reseed_source_owner(&owner, &seeds);
                // the pool ACCUMULATES: a later round's reseed must carry
                // every seed this owner has seen, or the replacement
                // program drops the bodies an earlier round already
                // materialized (a consumer's mirror then claims nothing).
                // The loop ends when the request queue drains; identical
                // seeds re-materialize nothing (the materialization memo
                // dedups).
                if !self.diags.is_empty() {
                    return;
                }
            }
        }
        if !self.requests.is_empty() {
            self.diags.push(Diag::new(
                Span::new(0, 0),
                "instantiation requests did not settle in 32 resolution rounds — a generic cycle the request law cannot close",
            ));
        }
    }

    /// One seed's argument list in the OWNER's id space: the seed's args
    /// name the requester's registered block rows, which the recompile
    /// registers verbatim — the ids carry over untouched.
    fn reseed_source_owner(&mut self, owner: &Spec, seeds: &[(Spec, crate::check::InstRequest)]) {
        let Some((idx, scope)) = self.done.get(owner).map(|u| (u.idx, u.scope)) else {
            return;
        };
        let Some(src) = self.unit_src.get(owner) else {
            return;
        };
        // the bindings the walk recorded — the only replay inputs the
        // mount cannot answer
        let (bound, own_uses, foreign_uses) = (
            src.bound.clone(),
            src.own_uses.clone(),
            src.foreign_uses.clone(),
        );
        // everything else is the MOUNT's (the mounted-doc law): the
        // module-file map — the same parse, its ids the session's and
        // never moved — the layout, the manifest's gate keys, the
        // engine marker. Nothing is copied or parsed again.
        let Some(module) = self.session.resolve(owner).ok() else {
            return;
        };
        let declared_keys = module.manifest.builtin.declared_keys();
        let groups = build_seed_groups(&self.programs, &self.done, owner, seeds);
        let out = crate::compile::UnitCompiler::new(
            &module.files,
            &mut self.names,
            owner,
            scope,
            &bound,
            true,
            &Seeds { groups: &groups },
            &module.layout,
            &own_uses,
            &foreign_uses,
            // the replay of a unit that already passed the must-bind
            // gate (same text, same bindings) — no classification input
            // to carry
            &[],
            module.manifest.builtin.reflect,
            &declared_keys,
            module.engine_builtin,
        )
        .compile();
        if !out.diags.is_empty() || out.program.is_none() {
            let label = self.session.label(owner).into_owned();
            self.diags.extend(attribute_diags(out.diags, &label));
            return;
        }
        self.programs[idx] = out.program.expect("checked above");
        for r in &out.requests {
            self.requests.push((owner.clone(), r.clone()));
        }
    }
}
