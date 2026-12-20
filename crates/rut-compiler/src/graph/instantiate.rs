//! Instantiate — stage 2 of the graph, its own type: the consumer's
//! instantiation requests routed to their OWNING package, and the
//! repr-dependent refolds the source owner's recompile re-runs.
//!
//! This is the first half of the post-compile chain — instantiate, then
//! the merge (`crate::link`, arithmetic only), then the load gate's
//! final verify pass. Everything here serves a consumer's instantiation
//! requests against the OWNING package: a source owner recompiles with
//! the requesters' descriptors as seeds (`recompile_owner`). It owns the
//! graph the walk handed it and hands it back from `run`.

use std::collections::{HashMap, HashSet};

use rut_ast::lexer::diag::Diag;
use rut_ast::lexer::span::Span;
use rut_ir::Interner;

use super::seeds::seed_groups_for;
use super::walk::label_diags;
use super::{Graph, Request};
use crate::compile::Seeds;
use crate::identity::Spec;
use crate::session::MountTable;

/// Stage 2: every requested instantiation compiles in the package that
/// DECLARED it, cascading until nothing is left.
pub(super) struct Instantiate<'a> {
    // lent for the stage's life
    table: &'a MountTable,
    names: &'a mut Interner,
    // owned for the stage's duration — handed back by `run`
    graph: Graph,
    // the fixpoint's memory across rounds
    /// every seed an owner has received — a later round's recompile carries all of them
    seeds_by_owner: HashMap<Spec, Vec<Request>>,
    /// canonical keys already handed to an owner — a recompile re-emits its own
    /// mirrors, and feeding those back would loop forever
    compiled: HashSet<rut_ir::program::InstKey>,
}

impl<'a> Instantiate<'a> {
    pub(super) fn new(
        table: &'a MountTable,
        names: &'a mut Interner,
        graph: Graph,
    ) -> Instantiate<'a> {
        Instantiate {
            table,
            names,
            graph,
            seeds_by_owner: HashMap::new(),
            compiled: HashSet::new(),
        }
    }

    /// Compile every requested instantiation in its owner until none is
    /// left. Instantiation is owned by the declaring package, and each
    /// request routes to its owner. A SOURCE owner recompiles with the
    /// seeds (the requesters' descriptors as sparse blocks — the locals
    /// match the requester's layout — plus the instantiations to
    /// materialize before its compile roots). Seeds cascade — a seeded
    /// owner's compile may request from further owners — until the queue
    /// drains; every round processes in canonical (sorted) order, capped
    /// at 32 rounds, and the seed pool accumulates every seed an owner has
    /// received.
    pub(super) fn run(mut self) -> Graph {
        for _round in 0..32 {
            if self.graph.requests.is_empty() {
                break;
            }
            let mut round = std::mem::take(&mut self.graph.requests);
            round.sort_by_cached_key(|request| self.canonical_key(request));

            // owners that received a NEW seed this round — the only ones it recompiles
            let mut owners: HashSet<Spec> = HashSet::new();
            for request in round {
                let key = self.canonical_key(&request);
                if !self.compiled.insert(key) {
                    continue;
                }
                owners.insert(request.instantiation.owner.clone());
                self.seeds_by_owner
                    .entry(request.instantiation.owner.clone())
                    .or_default()
                    .push(request);
            }

            let mut owners: Vec<Spec> = owners.into_iter().collect();
            owners.sort();
            for owner in owners {
                let Some(seeds) = self.seeds_by_owner.get(&owner).cloned() else {
                    continue;
                };
                self.recompile_owner(&owner, &seeds);
                if !self.graph.diags.is_empty() {
                    return self.graph;
                }
            }
        }
        if !self.graph.requests.is_empty() {
            self.graph.diags.push(Diag::new(
                Span::new(0, 0),
                "instantiation requests did not settle in 32 resolution rounds — a generic cycle the request law cannot close",
            ));
        }
        self.graph
    }

    /// A request's structural canonical key — owner, declaration id,
    /// argument canon through the requester's table, method ids and the
    /// fn flag. The sort order of these keys is the resolution order:
    /// deterministic for the same source, byte-stable for the same pack.
    fn canonical_key(&self, request: &Request) -> rut_ir::program::InstKey {
        let r = &request.instantiation;
        let args = match self
            .graph
            .units
            .get(&request.requester)
            .and_then(|u| self.graph.programs.get(u.idx))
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

    /// recompile the DECLARING package with its seeds
    fn recompile_owner(&mut self, owner: &Spec, seeds: &[Request]) {
        let Some((idx, scope)) = self.graph.units.get(owner).map(|u| (u.idx, u.scope)) else {
            return;
        };
        // the link inputs the walk recorded — replayed as they are
        let Some(inputs) = self.graph.inputs.get(owner) else {
            return;
        };
        let Some(module) = self.table.resolve(owner).ok() else {
            return;
        };

        let groups = seed_groups_for(&self.graph.programs, &self.graph.units, owner, seeds);
        // the replay already passed the must-bind gate: no classification input
        let out = crate::compile::UnitCompiler::compile(
            module,
            scope,
            self.names,
            inputs,
            &Seeds { groups: &groups },
            &[],
        );

        if !out.diags.is_empty() || out.program.is_none() {
            let label = self.table.label(owner).into_owned();
            self.graph.diags.extend(label_diags(out.diags, &label));
            return;
        }
        self.graph.programs[idx] = out.program.expect("checked above");
        for r in &out.requests {
            self.graph.requests.push(Request {
                requester: owner.clone(),
                instantiation: r.clone(),
            });
        }
    }
}
