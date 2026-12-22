//! What the graph hands the pre lane (`PkgCompiler`): the link
//! inputs a unit compiles and replays under, and the seed types —
//! the owner side of consumer instantiation requests. The seed
//! attach lives here too: `attach_seeds` is the ONE reader of
//! `Seeds`, below the snapshot.
use crate::filed::InFile;
use crate::session::files::ModuleFileSpan;
use rut_ir::program::canon;
use rut_ir::sym;
use rut_ir::types::TypeId;

use crate::identity::Spec;
use crate::module_tree::{ModuleId, ModuleTree};
use crate::pkg::state::{Ctx, FnKey, Inst};

use super::PkgCompiler;

/// The owner side of consumer requests, seeded into a recompiled unit.
/// One group per requester: the requester's reachable type descriptors
/// (registered as a sparse block under the requester's scope — the
/// locals match the requester's own layout, which is what makes the
/// instantiation keys agree), and the instantiations to materialize.
#[derive(Clone, Default)]
pub(crate) struct Seeds<'a> {
    pub(crate) groups: &'a [SeedGroup],
}

/// One requester's seed block: the descriptor closure as
/// `(scope, local) → row` pairs. The rows carry their ids verbatim —
/// one session interner interned the requester and the owner, so the
/// ids resolve on the owner's side unchanged (nothing bridges by
/// text). The attach side merges EVERY group's rows into one run per
/// scope — two requesters' rows share a scope (the structs of a common
/// dependency), and a second base registration would strand the first
/// group's ids.
#[derive(Clone)]
pub(crate) struct SeedGroup {
    pub(crate) rows: Vec<((rut_ir::ScopeId, u32), rut_ir::types::RutType)>,
    /// the requesting unit's spec — the carried rows' home (the
    /// carried-member law's mirror owner anchor)
    pub(crate) requester: Spec,
    /// `(decl id, args in the registered blocks' id space, the method
    /// ids whose bodies this request needs — empty for a plain type
    /// instantiation)`
    pub(crate) insts: Vec<(
        rut_ir::IdentId,
        Vec<rut_ir::types::TypeId>,
        Vec<rut_ir::IdentId>,
    )>,

    /// `(fn id, type arguments)` — the generic fn bodies whose
    /// mirrors this requester calls
    pub(crate) fns: Vec<(rut_ir::IdentId, Vec<rut_ir::types::TypeId>)>,
    /// the requester's declared-conformance rows as `(type canonical
    /// key, interface base id, interface canonical args)` — the
    /// carried-row proof crosses with the seed block so the owner's
    /// mirror body can read it structurally
    pub(crate) impls: Vec<(
        rut_ir::program::Canon,
        rut_ir::IdentId,
        Vec<rut_ir::program::Canon>,
    )>,
}
impl<'a> Seeds<'a> {
    pub(crate) fn none() -> Seeds<'a> {
        Seeds { groups: &[] }
    }
}

/// One bound dependency: the exporter's scope beside the exports that
/// bind into the unit, and THE USE-DOOR's answer for THIS unit — how
/// the consumer may reference the head (`kind`; the prelude is the
/// reserved head's virtual dep, every other head a declared row). Each
/// bound record rides BOTH names: `origin` the exporter's mount key
/// (the owner-anchor spelling — a bundle group's content identity),
/// `head` the head text the consumer's `use` spelled (the per-file
/// binding key — the use row that binds a row of these exports).
#[derive(Clone)]
pub(crate) struct BoundDep {
    pub(crate) scope: rut_ir::ScopeId,
    pub(crate) exports: rut_ir::program::ModuleExports,
    /// the exporter's mount key — the owner anchor
    pub(crate) origin: Spec,
    /// the head text the consumer's `use` spelled — the per-file binding key
    pub(crate) head: String,
    /// the use-door's answer for THIS unit — how the consumer may
    /// reference the head (no lane re-resolves it)
    pub(crate) kind: crate::session::DepKind,
}

/// A linked unit's compile inputs that the MOUNT cannot answer —
/// recorded by the walk's cold compile (`compile_package`); the
/// owner-side replay (`Instantiate::recompile_owner`) runs them
/// verbatim, seeds aside. Everything else the replay needs — the text,
/// the layout, the manifest's gate keys, the engine marker — is read
/// off the mounted package again (the mounted-doc law: one home).
#[derive(Clone)]
pub(crate) struct LinkInputs {
    /// the dependencies bound into the unit
    pub(crate) deps: Vec<BoundDep>,
    /// the own-package use bindings the unit validated with — the
    /// replay re-binds the same bare names to their target modules
    pub(crate) own_uses: Vec<(ModuleId, String, ModuleId)>,
    /// the cross-package re-export hand-offs (`(file, leaf, row path)`)
    /// — the replay binds the same dependency export rows
    pub(crate) foreign_uses: Vec<(ModuleId, String, Vec<String>)>,
}

/// one dep's per-module decl rows, keyed by the head the `use` spelled
#[derive(Clone)]
pub(crate) struct DepDecls<'a> {
    pub(crate) head: String,
    /// the dep's mounted scope tree — the qualified-use walk rides it
    pub(crate) tree: &'a ModuleTree,
    pub(crate) rows: std::collections::BTreeMap<ModuleId, Vec<crate::mods::DeclRow>>,
}

impl<'a> PkgCompiler<'a> {
    /// THE SEAM's other half: the seed half attaches only AFTER the
    /// exports snapshot — the exports' template rows must intern at the
    /// exact locals the un-seeded compile gave them, or every export id
    /// an earlier-compiled consumer already bound goes stale (the
    /// seeded bodies' fresh structural rows would otherwise land
    /// between). ONE run per scope across ALL groups: two requesters'
    /// rows share a scope (the structs of a common dependency), and a
    /// second mount would strand the first group's ids. The rows mount
    /// with their ids — one session interner interned the requester and
    /// the owner, so equal keys dedup safely. NEW structural rows the
    /// seeded bodies intern attribute to THIS unit's own scope (the
    /// seed block sits above the own block; the default greatest-base
    /// attribution would steal the ids into the requester's space).
    ///
    /// This is the ONE reader of `self.seeds`. Mounts the seed rows,
    /// registers the carried names and impls, builds the seeded bodies,
    /// runs the nested-instantiation scan and the seeded-fn scan, and
    /// answers the bodies.
    pub(super) fn attach_seeds(&mut self) -> Vec<Inst> {
        let mut merged: std::collections::BTreeMap<(rut_ir::ScopeId, u32), rut_ir::types::RutType> =
            std::collections::BTreeMap::new();
        for group in self.seeds.groups {
            for (key, row) in group.rows.clone() {
                merged.entry(key).or_insert(row);
            }
        }
        let pad = rut_ir::types::RutType {
            name: rut_ir::Name::new(sym::NIL, "nil"),
            inst: None,
            kind: rut_ir::types::TyKind::Nil,
        };
        // one PADDED row vector per scope: the row for local L lands at
        // index L, so the requester's packed id `(s, L)` reads its row
        // exactly (the two sides spell every argument the same way —
        // the owner anchor's whole point). Absent locals ride Nil
        // shells. `use_seed_rows` mounts each vector as that scope's
        // seed block — every old id resolves while intern's dedup
        // skips the rows (a recompile request's staged rows are the
        // requester's, and the link claim unifies the pair).
        let mut blocks: Vec<(rut_ir::ScopeId, Vec<rut_ir::types::RutType>)> = Vec::new();
        let mut iter = merged.iter().peekable();
        while let Some((&(s, lo), _)) = iter.peek() {
            let s: rut_ir::ScopeId = s;
            let mut rows: Vec<rut_ir::types::RutType> = (0..lo).map(|_| pad.clone()).collect();
            let mut off = lo;
            loop {
                match iter.peek() {
                    Some(&(&(s2, l2), row)) if s2 == s => {
                        // pad any gap inside the scope's local space,
                        // then take the row at its local
                        while off < l2 {
                            rows.push(pad.clone());
                            off += 1;
                        }
                        rows.push(row.clone());
                        off += 1;
                        iter.next();
                    }
                    _ => break,
                }
            }
            blocks.push((s, rows));
        }
        self.ctx.use_staged_seed_rows(blocks);
        for group in self.seeds.groups {
            for ((s, l), _row) in &group.rows {
                let id = TypeId::pack(*s, *l);
                let key = canon(&self.ctx.types, id);
                self.ctx
                    .carried_names
                    .entry(key)
                    .or_insert_with(|| group.requester.clone());
            }
            // the impls pair rides structural keys: canonical type row +
            // interface base/args, matched against this unit's descriptors
            for (ty_key, iface_base, iface_args) in &group.impls {
                let iface_pos = self
                    .ctx
                    .ifaces
                    .iter()
                    .position(|d| {
                        d.base == *iface_base
                            && d.args
                                .iter()
                                .map(|&a| canon(&self.ctx.types, a))
                                .collect::<Vec<_>>()
                                == *iface_args
                    })
                    .map(|i| i as u32);
                if let Some(id) = iface_pos {
                    let row = self.ctx.carried_impls.entry(ty_key.clone()).or_default();
                    if !row.contains(&id) {
                        row.push(id);
                    }
                }
            }
        }
        for group in self.seeds.groups {
            self.ctx.seeded_insts.extend(group.insts.iter().cloned());
            self.ctx.seeded_fns.extend(group.fns.iter().cloned());
        }
        let mut seeded_bodies: Vec<Inst> = Vec::new();
        // the graph-seeded instantiations (the owner side of consumer
        // requests): materialize each AFTER the roots (see the reseed note
        // in the fn-seed half) — the owner's unit carries the row, and the
        // requested method bodies queue after the drain

        for (decl, args, methods) in std::mem::take(&mut self.ctx.seeded_insts) {
            // the decl rides its id (one session, one table — the text
            // lookup hop is gone). A seed whose id names no generic struct
            // here falls through silently — the requester's word interned
            // into the shared table, but this unit never declared it; the
            // seed row it arrived with mounts inert, exactly as the text
            // seed did.
            let dname = decl;
            let d = self.ctx.find_data(dname).cloned();
            // a generic struct's instantiation carries ONLY the struct's own
            // arguments — a generic method's ride the request tail (below)
            let struct_arity = d.as_ref().map_or(0, |d| d.generics.len());
            self.ctx.mk_data_inst(
                dname,
                args[..struct_arity.min(args.len())].to_vec(),
                ModuleFileSpan::NONE,
            );
            if let Some(d) = d {
                // a generic CLASS's bodies substitute the struct parameters
                // (a generic METHOD's own parameters ride the request's
                // tail — the caller's full substitution flattened: struct
                // parameters first, the method's appended in declaration
                // order — `Flow<i32>.map<R>` crosses `[i32, i32]`);
                // a PLAIN struct's seeded method (`MutCtx::set<A, R>`) reads
                // the args as the METHOD's own parameters, in declaration
                // order
                let plain_method_env =
                    |ctx: &Ctx,
                     mname: rut_ir::IdentId|
                     -> Vec<(rut_ir::Name, rut_ir::types::TypeId)> {
                        d.methods
                            .iter()
                            .find(|(n, _)| n.id == mname)
                            .map(|(_, node)| {
                                node.get(ctx.files)
                                    .generics
                                    .iter()
                                    .map(|g| {
                                        rut_ir::Name::new(
                                            g.ident,
                                            ctx.files.text(InFile::new(node.file, g.span)),
                                        )
                                    })
                                    .collect::<Vec<_>>()
                            })
                            .unwrap_or_default()
                            .into_iter()
                            .zip(args.iter().cloned())
                            .collect()
                    };
                if !d.generics.is_empty() {
                    let env: Vec<(rut_ir::Name, rut_ir::types::TypeId)> = d
                        .generics
                        .iter()
                        .cloned()
                        .zip(args.iter().cloned())
                        .collect();
                    for m in &methods {
                        // the method id is the request's own word (one
                        // session, one table) — no text hop
                        let mname = *m;
                        let mgen: Vec<rut_ir::Name> = d
                            .methods
                            .iter()
                            .find(|(n, _)| n.id == mname)
                            .map(|(_, node)| {
                                node.get(self.ctx.files)
                                    .generics
                                    .iter()
                                    .map(|g| {
                                        rut_ir::Name::new(
                                            g.ident,
                                            self.ctx.files.text(InFile::new(node.file, g.span)),
                                        )
                                    })
                                    .collect::<Vec<_>>()
                            })
                            .unwrap_or_default();
                        let mut full = env.clone();
                        for (g, t) in mgen.iter().zip(args[struct_arity.min(args.len())..].iter()) {
                            if !full.iter().any(|(n, _)| n.id == g.id) {
                                full.push((g.clone(), *t));
                            }
                        }
                        seeded_bodies.push(Inst {
                            key: FnKey::Method {
                                data: self.ctx.any_label(dname),
                                name: self.ctx.any_label(mname),
                            },
                            subst: full,
                            iface_origins: vec![],
                        });
                    }
                } else {
                    for m in &methods {
                        let mname = *m;
                        seeded_bodies.push(Inst {
                            key: FnKey::Method {
                                data: self.ctx.any_label(dname),
                                name: self.ctx.any_label(mname),
                            },
                            subst: plain_method_env(&self.ctx, mname),
                            iface_origins: vec![],
                        });
                    }
                }
            }
        }
        // the seed half's NESTED struct instantiations: the consumer's rows
        // ride the seed block as `RutType` rows carrying `inst` — register
        // each carried mirror's `inst_data`/`type_inst` entry structurally.
        {
            let rows: Vec<(TypeId, rut_ir::types::RutType)> = self
                .ctx
                .types
                .blocks
                .iter()
                .enumerate()
                .filter_map(|(s, b)| {
                    let b = b.as_ref()?;
                    b.seed.then(|| {
                        b.rows
                            .iter()
                            .enumerate()
                            .map(|(l, row)| {
                                (TypeId::pack(s as rut_ir::ScopeId, l as u32), row.clone())
                            })
                            .collect::<Vec<_>>()
                    })
                })
                .flatten()
                .collect();
            for (row_id, row) in rows {
                if self.ctx.inst_data.contains_key(&row_id) {
                    continue;
                }
                let Some(inst) = row.inst.clone() else {
                    continue;
                };
                let base_id = row.name.id;
                let param_len = match self.ctx.foreign_generics.get(&base_id) {
                    Some(g) => g.params.len(),
                    None => match self.ctx.find_data(base_id) {
                        Some(d) if !d.generics.is_empty() => d.generics.len(),
                        _ => continue,
                    },
                };
                if inst.args.len() != param_len {
                    continue;
                }
                if inst
                    .args
                    .iter()
                    .any(|&a| self.ctx.types.try_type_at(a).is_none())
                {
                    continue;
                }
                self.ctx
                    .inst_data
                    .entry(row_id)
                    .or_insert((base_id, inst.args.clone()));
                self.ctx
                    .type_inst
                    .entry((base_id, inst.args))
                    .or_insert(row_id);
            }
        }

        for (name, args) in std::mem::take(&mut self.ctx.seeded_fns) {
            // the fn rides its id; a seed naming no local fn node falls
            // through silently (the requester's word interned into the
            // shared table, this unit never declared it — the text seed's
            // own shape)
            let fname = self.ctx.any_label(name);
            let Some(node) = self
                .ctx
                .fn_nodes
                .iter()
                .find(|(n, _)| n.id == fname.id)
                .map(|(_, n)| *n)
            else {
                continue;
            };
            // the fn's generic names spell against the FN's own file's text
            let generics: Vec<rut_ir::Name> = node
                .get(self.ctx.files)
                .generics
                .iter()
                .map(|g| {
                    rut_ir::Name::new(g.ident, self.ctx.files.text(InFile::new(node.file, g.span)))
                })
                .collect();
            if generics.len() != args.len() {
                continue;
            }
            let subst: Vec<(rut_ir::Name, rut_ir::types::TypeId)> =
                generics.iter().cloned().zip(args.iter().cloned()).collect();
            seeded_bodies.push(Inst {
                key: FnKey::Free(fname.clone()),
                subst,
                iface_origins: vec![],
            });
        }
        seeded_bodies
    }
}
