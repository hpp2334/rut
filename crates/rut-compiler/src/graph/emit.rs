//! The graph's emission: one instantiation met by a consumer is asked
//! of its owner, and the body compiles ONCE, beside its owner, into
//! the program's ONE table and ONE sink (L1 — the walk owns
//! `Types` and `ProgramBuild`; the ask borrows both while the
//! consumer's handles are suspended). The owner's name world is parked
//! on its node ([`CompiledPkg`]); the ask takes the node out, compiles
//! over the owner's scope, and puts the node back.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

use rut_ast::lexer::diag::Diag;
use rut_ast::lexer::span::Span;
use rut_ast::AnyHandle;
use rut_ir::program::Program;
use rut_ir::types::TypeId;
use rut_ir::{IdentId, Interner};

use crate::filed::InPkg;
use crate::identity::Spec;
use crate::pkg::build::Build;
use crate::pkg::sink::ProgramBuild;
use crate::pkg::state::{FnKey, Inst, TcResult, TyEmitter, Types};
use crate::session::files::ModuleFileSpan;

use super::program::{CompiledPkg, Node, ProgramGraph};
use super::walk::label_diags;

/// One instantiation of an owner's generic: a generic declaration and
/// its arguments.
#[derive(Clone, Debug)]
pub(crate) struct Instantiation {
    pub(crate) owner: Spec,
    pub(crate) decl: IdentId,
    pub(crate) args: Vec<TypeId>,
    pub(crate) methods: Vec<IdentId>,
    pub(crate) is_fn: bool,
}

/// The one capability a package compile holds on the graph.
pub(crate) struct Emitter<'a> {
    graph: ProgramGraph<'a>,
    /// the declarations currently compiling — the generic-instantiation
    /// cycle's guard. A key already on the stack is a cycle: the ask
    /// names its declaration and the stack holds it.
    emitting: Vec<InPkg<AnyHandle>>,
    diags: Vec<Diag>,
    table: &'a crate::session::PackageTable,
    active_labels: HashMap<(String, IdentId), String>,
}

impl<'a> Emitter<'a> {
    pub(super) fn new(
        graph: ProgramGraph<'a>,
        diags: Vec<Diag>,
        table: &'a crate::session::PackageTable,
    ) -> Emitter<'a> {
        Emitter {
            graph,
            emitting: Vec::new(),
            diags,
            table,
            active_labels: HashMap::new(),
        }
    }

    /// The one type-row ask (L4 — the claim is at the mint): one row
    /// per `(the generic's declaration slot, args)` in the ONE table.
    /// The owner's own row answers if the owner met it first; otherwise
    /// the ask lays it here — `instantiate_local` over the owner's
    /// parked name world, into the program's one sink. Compiles no
    /// body.
    pub(crate) fn instantiate(
        &mut self,
        names: &mut Interner,
        types: &mut Types,
        build: &mut Build<'_, '_>,
        owner: &Spec,
        decl: IdentId,
        args: Vec<TypeId>,
    ) -> TcResult<TypeId> {
        let Some((idx, node)) = self.graph.take_compiled(owner) else {
            return Err(());
        };
        let result = (|| -> TcResult<TypeId> {
            let Some(d) = node.scope.find_data(decl) else {
                // today's shape: no diagnostic — the ask's caller
                // answers the poison row beside its own report
                return Err(());
            };
            // the generic's declaration slot, filed under its owner —
            // the ONE table's memo key (L7)
            let slot = node.scope.in_pkg(d.node.map(|r| r.any()));
            if let Some(t) = types.find_inst(&slot, &args) {
                return Ok(t);
            }
            // THE ROW'S FIRST BIRTH fills its declared pairs here, in
            // the owner's scope (the member surface lives here). A
            // consumer's type ask can lay the row long before the body
            // that names it is emitted; waiting for that emission would
            // leave the pair declared but unfilled.
            let mark = types.mark();
            let mut eb = Build::over(node.pkg, build.lend_program());
            let struct_arity = d.generics.len();
            let row_args: Vec<TypeId> = args
                .iter()
                .take(struct_arity.min(args.len()))
                .copied()
                .collect();
            let ty = types.instantiate_local(
                &node.scope,
                &mut eb,
                names,
                self,
                decl,
                row_args,
                ModuleFileSpan::NONE,
                false,
            );
            if !eb.diags().is_empty() {
                let label = self.table.label(owner).into_owned();
                self.diags.extend(label_diags(eb.take_diags(), &label));
                return Err(());
            }
            crate::pkg::mono::build_vtables(&node.scope, names, self, types, &mut eb, &mark)?;
            if !eb.diags().is_empty() {
                let label = self.table.label(owner).into_owned();
                self.diags.extend(label_diags(eb.take_diags(), &label));
                return Err(());
            }
            Ok(ty)
        })();
        self.graph.put_compiled(idx, node);
        result
    }

    /// Emit the body of an instantiation now, in its owner's parked
    /// name world, into the program's one sink and ONE table. A second
    /// call with the same `(declaration, arguments, origins)` answers
    /// the first (`ProgramBuild::body_of` — the claim at the mint, L4);
    /// a declaration already on the emission stack is a cycle.
    pub(crate) fn emit(
        &mut self,
        names: &mut Interner,
        types: &mut Types,
        build: &mut Build<'_, '_>,
        inst: &Instantiation,
    ) -> TcResult<u32> {
        let Some((idx, mut node)) = self.graph.take_compiled(&inst.owner) else {
            return Err(());
        };
        let result = self.compile_body(names, types, build, inst, &mut node);
        self.graph.put_compiled(idx, node);
        result
    }

    fn cycle_diag(&self, inst: &Instantiation) -> Diag {
        let label = self
            .active_labels
            .get(&(inst.owner.to_string(), inst.decl))
            .cloned()
            .unwrap_or_else(|| inst.decl.0.to_string());
        Diag::new(
            Span::new(0, 0),
            format!("generic instantiation cycle: `{label}` instantiates itself"),
        )
    }

    /// Compile one body into its owner's parked name world: resolve the
    /// ask to its declaration, hit the body index, build the wanted
    /// body's `Inst`, drain through `bodies::run`, then fill the
    /// declared itables the emission recorded (the per-unit
    /// `build_vtables` of the old finish, moved to where the pairs are
    /// born). Answers the body's fid — the program's own.
    fn compile_body(
        &mut self,
        names: &mut Interner,
        types: &mut Types,
        build: &mut Build<'_, '_>,
        inst: &Instantiation,
        node: &mut CompiledPkg<'a>,
    ) -> TcResult<u32> {
        let owner = inst.owner.clone();
        let owner_label = self.table.label(&owner).into_owned();
        let decl_label = node.scope.any_text(types, inst.decl);
        let this_label = if inst.is_fn {
            node.scope.fn_text(inst.decl)
        } else {
            node.scope.type_text(inst.decl, types)
        };
        let decl_label = if this_label.is_empty() {
            decl_label
        } else {
            this_label
        };
        self.active_labels
            .insert((owner.to_string(), inst.decl), decl_label.clone());
        let result = (|| -> TcResult<u32> {
            // the ask resolves in the OWNER's scope to its declaration:
            // a free fn through `fn_decl`, a method through `find_data`
            // and its methods — the key names the declaration (L7)
            let scope = &node.scope;
            let primary_decl: crate::filed::InPkg<AnyHandle> = if inst.is_fn {
                let Some(fnode) = scope.fn_decl(inst.decl) else {
                    self.diags.push(Diag::new(
                        Span::new(0, 0),
                        format!(
                            "`{owner_label}` declares no function `{decl_label}` for the instantiation a consumer asked"
                        ),
                    ));
                    return Err(());
                };
                scope.in_pkg(fnode.map(|h| h.any()))
            } else {
                let Some(d) = scope.find_data(inst.decl) else {
                    self.diags.push(Diag::new(
                        Span::new(0, 0),
                        format!(
                            "`{owner_label}` declares no type `{decl_label}` for the instantiation a consumer asked"
                        ),
                    ));
                    return Err(());
                };
                let Some(&mid) = inst.methods.first() else {
                    self.diags.push(Diag::new(
                        Span::new(0, 0),
                        format!(
                            "`{owner_label}` declares no body `{decl_label}` for the instantiation a consumer asked"
                        ),
                    ));
                    return Err(());
                };
                let Some((_mname, mnode)) = d.methods.iter().find(|(n, _)| n.id == mid) else {
                    self.diags.push(Diag::new(
                        Span::new(0, 0),
                        format!(
                            "`{owner_label}` declares no body `{decl_label}` for the instantiation a consumer asked"
                        ),
                    ));
                    return Err(());
                };
                scope.in_pkg(mnode.map(|h| h.any()))
            };
            // the body index answers on a hit — one body per
            // `(declaration, arguments, origins)` program-wide (L4)
            let key = crate::pkg::state::InstKey {
                decl: primary_decl.clone(),
                args: inst.args.clone(),
                origins: vec![],
            };
            if let Some(fid) = build.body_of(&key) {
                return Ok(fid);
            }
            // the cycle guard holds the declaration: the same
            // declaration on the stack instantiates itself, whatever the
            // arguments
            if self.emitting.contains(&primary_decl) {
                self.diags.push(self.cycle_diag(inst));
                return Err(());
            }
            self.emitting.push(primary_decl.clone());
            let r = self.compile_body_inner(names, types, build, inst, node, decl_label);
            self.emitting.pop();
            r
        })();
        self.active_labels.remove(&(owner.to_string(), inst.decl));
        result
    }

    /// The emission's compile half, under the cycle guard: the row (a
    /// generic struct's method asks it first — memo-hit when the
    /// consumer's type ask laid it), the roots, the drain, the fills.
    fn compile_body_inner(
        &mut self,
        names: &mut Interner,
        types: &mut Types,
        build: &mut Build<'_, '_>,
        inst: &Instantiation,
        node: &mut CompiledPkg<'a>,
        decl_label: String,
    ) -> TcResult<u32> {
        let owner = inst.owner.clone();
        let owner_label = self.table.label(&owner).into_owned();
        // the emission's own sink over the program's ONE code, and the
        // SAME types the consumer handed in (L1 — the borrow proof)
        let mut eb = Build::over(node.pkg, build.lend_program());
        // the pairs the emission records fill here, where they are born
        let mark = types.mark();
        let scope = &node.scope;
        let args = inst.args.clone();
        let d = scope.find_data(inst.decl).cloned();
        let struct_arity = d.as_ref().map(|d| d.generics.len()).unwrap_or(0);
        let row_args: Vec<TypeId> = args
            .iter()
            .take(struct_arity.min(args.len()))
            .copied()
            .collect();
        if !inst.is_fn && d.is_some() && struct_arity > 0 {
            // the row is `instantiate`'s, asked first; a plain
            // struct has no type row to lay
            types.instantiate_local(
                scope,
                &mut eb,
                names,
                self,
                inst.decl,
                row_args.clone(),
                ModuleFileSpan::NONE,
                false,
            );
        }
        let mut roots: Vec<Inst> = Vec::new();
        if inst.is_fn {
            let Some(fnode) = scope.fn_decl(inst.decl) else {
                self.diags.push(Diag::new(
                    Span::new(0, 0),
                    format!(
                        "`{owner_label}` declares no fn `{decl_label}` for the instantiation a consumer asked"
                    ),
                ));
                return Err(());
            };
            let fd = fnode.get(scope.files());
            let generics: Vec<rut_ir::Name> = fd
                .generics
                .iter()
                .map(|g| scope.ir_name(fnode.file, *g))
                .collect();
            let subst: Vec<(rut_ir::Name, TypeId)> =
                generics.into_iter().zip(args.iter().copied()).collect();
            roots.push(Inst {
                key: FnKey::Free(scope.in_pkg(fnode)),
                subst,
                iface_origins: vec![],
            });
        } else if let Some(d) = d.as_ref() {
            let struct_env: Vec<(rut_ir::Name, TypeId)> = d
                .generics
                .iter()
                .cloned()
                .zip(args.iter().copied())
                .collect();
            for &mid in &inst.methods {
                let Some((_mname, mnode)) = d.methods.iter().find(|(n, _)| n.id == mid) else {
                    continue;
                };
                let mgen: Vec<rut_ir::Name> = mnode
                    .get(scope.files())
                    .generics
                    .iter()
                    .map(|g| scope.ir_name(mnode.file, *g))
                    .collect();
                let mut full = struct_env.clone();
                for (g, t) in mgen.iter().zip(args.iter().skip(struct_arity).copied()) {
                    if !full.iter().any(|(n, _)| n.id == g.id) {
                        full.push((g.clone(), t));
                    }
                }
                roots.push(Inst {
                    key: FnKey::Method(scope.in_pkg(*mnode)),
                    subst: full,
                    iface_origins: vec![],
                });
            }
        } else {
            self.diags.push(Diag::new(
                Span::new(0, 0),
                format!(
                    "`{owner_label}` declares no type `{decl_label}` for the instantiation a consumer asked"
                ),
            ));
            return Err(());
        }
        if roots.is_empty() {
            self.diags.push(Diag::new(
                Span::new(0, 0),
                format!(
                    "`{owner_label}` declares no body `{decl_label}` for the instantiation a consumer asked"
                ),
            ));
            return Err(());
        }
        let primary = roots[0].clone();
        crate::pkg::bodies::run(scope, names, self, types, &mut eb, roots)?;
        if !eb.diags().is_empty() {
            self.diags
                .extend(label_diags(eb.take_diags(), &owner_label));
            return Err(());
        }
        // the fills of the pairs the emission recorded — `type_impls`
        // since the emission's mark (the fill bodies compile over the
        // owner's scope, where the member surface lives)
        crate::pkg::mono::build_vtables(scope, names, self, types, &mut eb, &mark)?;
        if !eb.diags().is_empty() {
            self.diags
                .extend(label_diags(eb.take_diags(), &owner_label));
            return Err(());
        }
        let Some(fid) = eb.fid_of(&primary) else {
            return Err(());
        };
        Ok(fid)
    }
}

impl<'a> TyEmitter for Emitter<'a> {
    fn ask_ty(
        &mut self,
        names: &mut Interner,
        types: &mut Types,
        build: &mut Build<'_, '_>,
        owner: &Spec,
        decl: IdentId,
        args: Vec<TypeId>,
    ) -> TcResult<TypeId> {
        self.instantiate(names, types, build, owner, decl, args)
    }
}

/// The transitive graph nodes a package's compile must also bind: every
/// resolved import leaf's target node, plus the origin packages of the
/// namespace rows on those nodes and the direct deps (followed to a
/// fixed point — a cross-package namespace re-export's surface lives
/// in its declaring origin). `deps` (the graph's direct edges) keeps
/// its meaning; this is the extra origin set.
fn bound_dep_origins(
    graph: &ProgramGraph<'_>,
    deps: &[usize],
    imports: &super::ImportIndex,
) -> Vec<usize> {
    let direct: BTreeSet<usize> = deps.iter().copied().collect();
    let mut reached: BTreeSet<usize> = direct.clone();
    for leaf in imports.bindings() {
        if let super::ImportTarget::Dep { node, .. } = &leaf.target {
            reached.insert(*node);
        }
    }
    let mut queue: VecDeque<usize> = reached.iter().copied().collect();
    while let Some(j) = queue.pop_front() {
        let Some(cp) = graph.compiled_at(j) else {
            continue;
        };
        for ns in &cp.exports.namespaces {
            let Ok(origin) = Spec::parse(ns.origin.as_ref()) else {
                continue;
            };
            let Some(k) = graph.node_of_spec(&origin) else {
                continue;
            };
            if reached.insert(k) {
                queue.push_back(k);
            }
        }
    }
    reached
        .into_iter()
        .filter(|j| !direct.contains(j))
        .collect()
}

impl<'a> Emitter<'a> {
    /// One bound dependency record for graph node `j` — the exports,
    /// scope, records and dep kind the binder reads.
    fn bound_dep(&self, j: usize) -> Option<super::BoundDep> {
        let dep_cp = self.graph.compiled_at(j)?;
        let dep_spec = dep_cp.pkg.spec.clone();
        let exports = dep_cp.exports.clone();
        let kind = if self.table.prelude().is_some_and(|p| p.spec == dep_spec) {
            crate::session::DepKind::Prelude
        } else {
            crate::session::DepKind::Declared
        };
        let mut records = BTreeMap::new();
        for m in dep_cp.pkg.files.modules() {
            records.insert(
                dep_cp.pkg.files.key(m).into(),
                dep_cp.pkg.modules.record(m).into(),
            );
        }
        Some(super::BoundDep {
            exports,
            origin: dep_spec,
            node: j,
            records,
            kind,
        })
    }

    /// The compile pass: compile every collected node in topological
    /// order, parking its `CompiledPkg` on the node. Stops at the first
    /// failure; the diags say why.
    pub(super) fn compile_all(
        &mut self,
        root: &Spec,
        names: &mut Interner,
        types: &mut Types,
        program: &mut ProgramBuild,
    ) {
        for i in 0..self.graph.node_count() {
            let Some(node) = self.graph.collected_at(i) else {
                continue;
            };
            let pkg = node.pkg;
            let spec = pkg.spec.clone();
            let label = self.table.label(&spec).into_owned();
            let imports = match super::walk::resolve_imports(
                self.table,
                &self.graph,
                self.graph.collected_at(i).expect("node is collected"),
                root,
                names,
                &mut self.diags,
            ) {
                Ok(u) => u,
                Err(()) => return,
            };
            let deps_idx = self
                .graph
                .collected_at(i)
                .expect("node is collected")
                .deps
                .clone();
            // THE BOUND-DEP SET RULE (one place): the unit receives one
            // BoundDep per direct graph dep, plus the transitive nodes
            // its resolved leaves target and the namespace origins
            // reached from those/direct deps' namespace rows — binding
            // reads the origins beside the declared deps.
            let origin_idx = bound_dep_origins(&self.graph, &deps_idx, &imports);
            let mut bound: Vec<super::BoundDep> = Vec::new();
            for j in deps_idx {
                let Some(d) = self.bound_dep(j) else {
                    return;
                };
                bound.push(d);
            }
            let mut origins: Vec<super::BoundDep> = Vec::new();
            for j in origin_idx {
                let Some(d) = self.bound_dep(j) else {
                    return;
                };
                origins.push(d);
            }
            let inputs = super::CompileInputs {
                deps: bound,
                origins,
                imports,
            };
            let out = crate::pkg::compile(pkg, names, inputs, self, types, program);
            if !self.diags.is_empty() {
                return;
            }
            if !out.diags.is_empty() {
                self.diags.extend(label_diags(out.diags, &label));
                return;
            }
            let cp = CompiledPkg {
                pkg,
                scope: out.scope,
                exports: out.exports,
            };
            self.graph.put_node(i, Node::Compiled(Box::new(cp)));
        }
    }

    /// Assemble the answer: the ONE program, out of the ONE table and
    /// the ONE sink. The vtable rows grow to the final slot count, the
    /// declared pairs sort, the mint registry drains once — then the
    /// declared-fill completeness check and the ids proof run, and the
    /// program finishes. Either proof's failure is a compile
    /// diagnostic (the old link errors, minus the `link: ` prefix and
    /// the *"recompile the unit"* tail): the diags ARE the report and
    /// the program is `None`.
    pub(super) fn finish(
        mut self,
        root: &Spec,
        types: Types,
        mut program: ProgramBuild,
    ) -> super::GraphOutput {
        // a diagnostic stops the walk: the diags ARE the report and no
        // program lands (one diagnostic list, one exit)
        if !self.diags.is_empty() {
            return super::GraphOutput {
                diags: self.diags,
                program: None,
            };
        }
        let mut types = types;
        // every vtable row grows to the final slot count — the shape
        // the wire decode rebuilds, so encode → decode round-trips the
        // table exactly
        let total_slots: u32 = types.ifaces().iter().map(|t| t.methods.len() as u32).sum();
        types.grow_vtables(total_slots);
        // the declared pairs: sorted and deduped — the wire and the
        // pack must be byte-deterministic for the same source
        types.sort_type_impls();
        // the mint registry is drained once, by the walk: the
        // engine-minted async rows and their yield-slot fills
        let mint = types.mint_registry().clone();
        let (async_rows, yield_rows) = mint.drain(types.table());
        types.set_yield_slots(yield_rows);
        let slots = types.iface_slots();
        // the program's tables move in
        let (table, ifaces, type_impls, vtables, disposal, yield_slot) = types.into_parts();
        let mut p = Program {
            // the rendered trace label is the USER's program (the entry
            // package), never the first post-order dependency
            name: self.table.label(root).into_owned(),
            types: table,
            ifaces,
            iface_slots: slots,
            type_impls,
            vtables,
            disposal_impls: disposal,
            async_rows,
            yield_slot,
            type_repr: Vec::new(),
            ref_regs: Vec::new(),
            data_ref_fields: Vec::new(),
            op_tags: Vec::new(),
            consts: program.take_consts(),
            funcs: program.take_funcs(),
            offers: program.take_offers(),
        };
        // the declared-fill law's completeness check: every declared
        // (type × interface) pair answers EVERY slot of that interface.
        // The fill is declaration-driven (`build_vtables` walks the
        // same pairs), so a `None` slot under a surviving pair is drift
        // between the declaration and the fill — it dies here at the
        // walk's finish, loudly, never at the first dispatch.
        for &(ty, iface) in &p.type_impls {
            for (slot, &(row, _)) in p.iface_slots.iter().enumerate() {
                if row != iface {
                    continue;
                }
                let filled = p
                    .vtables
                    .get(ty.as_bits() as usize)
                    .and_then(|r| r.get(slot))
                    .is_some_and(|f| f.is_some());
                if !filled {
                    let tname = if p.types.try_type_at(ty).is_some() {
                        p.type_name(ty).to_string()
                    } else {
                        format!("#{ty}")
                    };
                    let iname = p
                        .ifaces
                        .get(iface as usize)
                        .map(|d| d.name.text.to_string())
                        .unwrap_or_else(|| format!("#{iface}"));
                    let mname = p
                        .iface_slots
                        .get(slot)
                        .and_then(|&(_, m)| {
                            p.ifaces.get(iface as usize).and_then(|d| {
                                d.methods.get(m as usize).map(|mm| mm.name.text.as_ref())
                            })
                        })
                        .unwrap_or("?");
                    let diags = &mut self.diags;
                    diags.push(Diag::new(
                        Span::new(0, 0),
                        format!(
                            "declared `{tname}` as `{iname}`, but the fill for member `{mname}` (slot {slot}) is missing — the fill and the declaration must agree"
                        ),
                    ));
                    return super::GraphOutput {
                        diags: std::mem::take(diags),
                        program: None,
                    };
                }
            }
        }
        // the final-id law's proof: no type id the program carries
        // names no row. The first survivor names its site — the row
        // family that must ride the table. It dies here at the walk's
        // finish, loudly, never at first dispatch.
        if let Some((site, id)) = p.unsettled_id() {
            self.diags.push(Diag::new(
                Span::new(0, 0),
                format!("{site} carries type id {id}, which names no row"),
            ));
            return super::GraphOutput {
                diags: self.diags,
                program: None,
            };
        }
        // the program is the executable artifact — finish it here, at
        // the walk's end (the machine's tables, computed once)
        p.finish();
        super::GraphOutput {
            diags: self.diags,
            program: Some(p),
        }
    }
}
