//! The graph's emission: one instantiation met by a consumer is emitted
//! beside its owner, where it is met. The owner's name world is parked
//! on its node (`CompiledPkg`); the unit carries the instantiated rows
//! and bodies and follows its owner in link order.

use std::collections::{BTreeMap, HashMap};

use rut_ast::lexer::diag::Diag;
use rut_ast::lexer::span::Span;
use rut_ir::program::{canon, Canon, InstKey, Program};
use rut_ir::types::{RutType, TyKind, TypeId};
use rut_ir::{IdentId, Interner, ScopeId};

use crate::identity::Spec;
use crate::pkg::build::Build;
use crate::pkg::state::{EmittedRows, FnKey, Inst, TcResult, TyEmitter, Types};
use crate::session::files::ModuleFileSpan;

use super::program::{CompiledPkg, Node, ProgramGraph};

/// The raw answer of a type-row ask: the row, its carried blocks and its
/// interface descriptor table.
type AskedRow = (
    TypeId,
    Vec<(ScopeId, Vec<RutType>)>,
    Vec<rut_ir::program::IfaceDesc>,
);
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

/// What crosses from the consumer's `Types` into the unit's table.
pub(crate) struct Carried {
    pub(crate) rows: Vec<(ScopeId, Vec<RutType>)>,
    pub(crate) impls: Vec<(Canon, IdentId, Vec<Canon>)>,
    ifaces: Vec<rut_ir::program::IfaceDesc>,
    names: Vec<(Canon, Spec)>,
}

impl Carried {
    fn of(consumer: &Types, inst: &Instantiation) -> Carried {
        let rows = reachable_blocks(consumer, &inst.args);
        let mut names = Vec::new();
        for (s, block) in &rows {
            for (l, _) in block.iter().enumerate() {
                let id = TypeId::pack(*s, l as u32);
                let key = canon(consumer.table(), id);
                names.push((key, consumer.spec().clone()));
            }
        }
        let mut impls = Vec::new();
        for &(ty, iface_id) in consumer.type_impls() {
            let Some(desc) = consumer.ifaces().get(iface_id as usize) else {
                continue;
            };
            impls.push((
                canon(consumer.table(), ty),
                desc.base,
                desc.args
                    .iter()
                    .map(|&a| canon(consumer.table(), a))
                    .collect(),
            ));
        }
        Carried {
            rows,
            impls,
            ifaces: consumer.ifaces().to_vec(),
            names,
        }
    }
}

/// The rows the arguments reach, as dense padded blocks per scope (nil
/// shells fill gaps) — the crossing door places them at their exact
/// `(scope, local)` addresses.
fn reachable_blocks(consumer: &Types, args: &[TypeId]) -> Vec<(ScopeId, Vec<RutType>)> {
    let table = consumer.table();
    let mut scopes: BTreeMap<ScopeId, ()> = BTreeMap::new();
    let mut seen: std::collections::HashSet<TypeId> = std::collections::HashSet::new();
    let mut stack: Vec<TypeId> = args.to_vec();
    while let Some(id) = stack.pop() {
        let s = id.scope_id();
        if s == rut_ir::BOOT_SCOPE {
            continue;
        }
        if !seen.insert(id) {
            continue;
        }
        let Some(row) = table.try_type_at(id) else {
            continue;
        };
        if scopes.insert(s, ()).is_none() {
            // the whole block crosses: walk every row it carries so the
            // the set of scopes includes what those rows reference
            if let Some(block) = table.blocks.get(s as usize).and_then(|b| b.as_ref()) {
                for l in 0..block.rows.len() as u32 {
                    stack.push(TypeId::pack(s, l));
                }
            }
        }
        if let Some(inst) = &row.inst {
            stack.push(inst.base);
            stack.extend(inst.args.iter().copied());
        }
        match &row.kind {
            TyKind::Array { elem } | TyKind::Opt { elem } => stack.push(*elem),
            TyKind::Map { key, val } => {
                stack.push(*key);
                stack.push(*val);
            }
            TyKind::Struct { fields } | TyKind::AsyncFrame { fields, .. } => {
                for f in fields {
                    stack.push(f.ty);
                }
            }
            TyKind::Fn { params, ret } => {
                stack.extend_from_slice(params);
                stack.push(*ret);
            }
            TyKind::IfaceObj { args, .. } => {
                stack.extend_from_slice(args);
            }
            _ => {}
        }
    }
    scopes
        .into_keys()
        .filter_map(|s| {
            consumer
                .table()
                .blocks
                .get(s as usize)
                .and_then(|b| b.as_ref())
                .map(|b| (s, b.rows.clone()))
        })
        .collect()
}

/// The answer to an instantiation's type-row ask.
pub(crate) struct EmittedTy {
    pub(crate) ty: TypeId,
    pub(crate) rows: Vec<(ScopeId, Vec<RutType>)>,
    pub(crate) ifaces: Vec<rut_ir::program::IfaceDesc>,
}

/// Where a call to an emitted body aims.
#[derive(Clone, Copy, Debug)]
pub(crate) struct EmittedFn {
    pub(crate) scope_id: ScopeId,
    pub(crate) fid: u32,
}

/// A unit the graph keeps on its owner's node: one per owner, grown as
/// instantiations are met; assembled when the walk finishes.
pub(crate) struct Emitted {
    pub(crate) owner: Spec,
    pub(crate) scope_id: ScopeId,
    pub(crate) program: Program,
}

/// The live state of one emitted unit while the walk compiles: the
/// owner's name world is borrowed from the owner node, the unit's own
/// rows and sink are here.
pub(crate) struct UnitState<'a> {
    pub(crate) owner: Spec,
    pub(crate) scope_id: ScopeId,
    pub(crate) types: Types<'a>,
    pub(crate) build: Build<'a>,
}

/// The one capability a package compile holds on the graph.
pub(crate) struct Emitter<'a> {
    graph: ProgramGraph<'a>,
    emitting: Vec<InstKey>,
    diags: Vec<Diag>,
    table: &'a crate::session::PackageTable,
    emitted_types: HashMap<InstKey, TypeId>,
    emitted_fns: HashMap<InstKey, EmittedFn>,
    next_scope: ScopeId,
    active_labels: HashMap<(String, IdentId), String>,
}

impl<'a> Emitter<'a> {
    pub(super) fn new(
        graph: ProgramGraph<'a>,
        emitting: Vec<InstKey>,
        diags: Vec<Diag>,
        table: &'a crate::session::PackageTable,
    ) -> Emitter<'a> {
        let next_scope = graph.next_scope();
        Emitter {
            graph,
            emitting,
            diags,
            table,
            emitted_types: HashMap::new(),
            emitted_fns: HashMap::new(),
            next_scope,
            active_labels: HashMap::new(),
        }
    }

    fn alloc_scope(&mut self, owner_label: &str) -> TcResult<ScopeId> {
        if u32::from(self.next_scope) >= rut_ir::id::MAX_SCOPE {
            self.diags.push(Diag::new(
                Span::new(0, 0),
                format!(
                    "the module graph exceeds the scope budget ({}) — `{owner_label}` loads past it",
                    rut_ir::id::MAX_SCOPE
                ),
            ));
            return Err(());
        }
        let s = self.next_scope;
        self.next_scope += 1;
        Ok(s)
    }

    /// The one type-row ask (Law 5): one row per key `(owner, decl,
    /// canon(args))`. The owner's own row answers if the owner met it
    /// first; otherwise the unit beside the owner lays it. Compiles no
    /// body.
    pub(crate) fn instantiate(
        &mut self,
        names: &mut Interner,
        consumer: &Types,
        owner: &Spec,
        decl: IdentId,
        args: Vec<TypeId>,
    ) -> TcResult<EmittedTy> {
        let key = InstKey {
            owner: owner.to_string().into(),
            decl,
            args: args.iter().map(|&a| canon(consumer.table(), a)).collect(),
            methods: Vec::new(),
            is_fn: false,
        };
        if let Some(&ty) = self.emitted_types.get(&key) {
            let rows = self.rows_for_ty(owner, ty, consumer);
            let ifaces = self.ifaces_for_ty(owner, ty);
            return Ok(EmittedTy { ty, rows, ifaces });
        }
        let inst = Instantiation {
            owner: owner.clone(),
            decl,
            args: args.clone(),
            methods: Vec::new(),
            is_fn: false,
        };
        let carried = Carried::of(consumer, &inst);
        let Some((idx, mut node)) = self.graph.take_compiled(owner) else {
            return Err(());
        };
        let result = (|| -> TcResult<AskedRow> {
            let (mut unit, trans) = if let Some(unit) = node.units.pop() {
                let mut unit = unit;
                let trans = unit
                    .types
                    .take_in_from(carried.rows.clone(), &carried.ifaces);
                absorb_carried_consumer(&mut unit.types, &carried);
                (unit, trans)
            } else {
                let owner_label = self.table.label(owner).into_owned();
                let unit_scope = self.alloc_scope(&owner_label)?;
                let pkg = node.pkg;
                let mut types =
                    Types::for_unit(pkg, &node.program, &node.parked, unit_scope, names);
                let trans = types.take_in_from(carried.rows.clone(), &carried.ifaces);
                absorb_carried_consumer(&mut types, &carried);
                let mut build = Build::new(&pkg.files);
                build.copy_host_sigs_from(&node.parked_build);
                (
                    UnitState {
                        owner: owner.clone(),
                        scope_id: unit_scope,
                        types,
                        build,
                    },
                    trans,
                )
            };
            let mapped_args: Vec<TypeId> = inst
                .args
                .iter()
                .map(|&a| trans.get(&a).copied().unwrap_or(a))
                .collect();
            let struct_arity = node
                .scope
                .find_data(inst.decl)
                .map(|d| d.generics.len())
                .unwrap_or(0);
            let row_args: Vec<TypeId> = mapped_args
                .iter()
                .take(struct_arity.min(mapped_args.len()))
                .copied()
                .collect();
            let ty = unit.types.instantiate_local(
                &node.scope,
                &mut unit.build,
                names,
                self,
                inst.decl,
                row_args,
                ModuleFileSpan::NONE,
                false,
            );
            if !unit.build.diags().is_empty() {
                let label = self.table.label(owner).into_owned();
                self.diags
                    .extend(label_diags(unit.build.take_diags(), &label));
                return Err(());
            }
            let rows = rows_for_consumer(consumer, unit.types.table(), Some(unit.scope_id));
            let ifaces = unit.types.ifaces().to_vec();
            node.units.push(unit);
            Ok((ty, rows, ifaces))
        })();
        self.graph.put_compiled(idx, node);
        match result {
            Ok((ty, rows, ifaces)) => {
                self.emitted_types.insert(key, ty);
                Ok(EmittedTy { ty, rows, ifaces })
            }
            Err(()) => Err(()),
        }
    }

    /// Emit the body of an instantiation now, in its owner's parked name
    /// world, into the owner's unit. A second call with the same key
    /// answers the first; a key already on the emission stack is a cycle.
    pub(crate) fn emit(
        &mut self,
        names: &mut Interner,
        consumer: &Types,
        inst: &Instantiation,
    ) -> TcResult<EmittedFn> {
        let key = crate::graph::inst_key_canon(consumer, inst);
        if let Some(&target) = self.emitted_fns.get(&key) {
            return Ok(target);
        }
        if self.emitting.iter().any(|k| {
            k.owner == key.owner
                && k.decl == key.decl
                && k.methods == key.methods
                && k.is_fn == key.is_fn
        }) {
            self.diags.push(self.cycle_diag(inst));
            return Err(());
        }
        self.emitting.push(key.clone());
        let carried = Carried::of(consumer, inst);
        let result = self.compile_body(names, inst, carried);
        self.emitting.pop();
        match result {
            Ok(target) => {
                self.emitted_fns.insert(key, target);
                Ok(target)
            }
            Err(()) => Err(()),
        }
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

    /// Compile one body into its owner's unit: ensure the unit, place the
    /// row, build the wanted body's `Inst`, drain through `bodies::run`.
    fn compile_body(
        &mut self,
        names: &mut Interner,
        inst: &Instantiation,
        carried: Carried,
    ) -> TcResult<EmittedFn> {
        let owner = inst.owner.clone();
        let Some((idx, mut node)) = self.graph.take_compiled(&owner) else {
            return Err(());
        };
        let owner_label = self.table.label(&owner).into_owned();
        let decl_label = node.scope.any_text(&node.parked, inst.decl);
        let this_label = if inst.is_fn {
            node.scope.fn_text(inst.decl)
        } else {
            node.scope.type_text(inst.decl, &node.parked)
        };
        let decl_label = if this_label.is_empty() {
            decl_label
        } else {
            this_label
        };
        self.active_labels
            .insert((owner.to_string(), inst.decl), decl_label.clone());
        let result = (|| -> TcResult<EmittedFn> {
            let (mut unit, trans) = if let Some(unit) = node.units.pop() {
                let mut unit = unit;
                let trans = unit
                    .types
                    .take_in_from(carried.rows.clone(), &carried.ifaces);
                absorb_carried_consumer(&mut unit.types, &carried);
                (unit, trans)
            } else {
                let unit_scope = self.alloc_scope(&owner_label)?;
                let pkg = node.pkg;
                let mut types =
                    Types::for_unit(pkg, &node.program, &node.parked, unit_scope, names);
                let trans = types.take_in_from(carried.rows.clone(), &carried.ifaces);
                absorb_carried_consumer(&mut types, &carried);
                let mut build = Build::new(&pkg.files);
                build.copy_host_sigs_from(&node.parked_build);
                (
                    UnitState {
                        owner: owner.clone(),
                        scope_id: unit_scope,
                        types,
                        build,
                    },
                    trans,
                )
            };
            let args: Vec<TypeId> = inst
                .args
                .iter()
                .map(|&a| trans.get(&a).copied().unwrap_or(a))
                .collect();
            let scope = &node.scope;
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
                unit.types.instantiate_local(
                    scope,
                    &mut unit.build,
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
                let fname = scope.any_label(&unit.types, inst.decl);
                roots.push(Inst {
                    key: FnKey::Free(fname),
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
                    let Some((mname, mnode)) = d.methods.iter().find(|(n, _)| n.id == mid) else {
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
                        key: FnKey::Method {
                            data: scope.any_label(&unit.types, inst.decl),
                            name: scope.any_label(&unit.types, mname.id),
                        },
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
            crate::pkg::bodies::run(scope, names, self, &mut unit.types, &mut unit.build, roots)?;
            if !unit.build.diags().is_empty() {
                self.diags
                    .extend(label_diags(unit.build.take_diags(), &owner_label));
                return Err(());
            }
            let Some(fid) = unit.build.fid_of(&primary) else {
                return Err(());
            };
            let target = EmittedFn {
                scope_id: unit.scope_id,
                fid,
            };
            node.units.push(unit);
            Ok(target)
        })();
        self.active_labels.remove(&(owner.to_string(), inst.decl));
        self.graph.put_compiled(idx, node);
        result
    }

    /// The interface descriptors of the table that owns `ty`.
    fn ifaces_for_ty(&self, owner: &Spec, ty: TypeId) -> Vec<rut_ir::program::IfaceDesc> {
        let Some((_, node)) = self.graph.find_compiled(owner) else {
            return Vec::new();
        };
        if let Some(unit) = node.units.iter().find(|u| u.scope_id == ty.scope_id()) {
            if ty.scope_id() == unit.scope_id {
                return unit.types.ifaces().to_vec();
            }
        }
        if let Some(unit) = node
            .units
            .iter()
            .find(|u| u.types.table().try_type_at(ty).is_some())
        {
            return unit.types.ifaces().to_vec();
        }
        node.parked.ifaces().to_vec()
    }

    /// The rows the consumer cannot read yet for an already-laid row.
    fn rows_for_ty(
        &self,
        owner: &Spec,
        ty: TypeId,
        consumer: &Types,
    ) -> Vec<(ScopeId, Vec<RutType>)> {
        let Some((_, node)) = self.graph.find_compiled(owner) else {
            return Vec::new();
        };
        if let Some(unit) = node.units.iter().find(|u| u.scope_id == ty.scope_id()) {
            if ty.scope_id() == unit.scope_id {
                return rows_for_consumer(consumer, unit.types.table(), Some(unit.scope_id));
            }
        }
        let source = if node.program.types.try_type_at(ty).is_some() {
            &node.program.types
        } else if let Some(unit) = node
            .units
            .iter()
            .find(|u| u.types.table().try_type_at(ty).is_some())
        {
            unit.types.table()
        } else {
            &node.program.types
        };
        rows_for_consumer(consumer, source, Some(ty.scope_id()))
    }
}

impl<'a> TyEmitter for Emitter<'a> {
    fn ask_ty(
        &mut self,
        names: &mut Interner,
        consumer: &Types<'_>,
        owner: &Spec,
        decl: IdentId,
        args: Vec<TypeId>,
    ) -> TcResult<EmittedRows> {
        self.instantiate(names, consumer, owner, decl, args)
            .map(|e| EmittedRows {
                ty: e.ty,
                rows: e.rows,
                ifaces: e.ifaces,
            })
    }
}

impl<'a> Emitter<'a> {
    /// The compile pass: compile every collected node in topological
    /// order, parking its `CompiledPkg` on the node. Stops at the first
    /// failure; the diags say why.
    pub(super) fn compile_all(&mut self, root: &Spec, names: &mut Interner) {
        for i in 0..self.graph.node_count() {
            let Some(node) = self.graph.collected_at(i) else {
                continue;
            };
            let pkg = node.pkg;
            let scope = node.scope;
            let spec = pkg.spec.clone();
            let label = self.table.label(&spec).into_owned();
            if !pkg.modules.is_flat() {
                for p in crate::mods::check_modules(&label, pkg) {
                    self.diags.push(Diag::new(Span::new(0, 0), p));
                }
            }
            let uses = match super::walk::resolve_uses(
                self.table,
                &self.graph,
                self.graph.collected_at(i).expect("node is collected"),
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
            let mut bound: Vec<super::BoundDep> = Vec::new();
            for j in deps_idx {
                let Some(dep_cp) = self.graph.compiled_at(j) else {
                    return;
                };
                let dep_spec = dep_cp.pkg.spec.clone();
                let dep_scope = dep_cp.scope_id;
                let exports = dep_cp.program.exports.clone();
                let head = self.dep_head_id(i, j, &spec, &dep_spec, root, names);
                let kind = if self.table.prelude().is_some_and(|p| p.spec == dep_spec) {
                    crate::session::DepKind::Prelude
                } else {
                    crate::session::DepKind::Declared
                };
                bound.push(super::BoundDep {
                    scope_id: dep_scope,
                    exports,
                    origin: dep_spec,
                    head,
                    kind,
                });
            }
            let inputs = super::CompileInputs { deps: bound, uses };
            let out = crate::pkg::compile(pkg, scope, names, inputs, self);
            if !self.diags.is_empty() {
                if !out.diags.is_empty() {
                    self.diags.extend(label_diags(out.diags, &label));
                }
                return;
            }
            if !out.diags.is_empty() || out.program.is_none() {
                self.diags.extend(label_diags(out.diags, &label));
                if out.program.is_none() && self.diags.is_empty() {
                    self.diags.push(Diag::new(
                        Span::new(0, 0),
                        format!("module `{label}` produced no program"),
                    ));
                }
                return;
            }
            let program = out.program.expect("checked above");
            self.absorb_owner(&spec, &out.parked);
            let cp = CompiledPkg {
                pkg,
                scope_id: scope,
                scope: out.scope,
                program,
                parked: out.parked,
                parked_build: out.parked_build,
                units: Vec::new(),
            };
            self.graph.put_node(i, Node::Compiled(Box::new(cp)));
        }
    }

    fn absorb_owner(&mut self, spec: &Spec, parked: &Types<'_>) {
        for (decl, args, ty) in parked.local_insts() {
            let key = InstKey {
                owner: spec.to_string().into(),
                decl,
                args: args.iter().map(|&a| canon(parked.table(), a)).collect(),
                methods: Vec::new(),
                is_fn: false,
            };
            self.emitted_types.entry(key).or_insert(ty);
        }
    }

    fn dep_head_id(
        &mut self,
        node_idx: usize,
        dep_idx: usize,
        spec: &Spec,
        dep_spec: &Spec,
        root: &Spec,
        names: &mut Interner,
    ) -> IdentId {
        let node = self.graph.collected_at(node_idx).expect("collected");
        let files = &node.pkg.files;
        for site in &node.uses {
            if let super::Head::Dep(i) = &site.head {
                if *i == dep_idx {
                    let ast = files.ast(site.node.file);
                    let un = site.node.value.get(ast);
                    return un.path[0].ident;
                }
            }
        }
        if let Some(prelude) = self.table.prelude() {
            if prelude.spec == *dep_spec {
                let name = prelude.spec.pkg().to_string();
                return match names.lookup(&name) {
                    Some(id) => id,
                    None => names.intern(&name),
                };
            }
        }
        let mut spelling = None;
        for key in node.pkg.manifest.deps.keys() {
            if let Ok(r) = self.table.resolve_use(spec, key, root) {
                if r.pkg.spec == *dep_spec {
                    spelling = Some(key.clone());
                    break;
                }
            }
        }
        let text = spelling.expect("a site-less dependency is a declared tree or the prelude");
        match names.lookup(&text) {
            Some(id) => id,
            None => names.intern(&text),
        }
    }

    /// Assemble the answer: each compiled package's program and the
    /// units on its node, in topological order. Each unit settles its
    /// vtables and disposal rows from its live types before assembly.
    pub(super) fn finish(mut self, names: &mut Interner) -> super::Graph {
        let mut pkgs: Vec<(Spec, Program)> = Vec::new();
        let mut emitted: Vec<Emitted> = Vec::new();
        for i in 0..self.graph.node_count() {
            let Some(Node::Compiled(cp)) = self.graph.take_node(i) else {
                continue;
            };
            let cp = *cp;
            let spec = cp.pkg.spec.clone();
            let program = cp.program;
            for mut unit in cp.units {
                let owner_label = self.table.label(&unit.owner).into_owned();
                let vtables = match crate::pkg::mono::build_vtables(
                    &cp.scope,
                    names,
                    &mut self,
                    &mut unit.types,
                    &mut unit.build,
                ) {
                    Ok(v) => v,
                    Err(()) => {
                        self.diags
                            .extend(label_diags(unit.build.take_diags(), &owner_label));
                        continue;
                    }
                };
                let disposal =
                    crate::pkg::mono::disposal_impls(&cp.scope, &mut unit.types, &unit.build);
                let slots = unit.types.iface_slots();
                let mut build = unit.build;
                crate::pkg::assemble::resolve_positions(&cp.pkg.files, &mut build);
                let mut p = crate::pkg::assemble::program(
                    cp.pkg,
                    unit.scope_id,
                    &cp.scope,
                    &mut unit.types,
                    &mut build,
                    crate::pkg::assemble::Shell {
                        exports: rut_ir::program::ModuleExports::default(),
                        offers: Vec::new(),
                        vtables,
                        disposal,
                        slots,
                    },
                );
                // one program per module name in the link: the unit
                // sits beside its owner, distinct from it. The plan's
                // "Program.name is the owner's label" is superseded by
                // link's duplicate-module check (`link.rs`); diagnostics
                // still render in the owner's files via `label_diags`
                p.name = format!("{}#unit@{}", cp.pkg.spec, unit.scope_id);
                emitted.push(Emitted {
                    owner: unit.owner,
                    scope_id: unit.scope_id,
                    program: p,
                });
            }
            pkgs.push((spec, program));
        }
        super::Graph {
            pkgs,
            emitted,
            diags: self.diags,
        }
    }
}

fn absorb_carried_consumer(types: &mut Types, carried: &Carried) {
    for (key, spec) in &carried.names {
        types.carry_name(key.clone(), spec.clone());
    }
    for (ty_key, base, args) in &carried.impls {
        let pos = types.ifaces().iter().position(|d| {
            d.base == *base
                && d.args
                    .iter()
                    .map(|&a| canon(types.table(), a))
                    .collect::<Vec<_>>()
                    == *args
        });
        if let Some(i) = pos {
            types.carry_impl(ty_key.clone(), i as u32);
        }
    }
}

fn rows_for_consumer(
    consumer: &Types,
    source: &rut_ir::types::TypeTable,
    force_scope: Option<ScopeId>,
) -> Vec<(ScopeId, Vec<RutType>)> {
    let mut out = Vec::new();
    for (s, block) in source.blocks.iter().enumerate() {
        if s == rut_ir::BOOT_SCOPE as usize {
            continue;
        }
        let Some(b) = block else { continue };
        if b.rows.is_empty() {
            continue;
        }
        let s = s as ScopeId;
        let existing = consumer
            .table()
            .blocks
            .get(s as usize)
            .and_then(|b| b.as_ref());
        match existing {
            None => out.push((s, b.rows.clone())),
            Some(ex) => {
                if (ex.rows.len() < b.rows.len() && ex.rows[..] == b.rows[..ex.rows.len()])
                    || (force_scope == Some(s) && ex.rows != b.rows)
                {
                    out.push((s, b.rows.clone()));
                }
            }
        }
    }
    out
}
