//! The deps' export rows bound into the name world per `(file, leaf)`,
//! off the use index the graph resolved (`graph/uses.rs` — the ONE
//! classification of a `use`); the must-bind gate reads the same rows.
//! The type rows the deps carry place through `Types`.
use crate::session::files::ModuleFileSpan;
use rut_ir::types::{TyKind, TypeId};
use rut_ir::{sym, IdentId, Interner};

use crate::filed::InFile;
use crate::graph::{DepDecl, UseIndex, UseTarget};
use crate::identity::Spec;
use crate::module_tree::ModuleId;
use crate::pkg::build::Build;
use crate::pkg::scope::PkgScope;
use crate::pkg::scope::{DepMod, ForeignFn, ForeignGenericFn, Site};
use crate::pkg::state::{TcResult, Types};
use crate::session::DepKind;

use super::BoundDep;
use crate::pkg::scope::gate_msg;

/// The dep-module tree's path walker: segments keyed by the CONSUMER's
/// ids — the row's module path derived once (the forward door below) —
/// then the member row is laid.
fn insert(tree: &mut DepMod, path: &[IdentId], lay: impl FnOnce(&mut DepMod)) {
    let mut m = tree;
    for seg in path {
        m = m.children.entry(*seg).or_default();
    }
    lay(m);
}

/// the forward door for a dep export row's module path: one session
/// interner interned the dep's own spellings, so the ids resolve — a
/// segment the session never spelled leaves the row unreachable for
/// qualified uses.
fn module_ids(names: &Interner, module: &[Box<str>]) -> Option<Vec<IdentId>> {
    module.iter().map(|s| names.lookup(s)).collect()
}

/// The async-gap message (plan10 phase 3): the exports carry the
/// real `is_async` now, so a plain `pub async fn` crosses — its start
/// wrapper rides the row and the importer calls it like any used fn.
/// What still binds nothing is the GENERIC async fn (the weave refuses
/// generics, so no row materializes) — the one spelling of the gap.
fn pub_async_gap(name: &str) -> String {
    format!("`{name}` is a generic `pub async fn` — generic async fns do not cross packages yet")
}

/// The use-line must-bind message for one unbound leaf — the leaf's
/// own classification speaks (the graph asked the dependency's tree
/// once, in `resolve_uses`). `module` is the use's own spelled path
/// (`path[1..]`, joined at render; empty for a flat leaf).
fn unbound_use_msg(leaf: &str, head: &str, module: &str, decl: DepDecl) -> String {
    match decl {
        // the row exists and does not cross: the `pub` fix names itself
        DepDecl::Private => {
            let at = if module.is_empty() {
                head.to_string()
            } else {
                format!("{head}::{module}")
            };
            format!("`{leaf}` is not exported by `{at}` — mark it `pub` there")
        }
        // a `pub async fn` that crossed nowhere is the generic refusal
        // (the weave refuses generics, so the exports carried no row)
        DepDecl::AsyncFn => pub_async_gap(leaf),
        // a module `const` is not an export const: it has no export row,
        // so a `pub use` naming one refuses at the re-exporting use
        // line — the honest name for the ONE kind that stays refused
        DepDecl::ModuleConst => format!(
            "`{leaf}` is a module const — a module const does not cross packages; \
             it binds only inside its own package"
        ),
        // everything else: the bare law
        _ => format!("`{leaf}` is not exported by `{head}` — nothing binds in this file"),
    }
}

/// The declaring package of a carried export row: the row's own owner
/// text (a re-export names the package that compiled the template — a
/// package key this session's own lay spelled), else the exporter's.
fn carried_owner(row: Option<&str>, origin: &Spec) -> Spec {
    row.map_or_else(
        || origin.clone(),
        |text| Spec::parse(text).expect("a package key the exporter's own lay spelled"),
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
/// file's mod path, bound leaf). A row carries the DECLARING package's
/// identity (the fn's id, the type's row, the interface's descriptor
/// id, the generic's owner), never the re-exporter's, so a chain of
/// re-exports collapses to the original spelling. Each vector is
/// sorted by (file, leaf text) before it is laid: the pack's bytes
/// must not depend on the dep iteration order.
#[derive(Default)]
pub(crate) struct Reexports {
    /// (importing file's mod path, the bound name, ty, bits) — laid
    /// onto the package's own exports after the binding passes (spelled
    /// mod-qualified, like every module row)
    pub(crate) consts: Vec<(ModuleId, rut_ir::Name, TypeId, u64)>,
    pub(crate) fns: Vec<(ModuleId, IdentId, rut_ir::program::ExportedFn)>,
    pub(crate) generic_fns: Vec<(ModuleId, IdentId, rut_ir::program::ExportedGenericFn)>,
    pub(crate) types: Vec<(ModuleId, IdentId, rut_ir::program::ExportedType)>,
    /// a re-exported foreign interface re-publishes its row — the
    /// declaring package's descriptor id is final, the row names it
    pub(crate) ifaces: Vec<(ModuleId, IdentId, rut_ir::program::ExportedIface)>,
    /// a re-exported struct carries its DECLARING package's inherent rows
    /// too — the methods are part of the type's usable surface (a
    /// consumer's declared conformance and method calls read them),
    /// and their `local`s name the declaring package's fns exactly like
    /// the type row
    pub(crate) inherents: Vec<(ModuleId, IdentId, rut_ir::program::ExportedInherent)>,
}

/// One dep beside what the binder derived from it once.
struct LinkedDep<'d> {
    input: &'d BoundDep,
    /// the type exports' (name id, row id) pairs — built ONCE
    /// (the fns lane's and the dep-module lane's respell input)
    exported_types: Vec<(IdentId, TypeId)>,
    /// row id → index into the exports' `type_exports` (the inherents
    /// lane's linkage + owner reads)
    type_row_of: std::collections::HashMap<TypeId, usize>,
}

impl<'d> LinkedDep<'d> {
    /// An export row's id — the row's own, final at its mint (the
    /// program's one table; nothing re-spells it).
    fn ty_of(&self, t: &rut_ir::program::ExportedType) -> TypeId {
        t.ty
    }

    /// The dep's type exports, keyed ONCE: the (name id, row id)
    /// pairs — the fns lane's and the dep-module lane's shared input —
    /// and the row id → export index map the inherents lane reads.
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

/// Bind every dep's export rows into the name world, per `(file, leaf)`.
pub(crate) fn deps(
    deps_input: &[BoundDep],
    names: &mut Interner,
    scope: &mut PkgScope,
    types: &mut Types,
    build: &mut Build,
) -> TcResult<Bound> {
    let mut bound = Bound {
        sites: std::collections::HashSet::new(),
        reexports: Reexports::default(),
    };
    let deps = bind_ifaces(scope, types, deps_input, &mut bound);
    let uses = scope.take_uses();
    let mut refused = false;
    refused |= bind_values(names, scope, types, build, &deps, &uses, &mut bound);
    refused |= bind_dep_modules(names, scope, types, build, &deps, &uses, &mut bound);
    // the gated refusals own the fail: the binding gates and the
    // tombstones spoke, the package stops here — a gated row never
    // bound, so every later stage would only pile use-site misses
    // on top of the gate's fix message — the gate diags (one per
    // refused leaf, at the use lines) ARE the package's diagnostics
    scope.put_uses(uses);
    if refused {
        return Err(());
    }
    Ok(bound)
}

/// The manifest gate's refusal, ONE door: the gate message rendered
/// from the row's capability key, at the use line; the recording pass
/// answers its refusal and the package stops after the binding passes.
fn refuse_gated(build: &mut Build, at: ModuleFileSpan, key: &'static str) {
    build.err(at, gate_msg(key));
}

/// Pass 1: interface NAMES from every dep's exports. A used name binds
/// to the owner's descriptor id — the id is final at its mint (the
/// program's one table), so the binding records a NAME → id pair and
/// registers nothing of its own (no descriptor is copied, no ids are
/// remapped; inst-descriptor rows name no declaration and bind
/// nothing). A `pub use`d foreign interface re-publishes its row: the
/// declaring package's descriptor id is final, the row names it — the
/// consumer one link down binds the name from THIS package's view.
fn bind_ifaces<'d>(
    scope: &mut PkgScope,
    types: &Types,
    deps_input: &'d [BoundDep],
    bound: &mut Bound,
) -> Vec<LinkedDep<'d>> {
    let mut deps: Vec<LinkedDep<'d>> = Vec::new();
    for dep in deps_input {
        for t in &dep.exports.ifaces {
            // the use-both gate's binding: a name the file used binds
            // here — one pair, the owner's descriptor id. The index is
            // read per row (a held borrow would fence the binding
            // writes below).
            let used_name = scope.used(t.name.id).then_some(t.name.id);
            let reexport_file = scope
                .use_index()
                .reexport_site(scope.files(), dep.head, t.name.id);
            let reg_name = match used_name {
                Some(n) if scope.find_foreign_trait(n).is_some() => None,
                r => r,
            };
            scope.record_foreign_iface_decl(reg_name, t.iface_id, t.generics);
            // the trait's origin pkg rides the binding
            if let Some(n) = reg_name {
                scope.record_foreign_origin(n, dep.origin.clone());
            }
            // the re-export edge: the row rides this package's own
            // exports under the importing file's mod path, naming the
            // declaring package's descriptor id
            if let Some(file) = reexport_file {
                let desc = types.iface(t.iface_id);
                bound.reexports.ifaces.push((
                    file,
                    t.name.id,
                    rut_ir::program::ExportedIface {
                        iface_id: t.iface_id,
                        name: scope.any_label(types, t.name.id),
                        base: desc.base,
                        args: desc.args.clone(),
                        generics: t.generics,
                        methods: desc.methods.clone(),
                    },
                ));
            }
        }
        // the dep's type exports, keyed ONCE (the fns lane's and the
        // dep-module lane's shared input, and the inherents lane's
        // row reads)
        let mut linked = LinkedDep {
            input: dep,
            exported_types: Vec::new(),
            type_row_of: std::collections::HashMap::new(),
        };
        linked.derive_type_rows();
        deps.push(linked);
    }
    deps
}

/// Pass 3: fns, consts, types, impls, natives — per dep, in today's
/// lane order. Every lane binds per (file, leaf) off the use index —
/// a flat row binds in every file whose leaf matches, a host mod row
/// in the file whose qualified use gave it its spelling; no site,
/// no binding (the per-file binding law; the vacuous name-table
/// lookup is gone). The binding key is the SPELLED head (`head` —
/// the use row's text); `origin` (the exporter's package key) rides
/// the owner anchors.
///
/// The must-bind ledger fills alongside: every `(file, leaf)` pair a
/// lane actually inserted; the validated-must-bind walk after the
/// passes reads it.
fn bind_values(
    names: &Interner,
    scope: &mut PkgScope,
    types: &mut Types,
    build: &mut Build,
    deps: &[LinkedDep],
    uses: &UseIndex,
    bound: &mut Bound,
) -> bool {
    // the integer primitives' numeric methods: the lowering table is
    // compiler-owned (`rut_ir::primitives::prim_methods`), ambient on the
    // primitive — `x.wrapping_add(y)` needs no `use`. The builtin source's
    // `primitive` bodies declare the same member set; the checker
    // validates the two against each other. The names are well-known
    // ids — the same id in every table, nothing re-interns.
    for (prim, n, i) in rut_ir::primitives::prim_methods() {
        scope.add_builtin_impl(n, prim, i);
    }
    let mut refused = false;
    for dep in deps {
        refused |= bind_fns(names, scope, types, build, dep, uses, bound);
        refused |= bind_generic_fns(names, scope, types, build, dep, uses, bound);
        refused |= bind_consts(names, scope, types, dep, uses, bound);
        refused |= bind_exported_types(names, scope, types, build, dep, uses, bound);
        bind_inherents(scope, types, dep);
    }
    refused
}

/// The fns lane: one export fn per bound `(file, leaf)` site, and
/// the `pub use` re-export rows beside the bindings.
fn bind_fns(
    names: &Interner,
    scope: &mut PkgScope,
    types: &mut Types,
    build: &mut Build,
    dep: &LinkedDep,
    uses: &UseIndex,
    bound: &mut Bound,
) -> bool {
    let (exports, head) = (&dep.input.exports, dep.input.head);
    let mut refused = false;
    // the prelude's `pub` names feed the not-in-scope hint: the
    // `use builtin::{ X }` miss derives from the prelude exports'
    // names (the virtual dep rides every package, the name prelude
    // binds by kind)
    if dep.input.kind == DepKind::Prelude {
        for f in &exports.funcs {
            if f.module.is_empty() {
                scope.record_pub_prelude(f.name.id);
            }
        }
        for g in &exports.fn_generics {
            if g.module.is_empty() {
                scope.record_pub_prelude(g.name.id);
            }
        }
        for c in &exports.consts {
            if c.module.is_empty() {
                scope.record_pub_prelude(c.name.id);
            }
        }
        for t in &exports.type_exports {
            if t.module.is_empty() {
                scope.record_pub_prelude(t.name.id);
            }
        }
        for t in &exports.ifaces {
            scope.record_pub_prelude(t.name.id);
        }
    }
    for f in &exports.funcs {
        let Some(module) = module_ids(names, &f.module) else {
            continue;
        };
        let files = scope.files();
        let sites = uses.binding_sites(files, head, f.name.id, &module);
        if sites.is_empty() {
            continue;
        }
        // the async Future trait objects re-spell at the binding: a
        // linked pkg's `Future<Response>` ret is ITS package's
        // instantiation (per-package minted); the importing package's await
        // keys the Future iface_inst per-package, so the ret re-spells to
        // THIS package's `Future<Response>` — the element decodes from the
        // instantiation's name (its only carrier) and resolves through
        // the same record's own type exports
        let ret2 = f.ret;
        for (site, id) in sites {
            bound.sites.insert((site, id));
            // the manifest gate's law: a row naming a capability IS
            // the capability — the importing package binds it only when
            // its OWN manifest declares it (whatever spelling
            // brought the row in)
            if let Some(key) = f.gated {
                if !scope.pkg_declares(key) {
                    refuse_gated(build, uses.bind_span(files, site, id), key);
                    refused = true;
                    continue;
                }
            }
            scope.record_foreign_fn(
                Site::Module(site),
                f.name.clone(),
                f.fid,
                f.params.clone(),
                ret2,
                f.is_async,
                f.host.as_deref().map(str::to_string),
                f.type_params,
                f.linkage == rut_ir::program::Linkage::Intrinsic,
            );
            if let Some(file) = uses.reexport_site(files, head, id) {
                // the capability row law: the key CHAINS — a
                // re-export row copies its origin row's key, so a
                // chain of re-exports carries the declaring
                // surface's capability to every spelling downstream
                let gated = f.gated;
                bound.reexports.fns.push((
                    file,
                    id,
                    rut_ir::program::ExportedFn {
                        name: rut_ir::Name::new(id, scope.any_text(types, id)),
                        module: f.module.clone(),
                        params: f.params.clone(),
                        ret: f.ret,
                        // the fn's id is final at its mint — the row
                        // carries the program's own
                        fid: f.fid,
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
/// pkg — the call site infers against it and asks the emitter for the
/// body.
/// Per (file, leaf).
fn bind_generic_fns(
    names: &Interner,
    scope: &mut PkgScope,
    types: &mut Types,
    build: &mut Build,
    dep: &LinkedDep,
    uses: &UseIndex,
    bound: &mut Bound,
) -> bool {
    let (exports, origin, head) = (&dep.input.exports, &dep.input.origin, dep.input.head);
    let mut refused = false;
    for g in &exports.fn_generics {
        let Some(module) = module_ids(names, &g.module) else {
            continue;
        };
        let files = scope.files();
        for (site, id) in uses.binding_sites(files, head, g.name.id, &module) {
            bound.sites.insert((site, id));
            // the manifest gate's law (the fns loop's twin): a
            // capability row binds only for a declaring package
            if let Some(key) = g.gated {
                if !scope.pkg_declares(key) {
                    refuse_gated(build, uses.bind_span(files, site, id), key);
                    refused = true;
                    continue;
                }
            }
            // the owner anchor: the DECLARING package (a re-export
            // row's carried owner wins; an ordinary row is this
            // package key)
            let owner = carried_owner(g.owner.as_deref(), origin);
            scope.record_foreign_generic_fn(
                Site::Module(site),
                g.name.clone(),
                owner,
                g.params.clone(),
                g.args.clone(),
                g.ret,
            );
            if let Some(file) = uses.reexport_site(files, head, id) {
                // the owner anchor rides its id (a re-export row's
                // carried owner wins; a bare row anchors at this
                // package's package key — a synthesized name, interned)
                let owner = g.owner.clone().unwrap_or_else(|| origin.to_string().into());
                // the capability row law (the fns lay's twin): the
                // key chains from the declaring row
                let gated = g.gated;
                bound.reexports.generic_fns.push((
                    file,
                    id,
                    rut_ir::program::ExportedGenericFn {
                        name: rut_ir::Name::new(id, scope.any_text(types, id)),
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
/// RE-EXPORT EDGE: the row also rides this package's own exports,
/// spelled by the importing file's mod path (`math::PI` for a
/// `pub use builtin::math::{ PI }` in `math.rut`) — self-contained
/// rows (consts are f64-manifest rows, so the type is the universal
/// `f64`, never a scope-packed id).
fn bind_consts(
    names: &Interner,
    scope: &mut PkgScope,
    _types: &mut Types,
    dep: &LinkedDep,
    uses: &UseIndex,
    bound: &mut Bound,
) -> bool {
    let (exports, head) = (&dep.input.exports, dep.input.head);
    let files = scope.files();
    for c in &exports.consts {
        let id = c.name.id;
        let Some(module) = module_ids(names, &c.module) else {
            continue;
        };
        for (site, id) in uses.binding_sites(files, head, id, &module) {
            bound.sites.insert((site, id));
            scope.record_foreign_const(Site::Module(site), id, c.ty, c.bits);
        }
        for file in uses.pub_uses_from(files, head, id) {
            bound
                .reexports
                .consts
                .push((file, c.name.clone(), c.ty, c.bits));
        }
    }
    false
}

/// The types lane: foreign impls, enums, generics and the `pub use`
/// re-export rows (with the declaring package's inherent rows).
fn bind_exported_types(
    names: &Interner,
    scope: &mut PkgScope,
    types: &mut Types,
    build: &mut Build,
    dep: &LinkedDep,
    uses: &UseIndex,
    bound: &mut Bound,
) -> bool {
    let (exports, origin, head) = (&dep.input.exports, &dep.input.origin, dep.input.head);
    let files = scope.files();
    let mut refused = false;
    for t in &exports.type_exports {
        let id = t.name.id;
        let Some(module) = module_ids(names, &t.module) else {
            continue;
        };
        let ty_id = dep.ty_of(t);
        // declared-conformance: what crosses INTO this consumer is the
        // export row's crossable list (`impls_cross` — the declaring
        // package's visibility verdict), recorded here as the
        // consumer's own binding. A `pub(pkg)` member's pair never
        // rides it; the owner's full table stays its own. A generic's
        // crossable rows ride the template records the per-instantiation
        // substitution reads.
        if !t.impls.is_empty() {
            if t.is_generic {
                let base = t.name.id;
                scope.record_foreign_generic_impls(base, t.impls.clone());
                scope.record_foreign_generic_impl_params(base, t.params.clone());
                scope.record_foreign_template(base, ty_id);
                let owner = carried_owner(t.owner.as_deref(), origin);
                scope.record_decl_owner(base, owner);
            } else {
                let ids = types.iface_ids_of(&t.impls);
                scope.record_foreign_impls(ty_id, ids);
            }
        }
        // the head's declared conformance crosses by TYPE ROW, not only
        // by a used NAME: a concrete returned by a used fn is bound at
        // the consumer's boundary even when the consumer never spelled
        // the type's name (an empty list records the visible export
        // with no crossable pairs — the refusal speaks its own wording)
        if !t.is_generic {
            let ids = types.iface_ids_of(&t.impls);
            scope.record_foreign_impls(ty_id, ids);
        }
        // the prelude's `Future<T>` template: the weave mints struct
        // instances without a source `use`, so the template is
        // recorded whether or not this file spelled the name
        if dep.input.kind == DepKind::Prelude && id == sym::FUTURE && t.is_generic {
            let params = t.params.clone();
            let owner = carried_owner(t.owner.as_deref(), origin);
            scope.record_future_generic(crate::pkg::scope::ForeignGeneric {
                owner,
                params,
                template: ty_id,
            });
        }
        for (site, id) in uses.binding_sites(files, head, id, &module) {
            bound.sites.insert((site, id));
            // the manifest gate's origin law (the fns loop's twin):
            // a reflect-origin row binds only for a declaring package
            if let Some(key) = t.gated {
                if !scope.pkg_declares(key) {
                    refuse_gated(build, uses.bind_span(files, site, id), key);
                    refused = true;
                    continue;
                }
            }
            // the DECLARING package (a re-export row's owner anchor
            // wins; an ordinary row is this exporter's)
            let owner = carried_owner(t.owner.as_deref(), origin);
            // a used enum: the member paths resolve through the
            // registry; the row's id is already the table's
            if let TyKind::Enum { members } = types.table().kind(ty_id).clone() {
                scope.record_foreign_enum(Site::Module(site), id, ty_id, members);
            }
            scope.record_foreign_type(Site::Module(site), id, ty_id);
            // the v36 linkage flag: an intrinsic type's literal is
            // banned and its methods lower from the table
            if t.linkage == rut_ir::program::Linkage::Intrinsic {
                types.record_intrinsic(ty_id);
            }
            // the type's origin pkg rides the binding
            scope.record_foreign_origin(id, owner.clone());
            // the head's declared conformance: a generic template binds
            // the rows per instantiation (the consumer substitutes its
            // arguments)
            if t.is_generic {
                scope.record_foreign_generic_impls(id, t.impls.clone());
            }
            // a linked generic: the template row (its placeholder
            // fields came across in the carried block), the parameter
            // names in order, and the declaring pkg — the owner every
            // instantiation is emitted beside
            if t.is_generic {
                let template_row = ty_id;
                scope.record_foreign_generic(id, owner.clone(), t.params.clone(), template_row);
            }
            if let Some(file) = uses.reexport_site(files, head, id) {
                // the capability row law for TYPE rows (the fns
                // lay's twin): the key chains from the declaring
                // row — the prelude's type rows lay the capability
                // themselves
                let gated = t.gated;
                bound.reexports.types.push((
                    file,
                    id,
                    rut_ir::program::ExportedType {
                        name: rut_ir::Name::new(id, scope.any_text(types, id)),
                        module: t.module.clone(),
                        // the type's id is final at its mint
                        ty: ty_id,
                        is_generic: t.is_generic,
                        params: t.params.clone(),
                        // the DECLARING package: the owner anchor a
                        // generic instantiation routes to, and the
                        // origin a carried field's visibility hint
                        // names (a chain's carried owner wins)
                        owner: Some(t.owner.clone().unwrap_or_else(|| origin.to_string().into())),
                        impls: t.impls.clone(),
                        gated,
                        linkage: t.linkage,
                    },
                ));
                // the declaring package's inherent rows for this struct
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
                            fid: m.fid,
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
/// ids. The rows' ids (target, params, rets, fids) are final at their
/// mint — the program's own — so the lane lays them verbatim; a
/// generic struct's row carries the TEMPLATE (placeholder
/// signatures, fn id zero) — the call site substitutes and asks
/// the emitter.
///
/// A package that binds no inherent-method rows compiles to the same
/// bytes whether or not the prelude is loaded.
fn bind_inherents(scope: &mut PkgScope, types: &mut Types, dep: &LinkedDep) {
    let (exports, origin) = (&dep.input.exports, &dep.input.origin);
    if !exports.inherents.is_empty() {
        for ih in &exports.inherents {
            let target = ih.target;
            let methods: Vec<rut_ir::program::ExportedMethod> = ih
                .methods
                .iter()
                .map(|m| rut_ir::program::ExportedMethod {
                    name: m.name.clone(),
                    params: m.params.clone(),
                    ret: m.ret,
                    fid: m.fid,
                    marker: m.marker,
                    generics: m.generics.clone(),
                })
                .collect();
            // the v36 linkage flag rides the type row: a type's
            // members inherit its linkage
            let is_intrinsic = dep.type_row_of.get(&target).is_some_and(|&i| {
                exports.type_exports[i].linkage == rut_ir::program::Linkage::Intrinsic
            });
            scope.record_members(target, methods, is_intrinsic);
            // the struct's declaring pkg anchors the emission owner
            // (`MutCtx::set<A, R>` — a PLAIN struct's generic method —
            // names its owner through this row; `owner_of_data`
            // reads it). A re-export row carries the declaring
            // package; an ordinary row is this exporter's.
            let owner = carried_owner(
                dep.type_row_of
                    .get(&target)
                    .and_then(|&i| exports.type_exports[i].owner.as_deref()),
                origin,
            );
            scope.record_decl_owner(types.table().type_at(target).name.id, owner);
        }
    }
}

/// The dep-module bindings: a flat use leaf naming the dep's
/// `pub mod` row binds the MODULE (`use calc::{ math }` — the
/// qualified forms `math::sqrt(x)`/`math::PI` resolve through it),
/// and a dep whose exports carry module-qualified rows (a mod
/// tree) binds its own NAME at the ambient site — the pkg-rooted
/// fully-qualified path (`calc::math::sqrt(x)`, no use) is the
/// manifest's own naming, package-global like the trait lane. The
/// module tree's GENERIC fn rows lay into the per-file generic
/// table beside the binding — the qualified call asks the same
/// row there, and never binds (a body never binds).
fn bind_dep_modules(
    names: &Interner,
    scope: &mut PkgScope,
    _types: &mut Types,
    build: &mut Build,
    deps: &[LinkedDep],
    uses: &UseIndex,
    bound: &mut Bound,
) -> bool {
    let mut refused = false;
    let files = scope.files();
    for dep in deps {
        let exports = &dep.input.exports;
        let origin = &dep.input.origin;
        let head = dep.input.head;
        // one tree per head: the module rows keyed off the dep
        // exports' own module paths as ids (`math::sqrt` → the child
        // `math`, the member `sqrt`) — each path derived once (the
        // forward door; a segment the session never spelled leaves
        // the row unreachable).
        let mut tree = DepMod::default();
        let mut has_rows = false;
        for f in &exports.funcs {
            if f.module.is_empty() {
                continue; // a root row — the flat lane's own
            }
            let Some(path) = module_ids(names, &f.module) else {
                continue;
            };
            // the capability row law (the ambient half): a row's
            // capability never composes for an undeclared package —
            // its module path child tombstones instead (carrying
            // the key), and the module-leaf binding and the
            // qualified-head walks answer the gate message rendered
            // from it. The tombstone needs only the path the package
            // spells, never the member name.
            if let Some(key) = f.gated {
                if !scope.pkg_declares(key) {
                    has_rows = true;
                    insert(&mut tree, &path, |m| m.gated = Some(key));
                    continue;
                }
            }
            let id = f.name.id;
            has_rows = true;
            let ret2 = f.ret;
            let row = ForeignFn {
                name: f.name.clone(),
                func: f.fid,
                params: f.params.clone(),
                ret: ret2,
                is_async: f.is_async,
                host: f.host.as_deref().map(str::to_string),
                type_params: f.type_params,
                is_intrinsic: f.linkage == rut_ir::program::Linkage::Intrinsic,
            };
            insert(&mut tree, &path, |m| {
                m.fns.insert(id, row);
            });
        }
        for g in &exports.fn_generics {
            if g.module.is_empty() {
                continue;
            }
            let Some(path) = module_ids(names, &g.module) else {
                continue;
            };
            // the capability row law (the fns loop's twin)
            if let Some(key) = g.gated {
                if !scope.pkg_declares(key) {
                    has_rows = true;
                    insert(&mut tree, &path, |m| m.gated = Some(key));
                    continue;
                }
            }
            let id = g.name.id;
            has_rows = true;
            let row = ForeignGenericFn {
                name: g.name.clone(),
                // the owner anchor is the DECLARING package: a used
                // module's re-export row carries its owner, an ordinary
                // row is the exporter's (the flat lane's rule)
                owner: carried_owner(g.owner.as_deref(), origin),
                params: g.params.clone(),
                args: g.args.clone(),
                ret: g.ret,
            };
            insert(&mut tree, &path, |m| {
                m.generic_fns.insert(id, row);
            });
        }
        for c in &exports.consts {
            if c.module.is_empty() {
                continue;
            }
            let Some(path) = module_ids(names, &c.module) else {
                continue;
            };
            let id = c.name.id;
            has_rows = true;
            let (ty, bits) = (c.ty, c.bits);
            insert(&mut tree, &path, |m| {
                m.consts.insert(id, (ty, bits));
            });
        }
        if !has_rows {
            continue; // a flat dep — no module path can root inside
        }
        // the pkg-name root binds AMBIENT: the fully-qualified
        // path (`calc::math::sqrt(x)`) is the manifest's own
        // naming, never a use's. The tree's generic rows lay under
        // the same site (the ambient fallback answers the
        // pkg-rooted qualified call's mirror mint).
        scope.record_foreign_mod(Site::Ambient, head, tree.clone());
        lay_tree_generic_fns(scope, Site::Ambient, &tree);
        // a flat use leaf naming a `pub mod` row of the dep's root
        // binds the MODULE in the use's file (the per-file law). The
        // module lane's fact is the leaf's own classification — the
        // dep's own tree says `mod` — and a hand-off binds the dep
        // child its row path names (law 3: the path is the
        // exporting spelling). A leaf whose ambient-tree child is
        // the gated tombstone refuses at the use line instead — the
        // recognition keys on the tombstoned child (the fact the
        // tree carries), never the classification.
        for b in uses.bindings() {
            if b.dep_head(files) != head || b.is_qualified(files) {
                continue;
            }
            let leaf = b.name(files).ident;
            if let Some(child) = tree.children.get(&leaf) {
                if let Some(key) = child.gated {
                    bound.sites.insert((b.file, leaf));
                    refuse_gated(build, b.span, key);
                    refused = true;
                    continue;
                }
                let binds_module = matches!(
                    b.target,
                    UseTarget::Dep {
                        decl: DepDecl::Module,
                        ..
                    } | UseTarget::HandOff { .. }
                );
                if binds_module {
                    bound.sites.insert((b.file, leaf));
                    let child = child.clone();
                    scope.record_foreign_mod(Site::Module(b.file), leaf, child.clone());
                    lay_tree_generic_fns(scope, Site::Module(b.file), &child);
                }
            }
        }
    }
    refused
}

/// Lay a dep module tree's generic fn rows into the per-file generic
/// table, under the binding's own site — the eager half of the
/// qualified-call lane (a body never binds): the qualified call asks
/// the same row here, and the mirror mint's owner anchor reads it.
fn lay_tree_generic_fns(scope: &mut PkgScope, site: Site, tree: &DepMod) {
    for gf in tree.generic_fns.values() {
        scope.record_foreign_generic_fn(
            site,
            gf.name.clone(),
            gf.owner.clone(),
            gf.params.clone(),
            gf.args.clone(),
            gf.ret,
        );
    }
    for child in tree.children.values() {
        lay_tree_generic_fns(scope, site, child);
    }
}

/// Every `use` leaf that binds nothing in its own file errors AT
/// THE USE LINE — a hard error where the `use` was written, not at
/// some later call site. The leaf's own classification (the graph
/// asked the dependency's tree once) names the gap: a private row
/// the `pub` fix, a `pub async fn` the async gap (the one helper
/// above), a `pub` module const the module-const refusal, anything
/// else the bare law. Ambient prelude rows stay redundant-but-legal,
/// and the trait lane binds package-globally (trait names resolve
/// across ALL uses — the use-both gate). The bind half's own gate —
/// the schedule's next line.
pub(crate) fn must_bind(scope: &PkgScope, bound: &Bound, build: &mut Build) -> TcResult<()> {
    // the names that bind AMBIENT (the flagged prelude rows, the
    // primitive impls — a use leaf naming one stays
    // redundant-but-legal) plus the trait lane's
    // `foreign_iface_decls` (trait names resolve across ALL uses —
    // the use-both gate)
    let mut ambient: std::collections::HashSet<IdentId> = rut_ir::primitives::prim_methods()
        .into_iter()
        .map(|(_, n, _)| n)
        .collect();
    for dep in scope.foreign_iface_decls_iter() {
        ambient.insert(dep);
    }
    let mut reported: std::collections::HashSet<(ModuleId, IdentId)> =
        std::collections::HashSet::new();
    let mut unbound = false;
    let files = scope.files();
    let uses = scope.use_index();
    for b in uses.bindings() {
        let leaf = b.name(files).ident;
        if bound.sites.contains(&(b.file, leaf)) || ambient.contains(&leaf) {
            continue;
        }
        // one error per (file, leaf): a leaf spelled twice that
        // binds nothing reports once (the duplicate law owns the
        // twice-spelled shape when the leaf does bind)
        if !reported.insert((b.file, leaf)) {
            continue;
        }
        // the message's names render off the leaf's own use item:
        // the leaf and head sliced from their spans, the module
        // path the use's spelled segments joined at render (empty
        // for a flat leaf)
        let leaf_name = b.text(files).to_string();
        let un = b.node.get(files);
        let head_text = files.text(InFile::new(b.file, un.path[0].span)).to_string();
        let module = un.path[1..]
            .iter()
            .map(|seg| files.text(InFile::new(b.file, seg.span)))
            .collect::<Vec<_>>()
            .join("::");
        let decl = match &b.target {
            UseTarget::Dep { decl, .. } => *decl,
            // a hand-off binds through the re-export's row path —
            // its own use spells no dep path, so the bare law speaks
            _ => DepDecl::Item,
        };
        build.err(
            b.span,
            unbound_use_msg(&leaf_name, &head_text, &module, decl),
        );
        unbound = true;
    }
    if unbound {
        Err(())
    } else {
        Ok(())
    }
}
