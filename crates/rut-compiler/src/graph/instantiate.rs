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
use rut_ast::parser::{parse_with_recover, Mode};

use super::build_seed_groups;
use super::compiler::{attribute_diags, GraphCompiler};
use crate::compile::Seeds;

impl<'a> GraphCompiler<'a> {
    /// A request's canonical key — owner, declaration text, and the
    /// argument spellings through the requester's table. The sort order
    /// of these keys is the resolution order: deterministic for the same
    /// source, byte-stable for the same pack.
    fn request_key(&self, requester: &str, r: &crate::check::InstRequest) -> String {
        let Some((idx, _)) = self.done.get(requester).map(|u| (u.idx, ())) else {
            return format!("{}#?", r.owner);
        };
        let prog = &self.programs[idx];
        let decl = prog.interner.name(r.decl).to_string();
        let args = r
            .args
            .iter()
            .map(|&a| {
                // the semantic spelling: boot rows by id, everything else
                // by the row's own name text. A reseeded owner's own-block
                // locals shift between rounds (its table grows with every
                // materialized body), and a scope-packed canon would read
                // the same request as a new one forever. The text — not
                // the interner id — crosses compiles.
                if a.scope_id() == rut_ir::BOOT_SCOPE {
                    format!("b{}", a.local_id())
                } else {
                    prog.interner.name(prog.types.type_at(a).name).to_string()
                }
            })
            .collect::<Vec<_>>()
            .join(",");
        // the kind + methods ride the key: one (decl, args) pair can carry
        // several method-body requests, and a fn body request is not a
        // type instantiation
        let kind = if r.is_fn { "f" } else { "t" };
        let methods = r
            .methods
            .iter()
            .map(|&m| prog.interner.name(m).to_string())
            .collect::<Vec<_>>()
            .join(",");
        format!("{}#{}#{}<{}>#{}", r.owner, kind, decl, args, methods)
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
            let mut owners: Vec<String> = self.fresh_owners.drain().collect();
            owners.sort();
            for owner in owners {
                let Some(seeds) = self.seed_pool.get(&owner).cloned() else {
                    continue;
                };
                match self.body_kind.get(&owner).copied() {
                    Some(0) => self.reseed_source_owner(&owner, &seeds),
                    _ => {
                        let first = &seeds[0].1;
                        let decl = first.decl.0.to_string();
                        self.diags.push(Diag::new(
                            Span::new(0, 0),
                            format!(
                                "instantiation request for `{owner}` (decl {decl}) — the pkg is mounted as a host module and declares no generics"
                            ),
                        ));
                    }
                }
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
    fn reseed_source_owner(&mut self, owner: &str, seeds: &[(String, crate::check::InstRequest)]) {
        let Some((idx, scope)) = self.done.get(owner).map(|u| (u.idx, u.scope)) else {
            return;
        };
        let Some(src) = self.unit_src.get(owner) else {
            return;
        };
        let (text, is_decl, bound) = (src.text.clone(), src.is_decl, src.bound.clone());
        let layout = src.layout.clone();
        let own_uses = src.own_uses.clone();
        let foreign_uses = src.foreign_uses.clone();
        let builtin_reflect = src.builtin_reflect;
        let declared_keys = src.declared_keys.clone();
        let engine_core = src.engine_core;
        let groups = build_seed_groups(&self.programs, &self.done, owner, seeds);
        let mode = if is_decl { Mode::Decl } else { Mode::Impl };
        let out = crate::compile::compile_program_pre(
            // the owned clone moves into the parse — the old shape paid
            // the clone AND the normalize copy; this pays the clone only
            parse_with_recover(text, mode),
            owner,
            scope,
            &bound,
            true,
            &Seeds { groups: &groups },
            &layout,
            &own_uses,
            &foreign_uses,
            // the replay of a unit that already passed the must-bind
            // gate (same text, same bindings) — no classification input
            // to carry
            &[],
            builtin_reflect,
            &declared_keys,
            engine_core,
        );
        if !out.diags.is_empty() || out.program.is_none() {
            self.diags
                .extend(attribute_diags(out.diags, owner, &layout));
            return;
        }
        self.programs[idx] = out.program.expect("checked above");
        for r in &out.requests {
            self.requests.push((owner.to_string(), r.clone()));
        }
    }
}
