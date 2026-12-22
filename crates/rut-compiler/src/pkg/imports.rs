//! The unit's `use` statements, indexed once, and the deps' export rows
//! bound into the checker per `(file, leaf)`.
use crate::session::files::{ModuleFileId, ModuleFileSpan};
use rut_ir::types::{TyKind, TypeId};
use rut_ir::{sym, IdentId};

use crate::filed::InFile;
use crate::identity::Spec;
use crate::module_tree::ModuleId;
use crate::pkg::state::{Ctx, Site, TcResult};
use crate::pkg::uses::{UseIndex, UseLeaf};
use crate::session::DepKind;

use super::PkgCompiler;
use super::{BoundDep, LinkInputs};
use crate::pkg::state::gate_msg;

/// The dep-module tree's path walker: segments keyed by the CONSUMER's
/// ids — only a segment the source spells can be walked (text → id on
/// the session's table, then this unit's own tree) — then the member
/// row is laid.
fn insert(
    ctx: &Ctx,
    tree: &mut crate::pkg::state::DepMod,
    path: &[&str],
    lay: impl FnOnce(&mut crate::pkg::state::DepMod),
) {
    let mut m = tree;
    for seg in path {
        let Some(id) = ctx.lookup_name(seg) else {
            return; // a segment this unit never spelled —
        }; // unwalkable here, the row stays unreachable
        m = m.children.entry(id).or_default();
    }
    lay(m);
}

/// The async-gap message (plan10 phase 3): the exports carry the
/// real `is_async` now, so a plain `pub async fn` crosses — its start
/// wrapper rides the row and the importer calls it like any used fn.
/// What still binds nothing is the GENERIC async fn (the weave refuses
/// generics, so no row materializes) — the one spelling of the gap.
fn pub_async_gap(name: &str) -> String {
    format!("`{name}` is a generic `pub async fn` — generic async fns do not cross packages yet")
}

/// The use-line must-bind message for one unbound leaf. `module` is
/// the dep module the leaf validates against (`""` = the dep's root);
/// `row` is the dep's decl row for the name when the dep's decl text
/// rides the mount — `None` when it does not (a compiled dep's decls
/// ride its binary), and the bare law speaks.
fn unbound_use_msg(
    leaf: &str,
    head: &str,
    module: &str,
    row: Option<&crate::mods::DeclRow>,
) -> String {
    match row {
        // the row exists and does not cross: the `pub` fix names itself
        Some(d) if d.vis != rut_ast::Vis::Pub => {
            let at = if module.is_empty() {
                head.to_string()
            } else {
                format!("{head}::{}", module.replace('/', "::"))
            };
            format!("`{leaf}` is not exported by `{at}` — mark it `pub` there")
        }
        // a `pub async fn` that crossed nowhere is the generic refusal
        // (the weave refuses generics, so the exports carried no row)
        Some(d) if d.kind == crate::mods::DeclKind::Fn && d.is_async => pub_async_gap(leaf),
        // a module `const` is not an export const: it has no export row,
        // so a `pub use` naming one refuses at the re-exporting use
        // line — the honest name for the ONE kind that stays refused
        Some(d) if d.kind == crate::mods::DeclKind::ModuleConst => format!(
            "`{leaf}` is a module const — a module const does not cross packages; \
             it binds only inside its own package"
        ),
        // everything else (a compiled dep's binary, a `pub` shape the
        // exports do not carry): the bare law
        _ => format!("`{leaf}` is not exported by `{head}` — nothing binds in this file"),
    }
}

fn respell_exported_ty(
    t: TypeId,
    own_scope: rut_ir::ScopeId,
    dep_scope: rut_ir::ScopeId,
) -> TypeId {
    if t.scope_id() == own_scope && own_scope != dep_scope {
        return TypeId::pack(dep_scope, t.local_id());
    }
    t
}

/// An export row's composed spelling for the flat binding lane
/// (`module::leaf`; a root row stays the bare leaf).
fn export_text(module: &[Box<str>], leaf: &str) -> String {
    if module.is_empty() {
        leaf.to_string()
    } else {
        let path = module
            .iter()
            .map(|s| s.as_ref())
            .collect::<Vec<_>>()
            .join("::");
        format!("{path}::{leaf}")
    }
}

/// The declaring package of a carried export row: the row's own owner
/// text (a re-export names the unit that compiled the template — a
/// mount key this session's own lay spelled), else the exporter's.
fn carried_owner(row: Option<&str>, origin: &Spec) -> Spec {
    row.map_or_else(
        || origin.clone(),
        |text| Spec::parse(text).expect("a mount key the exporter's own lay spelled"),
    )
}

/// What binding the deps produced, besides the checker's own tables.
pub(crate) struct Bound {
    /// every `(file, leaf)` a binding loop inserted — the must-bind ledger
    pub(crate) sites: std::collections::HashSet<(ModuleId, IdentId)>,
    /// the `pub use` re-export rows by kind (sorted and deduped at the lay)
    pub(crate) reexports: Reexports,
}

/// The `pub use` re-export rows of every kind — one per (importing
/// file's mod path, bound leaf). A row carries the DECLARING unit's
/// identity (the fn's `(scope, local)`, the type's scope + local, the
/// generic's owner), never the re-exporter's, so a chain of re-exports
/// collapses to the original spelling. Each vector is sorted by (file,
/// leaf text) before it is laid: the pack's bytes must not depend on
/// the dep iteration order.
#[derive(Default)]
pub(crate) struct Reexports {
    /// (importing file's mod path, the bound name, ty, bits) — laid
    /// onto the unit's own exports after the binding passes (spelled
    /// mod-qualified, like every module row)
    pub(crate) consts: Vec<(ModuleId, rut_ir::Name, TypeId, u64)>,
    pub(crate) fns: Vec<(ModuleId, IdentId, rut_ir::program::ExportedFn)>,
    pub(crate) generic_fns: Vec<(ModuleId, IdentId, rut_ir::program::ExportedGenericFn)>,
    pub(crate) types: Vec<(ModuleId, IdentId, rut_ir::program::ExportedType)>,
    /// a re-exported struct carries its DECLARING unit's inherent rows
    /// too — the methods are part of the type's usable surface (a
    /// consumer's declared conformance and method calls read them),
    /// and their `local`s name the declaring unit's fns exactly like
    /// the type row
    pub(crate) inherents: Vec<(ModuleId, IdentId, rut_ir::program::ExportedInherent)>,
}

/// One dep beside what the binder derived from it once.
struct LinkedDep<'d> {
    input: &'d BoundDep,
    /// exporter iface index → this unit's
    iface_map: std::collections::HashMap<u32, u32>,
    /// the type exports' (name id, packed row id) pairs — built ONCE
    /// (the fns lane's and the dep-module lane's respell input)
    exported_types: Vec<(IdentId, TypeId)>,
    /// row id → index into the exports' `type_exports` (the inherents
    /// lane's linkage + owner reads)
    type_row_of: std::collections::HashMap<TypeId, usize>,
}

impl<'d> LinkedDep<'d> {
    /// An export row's packed row id: the row's own scope when it
    /// carries one, else the exporter's — the row id of an export,
    /// derived ONCE (the fns lane's respell, the dep-module lane's
    /// respell, the inherents lane's linkage + owner reads, and the
    /// generic template row all read it).
    fn ty_of(&self, t: &rut_ir::program::ExportedType) -> TypeId {
        TypeId::pack(t.scope.unwrap_or(self.input.scope), t.local)
    }

    /// The dep's type exports, keyed ONCE: the (name id, row id)
    /// pairs — the respell input the fns lane and the dep-module lane
    /// share — and the row id → export index map the inherents lane
    /// reads.
    fn derive_type_rows(&mut self) {
        let exported_types: Vec<(IdentId, TypeId)> = self
            .input
            .exports
            .type_exports
            .iter()
            .map(|t| (t.name.id, self.ty_of(t)))
            .collect();
        let type_row_of: std::collections::HashMap<TypeId, usize> = self
            .input
            .exports
            .type_exports
            .iter()
            .enumerate()
            .map(|(i, t)| (self.ty_of(t), i))
            .collect();
        self.exported_types = exported_types;
        self.type_row_of = type_row_of;
    }
}

impl<'a> PkgCompiler<'a> {
    /// The leaf's spelling: the name joins ITS importing file's text —
    /// the row was minted in that file's walk, and the binding lanes
    /// run outside it (the walk's file is not the row's).
    fn leaf_text(&self, b: &UseLeaf) -> String {
        let file = self
            .ctx
            .mods
            .file_of(b.file)
            .expect("the importing file is a mounted file's module");
        self.ctx
            .files
            .text(InFile::new(file, b.name.span))
            .to_string()
    }

    /// The unit's `use` statements, indexed once — the ONE walk of the
    /// use items.
    pub(super) fn index_uses(&mut self) -> UseIndex {
        // the module-file map IS the unit's artifact — every position
        // names the module file it was written in (read, never owned or
        // copied). One file at a time: the walk enters the file,
        // `ctx.spelling` answers ITS names, and `ctx.at_any` files the
        // row's span under the walk's file.
        // The dep exports' names ride ids now (R3: one session interner —
        // the ids they carry ARE this table's), so nothing re-interns. The
        // texts still feed `dep_export_leaf_texts`: the terminal-miss hint's
        // "a use statement could name it" table keys the LEAF spellings
        // (a mod-qualified row's leaf, not its composed id).
        let mut dep_export_leaf_ids: Vec<IdentId> = Vec::new();
        for dep in &self.inputs.deps {
            let exports = &dep.exports;
            for f in &exports.funcs {
                dep_export_leaf_ids.push(f.name.id);
            }
            for g in &exports.fn_generics {
                dep_export_leaf_ids.push(g.name.id);
            }
            for c in &exports.consts {
                dep_export_leaf_ids.push(c.name.id);
            }
            for t in &exports.type_exports {
                dep_export_leaf_ids.push(t.name.id);
            }
        }
        // the own-package use bindings (the intra-package import): the
        // graph validation's rows — a bare name bound by `use imp::{ X }`
        // resolves through the TARGET module's decls, in the file whose
        // `use` wrote it. (Read off the session table — the parse interned
        // it; the id is stable across every recompile of the same text.)
        for (site, name, target) in &self.inputs.own_uses {
            if let Some(id) = self.ctx.lookup_name(name) {
                self.ctx.own_uses.insert((*site, id), *target);
            }
        }
        // the own-package claims: the graph validation's rows — a leaf
        // these claim is the intra-package import, no dep head behind it
        let own_claims: std::collections::HashMap<(ModuleId, IdentId), ModuleId> = self
            .inputs
            .own_uses
            .iter()
            .filter_map(|(site, name, target)| {
                self.ctx.lookup_name(name).map(|id| ((*site, id), *target))
            })
            .collect();
        let mut rows: Vec<UseLeaf> = Vec::new();
        let mut hand_offs: Vec<UseLeaf> = Vec::new();
        // ONE walk over the AST's use items — one file at a time (the
        // walk enters the file, no tag recovers one): the pkg names
        // this unit's use statements name — a qualified head spelling
        // one of these is the cross-package door the position grammar
        // refuses; the diagnostic names the use fix — and, beside it,
        // the per-file binding rows. This is the single source of truth
        // for "which file bound what from which head": the binding
        // loops insert every dep row per (file, leaf) row instead of
        // unit-globally.
        for (i, _) in self.pkg.files.keys().enumerate() {
            self.ctx.enter(ModuleFileId(i as u32));
            let ast = self.ctx.ast();
            for it in ast.root().items(ast) {
                if let rut_ast::ItemRef::Use(uh) = it {
                    let u = uh.get(ast);
                    if let Some(head) = u.path.first() {
                        self.ctx
                            .used_pkgs
                            .insert(self.ctx.spelling(*head).to_string());
                    }
                    let (path, names) = (&u.path, &u.names);
                    let head = self.ctx.spelling(path[0]).to_string();
                    let span = self.ctx.at_any(it.any());
                    let file = self.ctx.mod_of(span);
                    let prefix_segs: Vec<&str> =
                        path[1..].iter().map(|s| self.ctx.spelling(*s)).collect();
                    let prefix = prefix_segs.join("::");
                    let dep_module = if path.len() >= 2 {
                        self.dep_decls
                            .iter()
                            .find(|d| d.head == head)
                            .and_then(|d| d.tree.walk(d.tree.root(), &prefix_segs).ok())
                    } else {
                        None
                    };
                    for n in names {
                        // the intra-package lane: the graph validation
                        // recorded these leaves in `own_uses` — they bind
                        // through the target module, never through a dep
                        // head (the row rides the index with its target;
                        // no binding loop reads it)
                        let own_target = own_claims.get(&(file, n.ident)).copied();
                        let (qualified, composed) = if path.len() >= 2 {
                            (true, format!("{prefix}::{}", self.ctx.spelling(*n)))
                        } else {
                            (false, String::new())
                        };
                        rows.push(UseLeaf {
                            name: *n,
                            file,
                            head: head.clone(),
                            qualified,
                            composed,
                            dep_module,
                            pub_use: u.vis() == rut_ast::Vis::Pub,
                            span,
                            own_target,
                        });
                    }
                }
            }
        }
        // law 3's cross-package hand-off: the graph's own-lane walk found
        // `use b::{ f }` where `b` (a module of this package) re-exports a
        // DEPENDENCY's `f`. The row's path is the target's exporting
        // spelling — head = the dependency, interior = the walked module,
        // leaf = the name — so the binding is a use of THIS file against the
        // dependency's export row (nothing chases a path across the
        // boundary). The synthetic row shares the consumer's own
        // `(file, leaf)` site: the must-bind ledger already covers it, and a
        // `pub use` here re-exports the dependency's row in turn.
        for (file, leaf, path) in &self.inputs.foreign_uses {
            if path.len() < 2 {
                continue;
            }
            let head = &path[0];
            let interior = &path[1..path.len() - 1];
            let Some(id) = self.ctx.lookup_name(leaf) else {
                continue;
            };
            let all = || {
                rows.iter()
                    .filter(|b| b.own_target.is_none())
                    .chain(hand_offs.iter())
            };
            let Some(orig) = all().find(|b| b.file == *file && b.name.ident == id) else {
                continue;
            };
            let (qualified, composed) = if interior.is_empty() {
                (false, String::new())
            } else {
                (true, format!("{}::{leaf}", interior.join("::")))
            };
            let segs: Vec<&str> = interior.iter().map(String::as_str).collect();
            let dep_module = if interior.is_empty() {
                None
            } else {
                self.dep_decls
                    .iter()
                    .find(|d| d.head == *head)
                    .and_then(|d| d.tree.walk(d.tree.root(), &segs).ok())
            };
            if all().any(|b| b.file == *file && b.head == *head && b.name.ident == id) {
                continue;
            }
            hand_offs.push(UseLeaf {
                name: orig.name,
                file: *file,
                head: head.clone(),
                qualified,
                composed,
                dep_module,
                pub_use: orig.pub_use,
                span: orig.span,
                own_target: None,
            });
        }
        // the value-lane names the mounted dep exports carry — the
        // terminal-miss hint's table: a miss on one of these names the
        // exact fix ("no `use` statement names it") instead of a plain
        // unknown-name. Only ids already in the table record (the leaf the
        // source spelled — no new interns).
        for id in dep_export_leaf_ids {
            self.ctx.dep_exports.insert(id);
        }
        // the binding gate: the names this module's `use` statements
        // wrote — the index's source leaves, own claims included
        self.ctx.used.extend(rows.iter().map(|r| r.name.ident));
        UseIndex::new(rows, hand_offs)
    }

    /// Bind every dep's export rows into the checker, per `(file, leaf)`.
    pub(super) fn bind_deps(&mut self, uses: &UseIndex) -> TcResult<Bound> {
        let deps = self.bind_ifaces();
        self.bind_types(&deps);
        let mut bound = Bound {
            sites: std::collections::HashSet::new(),
            reexports: Reexports::default(),
        };
        let mut refused = false;
        refused |= self.bind_values(&deps, uses, &mut bound);
        refused |= self.bind_dep_modules(&deps, uses, &mut bound);
        // the gated refusals own the fail: the binding gates and the
        // tombstones spoke, the unit stops here — a gated row never
        // bound, so every later stage would only pile use-site misses
        // on top of the gate's fix message — the gate diags (one per
        // refused leaf, at the use lines) ARE the unit's diagnostics
        if refused {
            return Err(());
        }
        Ok(bound)
    }

    /// The manifest gate's refusal, ONE door: the gate message rendered
    /// from the row's capability key, at the use line; the recording pass
    /// answers its refusal and the unit stops after the binding passes.
    fn refuse_gated(&mut self, at: ModuleFileSpan, key: &'static str) {
        self.ctx.err(at, gate_msg(key));
    }

    /// Pass 1: interface declarations from every dep's exports. A
    /// descriptor registers when its name was used (the use-both
    /// gate's binding); inst-descriptor rows ride nameless. A
    /// descriptor whose local the exports' OWN type rows reference
    /// in an `[interface]` row ALSO registers — namelessly when the
    /// name was not used: `use_types` remaps those rows' iface ids
    /// through this pass's trait map, and an unregistered local
    /// leaves the id stale. The re-shipped rows carry the
    /// intermediate exporter's private numbering, so the stale id
    /// names whatever interface happens to sit at that index in
    /// THIS table — the cross-scope misbind that mistypes every
    /// signature mentioning it (the duplicate-boot-scope family).
    fn bind_ifaces(&mut self) -> Vec<LinkedDep<'a>> {
        let inputs: &'a LinkInputs = self.inputs;
        let mut deps: Vec<LinkedDep<'a>> = Vec::new();
        for dep in &inputs.deps {
            let exports = &dep.exports;
            let iface_refs: std::collections::HashSet<u32> = exports
                .type_blocks
                .iter()
                .flat_map(|(_, rows)| rows.iter())
                .filter_map(|d| match &d.kind {
                    TyKind::IfaceObj { iface_id, .. } => Some(*iface_id),
                    _ => None,
                })
                .collect();
            let mut tmap: std::collections::HashMap<u32, u32> = std::collections::HashMap::new();
            for t in &exports.ifaces {
                // an inst descriptor is not a declaration name: it rides for
                // the trait map's remap and registers nameless (no use-gate,
                // no dispatch registry)
                let is_inst_desc = t.generics == 0 && !t.args.is_empty();
                let used_name = self.ctx.used.contains(&t.name.id).then_some(t.name.id);
                let carried_ref = iface_refs.contains(&t.local);
                if !carried_ref && !is_inst_desc && used_name.is_none() {
                    continue;
                }
                let reg_name = if is_inst_desc || (carried_ref && used_name.is_none()) {
                    None
                } else {
                    used_name
                };
                // a re-export must never steal an existing NAME binding:
                // the declaring record's row carries the true generics
                // count and origin (a carried-ref re-registration exists to
                // decode the re-shipped rows' ids, not to rebind the name)
                let reg_name = match reg_name {
                    Some(n) if self.ctx.foreign_iface_decls.contains_key(&n) => None,
                    r => r,
                };
                let cid = self.ctx.add_foreign_iface_decl(reg_name, t);
                // the trait's origin pkg rides the binding
                if let Some(n) = reg_name {
                    self.ctx.foreign_origins.insert(n, dep.origin.clone());
                }
                tmap.insert(t.local, cid);
            }
            // the dep's type exports, keyed ONCE (the fns lane's and the
            // dep-module lane's respell input, and the inherents lane's
            // row reads)
            let mut linked = LinkedDep {
                input: dep,
                iface_map: tmap,
                exported_types: Vec::new(),
                type_row_of: std::collections::HashMap::new(),
            };
            linked.derive_type_rows();
            deps.push(linked);
        }
        deps
    }

    /// Pass 2: type descriptors (types first: descriptors must be in
    /// the table before any own type is interned — TypeTable::use_block;
    /// the rows mount with their ids)
    fn bind_types(&mut self, deps: &[LinkedDep<'_>]) {
        for dep in deps {
            self.ctx
                .use_types(dep.input.exports.type_blocks.clone(), &dep.iface_map);
        }
        // the seeds' requester rows join AFTER the roots (see the seed
        // half below the drain): the owner's own block must intern at the
        // exact locals the un-seeded compile gave it, or every export id
        // an earlier-compiled consumer already bound goes stale.
    }

    /// Pass 3: fns, consts, types, impls, natives — per dep, in today's
    /// lane order. Every lane binds per (file, leaf) off the use index —
    /// a flat row binds in every file whose leaf matches, a host mod row
    /// in the file whose qualified use composed its spelling; no site,
    /// no binding (the per-file binding law; the vacuous name-table
    /// lookup is gone). The binding key is the SPELLED head (`head` —
    /// the use row's text); `origin` (the exporter's mount key) rides
    /// the owner anchors.
    ///
    /// The must-bind ledger fills alongside: every `(file, leaf)` pair a
    /// lane actually inserted; the validated-must-bind walk after the
    /// passes reads it.
    fn bind_values(&mut self, deps: &[LinkedDep<'_>], uses: &UseIndex, bound: &mut Bound) -> bool {
        // the integer primitives' numeric methods: the lowering table is
        // compiler-owned (`rut_ir::primitives::prim_methods`), ambient on the
        // primitive — `x.wrapping_add(y)` needs no `use`. The builtin source's
        // `primitive` bodies declare the same member set; the checker
        // validates the two against each other. The names are well-known
        // ids — the same id in every table, nothing re-interns.
        for (prim, n, i) in rut_ir::primitives::prim_methods() {
            self.ctx.add_builtin_impl(n, prim, i);
        }
        let mut refused = false;
        for dep in deps {
            refused |= self.bind_fns(dep, uses, bound);
            refused |= self.bind_generic_fns(dep, uses, bound);
            refused |= self.bind_consts(dep, uses, bound);
            refused |= self.bind_exported_types(dep, uses, bound);
            self.bind_inherents(dep);
        }
        refused
    }

    /// The fns lane: one export fn per bound `(file, leaf)` site, and
    /// the `pub use` re-export rows beside the bindings.
    fn bind_fns(&mut self, dep: &LinkedDep<'_>, uses: &UseIndex, bound: &mut Bound) -> bool {
        let (dep_scope, exports, head) =
            (dep.input.scope, &dep.input.exports, dep.input.head.as_str());
        let mut refused = false;
        // the prelude's `pub` names feed the not-in-scope hint: the
        // `use builtin::{ X }` miss derives from the prelude exports'
        // names (the virtual dep rides every unit, the name prelude
        // binds by kind)
        if dep.input.kind == DepKind::Prelude {
            for f in &exports.funcs {
                if f.module.is_empty() {
                    self.ctx.pub_prelude.insert(f.name.id);
                }
            }
            for g in &exports.fn_generics {
                if g.module.is_empty() {
                    self.ctx.pub_prelude.insert(g.name.id);
                }
            }
            for c in &exports.consts {
                if c.module.is_empty() {
                    self.ctx.pub_prelude.insert(c.name.id);
                }
            }
            for t in &exports.type_exports {
                if t.module.is_empty() {
                    self.ctx.pub_prelude.insert(t.name.id);
                }
            }
            for t in &exports.ifaces {
                self.ctx.pub_prelude.insert(t.name.id);
            }
        }
        for f in &exports.funcs {
            let text = export_text(&f.module, &f.name.text);
            let sites = uses.binding_sites(head, f.name.id, &f.module, text.as_str());
            if sites.is_empty() {
                continue;
            }
            // the async Future trait objects re-spell at the binding: a
            // linked pkg's `Future<Response>` ret is ITS unit's
            // instantiation (per-unit minted); the importing unit's await
            // keys the Future iface_inst per-unit, so the ret re-spells to
            // THIS unit's `Future<Response>` — the element decodes from the
            // instantiation's name (its only carrier) and resolves through
            // the same record's own type exports (carried unconditionally
            // by `use_types`)
            let ret2 = self.ctx.respell_future_ret(f.ret, &dep.exported_types);
            // the row's declaring unit: an ordinary row is the exporter's
            // own (`None`), a re-export row spells the unit that compiled
            // the fn
            let row_scope = f.scope.unwrap_or(dep_scope);
            for (site, id) in sites {
                bound.sites.insert((site, id));
                // the manifest gate's law: a row naming a capability IS
                // the capability — the importing unit binds it only when
                // its OWN manifest declares it (whatever spelling
                // brought the row in)
                if let Some(key) = f.gated {
                    if !self.pkg.manifest.builtin.declares(key) {
                        self.refuse_gated(uses.bind_span(site, id), key);
                        refused = true;
                        continue;
                    }
                }
                self.ctx.add_foreign_fn(
                    Site::Module(site),
                    f.name.clone(),
                    crate::link::pack_fid(row_scope, f.local),
                    f.params.clone(),
                    ret2,
                    f.is_async,
                    f.host.as_deref().map(str::to_string),
                    f.type_params,
                    f.linkage == rut_ir::program::Linkage::Intrinsic,
                );
                if let Some(file) = uses.reexport_site(head, id) {
                    // the capability row law: the key CHAINS — a
                    // re-export row copies its origin row's key, so a
                    // chain of re-exports carries the declaring
                    // surface's capability to every spelling downstream
                    let gated = f.gated;
                    bound.reexports.fns.push((
                        file,
                        id,
                        rut_ir::program::ExportedFn {
                            name: rut_ir::Name::new(id, self.ctx.any_text(id)),
                            module: f.module.clone(),
                            params: f.params.clone(),
                            ret: f.ret,
                            local: f.local,
                            // the DECLARING unit (a chain's carried scope
                            // wins; an ordinary row's exporter is
                            // `dep_scope`)
                            scope: Some(row_scope),
                            is_async: f.is_async,
                            type_params: f.type_params,
                            gated,
                            // the host registration key rides verbatim
                            // (only a host row carries one)
                            host: f.host.clone(),
                            // a re-export row copies the DECLARING row's
                            // linkage flag
                            linkage: f.linkage,
                        },
                    ));
                }
            }
        }
        refused
    }

    /// The generic-fns lane: the placeholder signature + the declaring
    /// pkg — the call site infers against it and requests the body.
    /// Per (file, leaf).
    fn bind_generic_fns(
        &mut self,
        dep: &LinkedDep<'_>,
        uses: &UseIndex,
        bound: &mut Bound,
    ) -> bool {
        let (exports, origin, head) = (
            &dep.input.exports,
            &dep.input.origin,
            dep.input.head.as_str(),
        );
        let mut refused = false;
        for g in &exports.fn_generics {
            let text = export_text(&g.module, &g.name.text);
            for (site, id) in uses.binding_sites(head, g.name.id, &g.module, text.as_str()) {
                bound.sites.insert((site, id));
                // the manifest gate's law (the fns loop's twin): a
                // capability row binds only for a declaring unit
                if let Some(key) = g.gated {
                    if !self.pkg.manifest.builtin.declares(key) {
                        self.refuse_gated(uses.bind_span(site, id), key);
                        refused = true;
                        continue;
                    }
                }
                // the owner anchor: the DECLARING package (a re-export
                // row's carried owner wins; an ordinary row is this
                // mount key)
                let owner = carried_owner(g.owner.as_deref(), origin);
                self.ctx.add_foreign_generic_fn(
                    Site::Module(site),
                    g.name.clone(),
                    owner,
                    g.params.clone(),
                    g.args.clone(),
                    g.ret,
                );
                if let Some(file) = uses.reexport_site(head, id) {
                    // the owner anchor rides its id (a re-export row's
                    // carried owner wins; a bare row anchors at this
                    // unit's mount key — a synthesized name, interned)
                    let owner = g.owner.clone().unwrap_or_else(|| origin.to_string().into());
                    // the capability row law (the fns lay's twin): the
                    // key chains from the declaring row
                    let gated = g.gated;
                    bound.reexports.generic_fns.push((
                        file,
                        id,
                        rut_ir::program::ExportedGenericFn {
                            name: rut_ir::Name::new(id, self.ctx.any_text(id)),
                            module: g.module.clone(),
                            params: g.params.clone(),
                            args: g.args.clone(),
                            ret: g.ret,
                            owner: Some(owner),
                            gated,
                        },
                    ));
                }
            }
        }
        refused
    }

    /// The consts lane: builtin's const stays USE-GATED — the primitive
    /// names ride the name prelude ambient by kind, its const does not —
    /// `NAN` is `use builtin::{NAN}` explicit. Other pkgs' consts bind
    /// where their use was written (a lib module const rides its own
    /// pkg's export row; a host surface carries none — the host-const
    /// lane died with calc_host). A `pub use` const binding is a
    /// RE-EXPORT EDGE: the row also rides this unit's own exports,
    /// spelled by the importing file's mod path (`math::PI` for a
    /// `pub use builtin::math::{ PI }` in `math.rut`) — self-contained
    /// rows (consts are f64-manifest rows, so the type is the universal
    /// `f64`, never a scope-packed id).
    fn bind_consts(&mut self, dep: &LinkedDep<'_>, uses: &UseIndex, bound: &mut Bound) -> bool {
        let (exports, head) = (&dep.input.exports, dep.input.head.as_str());
        for c in &exports.consts {
            let id = c.name.id;
            let text = export_text(&c.module, &c.name.text);
            for (site, id) in uses.binding_sites(head, id, &c.module, text.as_str()) {
                bound.sites.insert((site, id));
                self.ctx
                    .add_foreign_const(Site::Module(site), id, c.ty, c.bits);
            }
            for file in uses.pub_uses_from(head, id) {
                bound
                    .reexports
                    .consts
                    .push((file, c.name.clone(), c.ty, c.bits));
            }
        }
        false
    }

    /// The types lane: foreign impls, enums, generics and the `pub use`
    /// re-export rows (with the declaring unit's inherent rows).
    fn bind_exported_types(
        &mut self,
        dep: &LinkedDep<'_>,
        uses: &UseIndex,
        bound: &mut Bound,
    ) -> bool {
        let (exports, origin, head) = (
            &dep.input.exports,
            &dep.input.origin,
            dep.input.head.as_str(),
        );
        let mut refused = false;
        for t in &exports.type_exports {
            let id = t.name.id;
            let text = export_text(&t.module, &t.name.text);
            let ty_id = dep.ty_of(t);
            let scope = ty_id.scope_id();
            // declared-conformance rows cross for EVERY exported type, not
            // only names this file binds: a factory's return type can carry
            // a generic instantiation the consumer never spells.
            if !t.impls.is_empty() {
                if t.is_generic {
                    let base = t.name.id;
                    self.ctx
                        .add_foreign_impl_template(base, &t.params, &t.impls);
                    self.ctx.foreign_generic_templates.insert(base, ty_id);
                    let owner = carried_owner(t.owner.as_deref(), origin);
                    self.ctx.decl_owner.entry(base).or_insert(owner);
                } else {
                    self.ctx.add_foreign_impls(ty_id, &t.impls);
                }
            }
            // the head's declared conformance crosses by TYPE ROW, not
            // only by a used NAME: a concrete returned by a used fn is
            // bound to the interface at the consumer's boundary even
            // when the consumer never wrote the type's name
            if !t.is_generic {
                self.ctx.add_foreign_impls(ty_id, &t.impls);
            }
            // the prelude's `Future<T>` template: the weave mints struct
            // instances without a source `use`, so the template is
            // recorded whether or not this file spelled the name
            if dep.input.kind == DepKind::Prelude && id == sym::FUTURE && t.is_generic {
                let params = t.params.clone();
                let owner = carried_owner(t.owner.as_deref(), origin);
                self.ctx.future_generic = Some(crate::pkg::state::ForeignGeneric {
                    owner,
                    params,
                    template: ty_id,
                });
            }
            for (site, id) in uses.binding_sites(head, id, &t.module, &text) {
                bound.sites.insert((site, id));
                // the manifest gate's origin law (the fns loop's twin):
                // a reflect-origin row binds only for a declaring unit
                if let Some(key) = t.gated {
                    if !self.pkg.manifest.builtin.declares(key) {
                        self.refuse_gated(uses.bind_span(site, id), key);
                        refused = true;
                        continue;
                    }
                }
                // the DECLARING package (a re-export row's owner anchor
                // wins; an ordinary row is this exporter's)
                let owner = carried_owner(t.owner.as_deref(), origin);
                // a used enum: the member paths resolve through the
                // registry; the descriptor row rode use_types above
                if let TyKind::Enum { members } = self.ctx.types.kind(ty_id).clone() {
                    self.ctx
                        .add_foreign_enum(Site::Module(site), id, ty_id, members);
                }
                self.ctx.add_foreign_type(Site::Module(site), id, ty_id);
                // the v36 linkage flag: an intrinsic type's literal is
                // banned and its methods lower from the table
                if t.linkage == rut_ir::program::Linkage::Intrinsic {
                    self.ctx.add_intrinsic_type(ty_id);
                }
                // the type's origin pkg rides the binding
                self.ctx.foreign_origins.insert(id, owner.clone());
                // the head's declared conformance: a plain type binds its
                // crossable rows; a generic template binds the rows per
                // instantiation (the consumer substitutes its arguments)
                if t.is_generic {
                    self.ctx.add_foreign_generic_impls(id, &t.impls);
                }
                // a linked generic: the template row (its placeholder
                // fields came across in the carried block), the parameter
                // names in order, and the declaring pkg — the owner every
                // instantiation is requested from
                if t.is_generic {
                    let template_row = ty_id;
                    self.ctx
                        .add_foreign_generic(id, owner.clone(), t.params.clone(), template_row);
                }
                if let Some(file) = uses.reexport_site(head, id) {
                    // the capability row law for TYPE rows (the fns
                    // lay's twin): the key chains from the declaring
                    // row — the prelude's type rows lay the capability
                    // themselves
                    let gated = t.gated;
                    bound.reexports.types.push((
                        file,
                        id,
                        rut_ir::program::ExportedType {
                            name: rut_ir::Name::new(id, self.ctx.any_text(id)),
                            module: t.module.clone(),
                            local: t.local,
                            is_generic: t.is_generic,
                            params: t.params.clone(),
                            scope: Some(scope),
                            // the DECLARING package: the owner anchor a
                            // generic instantiation routes to, and the
                            // origin a carried field's visibility hint
                            // names (a chain's carried owner wins)
                            owner: Some(
                                t.owner.clone().unwrap_or_else(|| origin.to_string().into()),
                            ),
                            impls: t.impls.clone(),
                            gated,
                            linkage: t.linkage,
                        },
                    ));
                    // the declaring unit's inherent rows for this struct
                    for ih in &exports.inherents {
                        if ih.target != ty_id {
                            continue;
                        }
                        let methods: Vec<rut_ir::program::ExportedMethod> = ih
                            .methods
                            .iter()
                            .map(|m| rut_ir::program::ExportedMethod {
                                name: m.name.clone(),
                                params: m.params.clone(),
                                ret: m.ret,
                                local: m.local,
                                marker: m.marker,
                                generics: m.generics.clone(),
                            })
                            .collect();
                        bound.reexports.inherents.push((
                            file,
                            id,
                            rut_ir::program::ExportedInherent {
                                target: ty_id,
                                methods,
                            },
                        ));
                    }
                }
            }
        }
        refused
    }

    /// The inherents lane: the used structs' method signatures + fn
    /// ids, each fn scope-qualified with the exporter's scope. A
    /// generic struct's row carries the TEMPLATE (placeholder
    /// signatures, fn local zero) — the call site substitutes and
    /// requests. The rows' ids (target, params, rets) spell the
    /// EXPORTER'S own scope verbatim — re-spelled here to
    /// `TypeId::pack(dep_scope, local)`, the same law the type exports
    /// speak, or two linked pkgs (each compiling as its own scope 1)
    /// collide on their ids.
    ///
    /// A unit that binds no inherent-method rows compiles to the same
    /// bytes whether or not the prelude is mounted.
    fn bind_inherents(&mut self, dep: &LinkedDep<'_>) {
        let (dep_scope, exports, origin) = (dep.input.scope, &dep.input.exports, &dep.input.origin);
        if !exports.inherents.is_empty() {
            // the exporter's OWN block closes the carried list (the
            // emission law), so the last block names the exporter's own
            // scope
            let own_scope = exports
                .type_blocks
                .last()
                .map(|(s, _)| *s)
                .unwrap_or(dep_scope);
            for ih in &exports.inherents {
                // the struct's declaring unit: an ordinary row is the
                // exporter's own packed scope; a re-exported struct's row
                // spells its declaring unit (and the method locals belong
                // to THAT unit's fn table)
                let target2 = respell_exported_ty(ih.target, own_scope, dep_scope);
                let row_scope = target2.scope_id();
                let methods: Vec<rut_ir::program::ExportedMethod> = ih
                    .methods
                    .iter()
                    .map(|m| rut_ir::program::ExportedMethod {
                        name: m.name.clone(),
                        params: m
                            .params
                            .iter()
                            .map(|p| respell_exported_ty(*p, own_scope, dep_scope))
                            .collect(),
                        ret: respell_exported_ty(m.ret, own_scope, dep_scope),
                        local: crate::link::pack_fid(row_scope, m.local),
                        marker: m.marker,
                        generics: m.generics.clone(),
                    })
                    .collect();
                // the v36 linkage flag rides the type row: a type's
                // members inherit its linkage
                let is_intrinsic = dep.type_row_of.get(&target2).is_some_and(|&i| {
                    exports.type_exports[i].linkage == rut_ir::program::Linkage::Intrinsic
                });
                self.ctx
                    .add_foreign_inherent(target2, methods, is_intrinsic);
                // the struct's declaring pkg anchors the mirror requests
                // (`MutCtx::set<A, R>` — a PLAIN struct's generic method —
                // names its owner through this row; `owner_of_data`
                // reads it). A re-export row carries the declaring
                // package; an ordinary row is this exporter's.
                let owner = carried_owner(
                    dep.type_row_of
                        .get(&target2)
                        .and_then(|&i| exports.type_exports[i].owner.as_deref()),
                    origin,
                );
                self.ctx
                    .decl_owner
                    .insert(self.ctx.types.type_at(target2).name.id, owner);
            }
        }
    }

    /// The dep-module bindings: a flat use leaf naming the dep's
    /// `pub mod` row binds the MODULE (`use calc::{ math }` — the
    /// qualified forms `math::sqrt(x)`/`math::PI` resolve through it),
    /// and a dep whose exports carry module-qualified rows (a mod
    /// tree) binds its own NAME at the ambient site — the pkg-rooted
    /// fully-qualified path (`calc::math::sqrt(x)`, no use) is the
    /// manifest's own naming, unit-global like the trait lane.
    fn bind_dep_modules(
        &mut self,
        deps: &[LinkedDep<'_>],
        uses: &UseIndex,
        bound: &mut Bound,
    ) -> bool {
        let mut refused = false;
        for dep in deps {
            let dep_scope = dep.input.scope;
            let exports = &dep.input.exports;
            let origin = &dep.input.origin;
            let head = dep.input.head.as_str();
            // one tree per head: the module rows composed off the dep
            // exports' own spellings (`math::sqrt` → the child `math`,
            // the member `sqrt`).
            let mut tree = crate::pkg::state::DepMod::default();
            let mut has_rows = false;
            for f in &exports.funcs {
                if f.module.is_empty() {
                    continue; // a root row — the flat lane's own
                }
                let path: Vec<&str> = f.module.iter().map(|s| &**s).collect();
                // the capability row law (the ambient half): a row's
                // capability never composes for an undeclared unit —
                // its module path child tombstones instead (carrying
                // the key), and the module-leaf binding and the
                // qualified-head walks answer the gate message rendered
                // from it. The tombstone needs only the path the unit
                // spells, never the member name.
                if let Some(key) = f.gated {
                    if !self.pkg.manifest.builtin.declares(key) {
                        has_rows = true;
                        insert(&self.ctx, &mut tree, &path, |m| m.gated = Some(key));
                        continue;
                    }
                }
                let id = f.name.id;
                has_rows = true;
                let ret2 = self.ctx.respell_future_ret(f.ret, &dep.exported_types);
                let row = crate::pkg::state::ForeignFn {
                    name: f.name.clone(),
                    func: crate::link::pack_fid(f.scope.unwrap_or(dep_scope), f.local),
                    params: f.params.clone(),
                    ret: ret2,
                    is_async: f.is_async,
                    host: f.host.as_deref().map(str::to_string),
                    type_params: f.type_params,
                    is_intrinsic: f.linkage == rut_ir::program::Linkage::Intrinsic,
                };
                insert(&self.ctx, &mut tree, &path, |m| {
                    m.fns.insert(id, row);
                });
            }
            for g in &exports.fn_generics {
                if g.module.is_empty() {
                    continue;
                }
                let path: Vec<&str> = g.module.iter().map(|s| &**s).collect();
                // the capability row law (the fns loop's twin)
                if let Some(key) = g.gated {
                    if !self.pkg.manifest.builtin.declares(key) {
                        has_rows = true;
                        insert(&self.ctx, &mut tree, &path, |m| m.gated = Some(key));
                        continue;
                    }
                }
                let id = g.name.id;
                has_rows = true;
                let row = crate::pkg::state::ForeignGenericFn {
                    name: g.name.clone(),
                    owner: origin.clone(),
                    params: g.params.clone(),
                    args: g.args.clone(),
                    ret: g.ret,
                };
                insert(&self.ctx, &mut tree, &path, |m| {
                    m.generic_fns.insert(id, row);
                });
            }
            for c in &exports.consts {
                if c.module.is_empty() {
                    continue;
                }
                let path: Vec<&str> = c.module.iter().map(|s| &**s).collect();
                let id = c.name.id;
                has_rows = true;
                let (ty, bits) = (c.ty, c.bits);
                insert(&self.ctx, &mut tree, &path, |m| {
                    m.consts.insert(id, (ty, bits));
                });
            }
            if !has_rows {
                continue; // a flat dep — no module path can root inside
            }
            // the pkg-name root binds AMBIENT: the fully-qualified
            // path (`calc::math::sqrt(x)`) is the manifest's own
            // naming, never a use's
            if let Some(head_id) = self.ctx.lookup_name(head) {
                self.ctx
                    .add_foreign_mod(Site::Ambient, head_id, tree.clone());
            }
            // a flat use leaf naming a `pub mod` row of the dep's root
            // binds the MODULE in the use's file (the per-file law). A
            // leaf whose ambient-tree child is the gated tombstone
            // refuses at the use line instead — the recognition keys
            // on the tombstoned child (the fact the tree carries),
            // never the decl-row classification
            let root_rows = self
                .dep_decls
                .iter()
                .find(|d| d.head == head)
                .and_then(|d| d.rows.get(&ModuleId::ROOT));
            for b in uses.bindings() {
                if b.head != head || b.qualified {
                    continue;
                }
                if let Some(child) = tree.children.get(&b.name.ident) {
                    if let Some(key) = child.gated {
                        bound.sites.insert((b.file, b.name.ident));
                        self.refuse_gated(b.span, key);
                        refused = true;
                        continue;
                    }
                }
                if let Some(rows) = root_rows {
                    let leaf_text = self.leaf_text(b);
                    if rows
                        .iter()
                        .any(|d| d.name == leaf_text && d.kind == crate::mods::DeclKind::Mod)
                    {
                        if let Some(child) = tree.children.get(&b.name.ident) {
                            bound.sites.insert((b.file, b.name.ident));
                            let child = child.clone();
                            self.ctx
                                .add_foreign_mod(Site::Module(b.file), b.name.ident, child);
                        }
                    }
                }
            }
        }
        refused
    }

    /// Every `use` leaf that binds nothing in its own file errors AT
    /// THE USE LINE — a hard error where the `use` was written, not at
    /// some later call site. The dep's decl row (when the dep's decl
    /// text rides the mount) classifies the gap: a private row names
    /// the `pub` fix, a `pub async fn` names the async gap (the one
    /// helper above; the phase-3 flip retunes it alone); a compiled
    /// dep's binary carries no decl text, so its misses state the bare
    /// law. Ambient prelude rows stay redundant-but-legal, and the
    /// trait lane binds unit-globally (trait names resolve across ALL
    /// uses — the use-both gate).
    pub(super) fn check_must_bind(&mut self, uses: &UseIndex, bound: &Bound) -> TcResult<()> {
        // the names that bind AMBIENT (the flagged prelude rows, the
        // primitive impls — a use leaf naming one stays
        // redundant-but-legal) plus the trait lane's
        // `foreign_iface_decls` (trait names resolve across ALL uses —
        // the use-both gate)
        let mut ambient: std::collections::HashSet<IdentId> = rut_ir::primitives::prim_methods()
            .into_iter()
            .map(|(_, n, _)| n)
            .collect();
        ambient.extend(self.ctx.foreign_iface_decls.keys().copied());
        let mut reported: std::collections::HashSet<(ModuleId, IdentId)> =
            std::collections::HashSet::new();
        let mut unbound = false;
        for b in uses.bindings() {
            if bound.sites.contains(&(b.file, b.name.ident)) || ambient.contains(&b.name.ident) {
                continue;
            }
            // one error per (file, leaf): a leaf spelled twice that
            // binds nothing reports once (the duplicate law owns the
            // twice-spelled shape when the leaf does bind)
            if !reported.insert((b.file, b.name.ident)) {
                continue;
            }
            let leaf_text = self.leaf_text(b);
            // the dep module the leaf validates against: a flat leaf
            // reads the dep's root, a qualified leaf its walked module
            // (the use's segments walked from the dep tree's root when
            // the binding was built)
            let (module, drow) = if b.qualified {
                match b.dep_module {
                    Some(m) => match self.dep_decls.iter().find(|d| d.head == b.head) {
                        Some(dep) => (
                            dep.tree.key(m),
                            dep.rows
                                .get(&m)
                                .and_then(|rows| rows.iter().find(|d| d.name == leaf_text)),
                        ),
                        None => (String::new(), None),
                    },
                    None => (String::new(), None),
                }
            } else {
                let drow = self
                    .dep_decls
                    .iter()
                    .find(|d| d.head == b.head)
                    .and_then(|d| d.rows.get(&ModuleId::ROOT))
                    .and_then(|rows| rows.iter().find(|d| d.name == leaf_text));
                (String::new(), drow)
            };
            self.ctx
                .err(b.span, unbound_use_msg(&leaf_text, &b.head, &module, drow));
            unbound = true;
        }
        if unbound {
            Err(())
        } else {
            Ok(())
        }
    }
}
