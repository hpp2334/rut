//! Level 1 — the `use` bindings: the write doors the bind lane lays
//! the foreign rows through, the per-file read doors every lane asks
//! (`find_foreign_*` answers the module asked from), and the binding
//! rows themselves. `Dep` stays where it names or quotes the package;
//! everything bound from one is `foreign` (the one-word law).

use rut_ir::types::TypeId;
use rut_ir::IdentId;

use super::PkgScope;
use crate::graph::UseIndex;
use crate::identity::Spec;
use crate::module_tree::ModuleId;

impl<'a> PkgScope<'a> {
    /// the used types, read (the conformance reader's foreign arm)
    pub(crate) fn foreign_types_of(&self) -> &std::collections::HashMap<(Site, IdentId), TypeId> {
        &self.foreign_types
    }

    /// the pkg that declared `decl`, read
    pub(crate) fn declared_owner_of(&self, id: IdentId) -> Option<&Spec> {
        self.decl_owner.get(&id)
    }

    /// the bound generics, read (the template rows' owner anchors)
    pub(crate) fn foreign_generics_of(
        &self,
    ) -> &std::collections::HashMap<IdentId, ForeignGeneric> {
        &self.foreign_generics
    }

    /// a used generic template's declared impl rows, read
    pub(crate) fn foreign_generic_impls_of(&self, name: IdentId) -> Option<Vec<TypeId>> {
        self.foreign_generic_impls.get(&name).cloned()
    }

    /// The pairs that cross INTO this consumer, by the type's row — the
    /// export row's crossable list, recorded at bind. `None` = the row
    /// arrived with no export record (its declaring package laid no
    /// crossable pairs); `Some([])` = a visible export with no
    /// crossable pairs — a `pub(pkg)` member's pair never rides it.
    pub(crate) fn foreign_impls_of(&self, ty: TypeId) -> Option<&Vec<u32>> {
        self.foreign_impls.get(&ty)
    }

    /// Record a type's crossable pairs beside its row — the exports
    /// binder's one write, off the export row's own list.
    pub(crate) fn record_foreign_impls(&mut self, ty: TypeId, ids: Vec<u32>) {
        self.foreign_impls.entry(ty).or_insert(ids);
    }

    /// the template's parameter names, read
    pub(crate) fn foreign_generic_impl_params_of(
        &self,
        name: IdentId,
    ) -> Option<Vec<rut_ir::Name>> {
        self.foreign_generic_impl_params.get(&name).cloned()
    }

    /// a generic template's TEMPLATE row, read
    pub(crate) fn foreign_generic_template(&self, name: IdentId) -> Option<TypeId> {
        self.foreign_generic_templates.get(&name).copied()
    }

    /// The manifest gate's take half: does THIS unit's own manifest
    /// declare the capability key? (`Builtin::declares` — the
    /// participation contract.)
    pub(crate) fn pkg_declares(&self, key: &str) -> bool {
        self.pkg.manifest.builtin.declares(key)
    }

    /// the use index, read (the gate's walk)
    pub(crate) fn use_index(&self) -> &UseIndex {
        &self.uses
    }

    /// every bound trait name (the must-bind gate's ambient set)
    pub(crate) fn foreign_iface_decls_iter(&self) -> impl Iterator<Item = IdentId> + '_ {
        self.foreign_iface_decls.keys().copied()
    }

    /// the origin pkg of a bound name — recorded beside the binding
    pub(crate) fn record_foreign_origin(&mut self, id: IdentId, origin: Spec) {
        self.foreign_origins.insert(id, origin);
    }

    /// a prelude `pub` name — the not-in-scope hint's set
    pub(crate) fn record_pub_prelude(&mut self, id: IdentId) {
        self.prelude_pubs.insert(id);
    }

    /// the pkg whose source declared `decl` — the instantiation
    /// ledger's owner anchor
    pub(crate) fn record_decl_owner(&mut self, id: IdentId, owner: Spec) {
        self.decl_owner.insert(id, owner);
    }

    /// the generic type's TEMPLATE row, keyed by its base name —
    /// registered for every exported generic so a factory-carried
    /// instantiation can find the inherent surface
    pub(crate) fn record_foreign_template(&mut self, name: IdentId, template: TypeId) {
        self.foreign_generic_templates.insert(name, template);
    }

    /// a used generic template's declared impl rows (resolved per
    /// instantiation later)
    pub(crate) fn record_foreign_generic_impls(&mut self, name: IdentId, rows: Vec<TypeId>) {
        self.foreign_generic_impls.insert(name, rows);
    }

    /// the same rows' template parameter names, in declaration order
    pub(crate) fn record_foreign_generic_impl_params(
        &mut self,
        name: IdentId,
        params: Vec<rut_ir::Name>,
    ) {
        self.foreign_generic_impl_params.insert(name, params);
    }

    /// the bound names' origin pkgs, read
    pub(crate) fn foreign_origins_of(&self) -> &std::collections::HashMap<IdentId, Spec> {
        &self.foreign_origins
    }

    /// The NAME side of a foreign trait binding: the descriptor lives
    /// in `Types`' trait table; the name binds here (the use-both
    /// gate's enforcement point).
    pub(crate) fn record_foreign_iface_decl(
        &mut self,
        name: Option<IdentId>,
        id: u32,
        generics: usize,
    ) {
        if let Some(n) = name {
            self.foreign_iface_decls
                .insert(n, ForeignIface { id, generics });
        }
    }

    /// The prelude's `Future<T>` generic template — one name's
    /// binding, read by the weave's mint (`Types::mk_future`).
    pub(crate) fn future_generic(&self) -> Option<&ForeignGeneric> {
        self.future_generic.as_ref()
    }

    /// Record the `Future<T>` template at bind — the prelude's own
    /// export row names it; the weave mints struct instances without
    /// a source `use`.
    pub(crate) fn record_future_generic(&mut self, g: ForeignGeneric) {
        self.future_generic = Some(g);
    }

    /// Is the name use-bound by module `in_`'s file? The STRICT
    /// per-file gate — the ambient arm is gone (the per-file binding
    /// law): a name no `use` wrote is bound nowhere. Serves the lanes
    /// whose tables stay unit-global by law (iface descriptors,
    /// generic templates — impls may live in a different module than
    /// their trait); every re-keyed value-lane table answers per-file
    /// through its `(site, name)` key instead. An own-package binding
    /// claims the name for its file: the dep lanes must not bind it
    /// there.
    pub(crate) fn use_bound_in_file(&self, in_: ModuleId, name: IdentId) -> bool {
        if self.own_use_target(in_, name).is_some() {
            return false;
        }
        self.use_sites
            .get(&name)
            .is_some_and(|sites| sites.contains(&in_))
    }

    /// The own-package `use` bindings, answered from the index —
    /// `(binding module, name, target module)` in source order.
    pub(crate) fn own_uses(&self) -> impl Iterator<Item = (ModuleId, IdentId, ModuleId)> + '_ {
        self.uses.source_leaves().filter_map(|b| match b.target {
            crate::graph::UseTarget::Own { target } => {
                Some((b.file, b.name(self.files()).ident, target))
            }
            _ => None,
        })
    }

    /// The module an own-package `use` binding in module `in_`'s file
    /// targets — `use imp::{ X }` in the root targets `imp`. `None` =
    /// the name is not own-bound there (the dep lanes carry on).
    pub(crate) fn own_use_target(&self, in_: ModuleId, name: IdentId) -> Option<ModuleId> {
        self.own_uses()
            .find(|(m, n, _)| *m == in_ && *n == name)
            .map(|(_, _, t)| t)
    }

    /// Bind a used function before body compilation. `site` is the
    /// importing module (or the ambient layer) — the per-file binding
    /// law: the row resolves only in files whose own `use` wrote the
    /// name (ambient prelude rows pass [`Site::Ambient`]).
    /// `is_async` marks the host future lane (`host async fn`);
    /// `host` carries the row's registration name (`<scope>::<name>`)
    /// when the exporter is a decl/native module — the minted row
    /// family's host ids derive from it. `is_intrinsic` is the
    /// declaring row's v36 linkage flag (the call site lowers it from
    /// the compiler's table).
    #[allow(clippy::too_many_arguments)] // the arity IS the pass's shape — plumbing, not an API to nest
    pub(crate) fn record_foreign_fn(
        &mut self,
        site: Site,
        name: rut_ir::Name,
        func: u32,
        params: Vec<TypeId>,
        ret: TypeId,
        is_async: bool,
        host: Option<String>,
        type_params: u32,
        is_intrinsic: bool,
    ) {
        self.foreign_fns.insert(
            (site, name.id),
            ForeignFn {
                name: name.clone(),
                func,
                params,
                ret,
                is_async,
                host,
                type_params,
                is_intrinsic,
            },
        );
    }

    /// Bind a numeric method of a primitive (core only): the methods
    /// the primitive's own `primitive` body declares —
    /// `(method name → receiver prim, lowering id)`.
    /// AMBIENT — primitive receivers resolve their methods without a
    /// `use`; the body compiler expands the call inline.
    pub(crate) fn add_builtin_impl(
        &mut self,
        name: IdentId,
        prim: TypeId,
        intrinsic: rut_ir::ops::Intrinsic,
    ) {
        self.builtin_impls
            .entry(name)
            .or_default()
            .push((prim, intrinsic));
    }

    /// The lowering of `name` on a receiver of primitive type `recv`, if
    /// core's numeric-method table declares it (the methods the
    /// primitive's own body spells).
    pub(crate) fn builtin_impl(
        &self,
        name: IdentId,
        recv: TypeId,
    ) -> Option<rut_ir::ops::Intrinsic> {
        self.builtin_impls
            .get(&name)?
            .iter()
            .find(|(p, _)| *p == recv)
            .map(|(_, i)| *i)
    }

    /// The used fn bound in module `in_`'s file (the per-file binding
    /// law), with the ambient rows as the fallback: an ambient row
    /// resolves in every file, a use-bound row only where its `use` was
    /// written. Core's fns are all use-gated, so a fn miss falls through
    /// to the ordinary unknown-name diagnostic.
    pub(crate) fn find_foreign_fn(&self, in_: ModuleId, name: IdentId) -> Option<&ForeignFn> {
        self.foreign_fns
            .get(&(Site::Module(in_), name))
            .or_else(|| self.foreign_fns.get(&(Site::Ambient, name)))
    }

    /// Bind a used constant (native modules: `calc::PI`) in `site`.
    pub(crate) fn record_foreign_const(
        &mut self,
        site: Site,
        name: IdentId,
        ty: TypeId,
        bits: u64,
    ) {
        self.foreign_consts.insert((site, name), (ty, bits));
    }

    /// Bind a used type name to the exporter's scope-qualified id, in
    /// `site` (the per-file binding law).
    pub(crate) fn record_foreign_type(&mut self, site: Site, name: IdentId, ty: TypeId) {
        self.foreign_types.insert((site, name), ty);
    }

    /// The used type bound in module `in_`'s file — the bare-name type
    /// ladder's per-file answer.
    pub(crate) fn find_foreign_type(&self, in_: ModuleId, name: IdentId) -> Option<TypeId> {
        self.foreign_types
            .get(&(Site::Module(in_), name))
            .or_else(|| self.foreign_types.get(&(Site::Ambient, name)))
            .copied()
    }

    /// Bind a linked generic: the template row (registered from the
    /// exporter's carried block), its parameter names in order, and the
    /// declaring pkg — the owner every instantiation of it is emitted
    /// beside. The name still rides `foreign_generics` (the bare template
    /// spells the owner's own row, e.g. in a `typeid T` probe);
    /// the template-table itself is unit-global by law (an impl may
    /// live in a different module than its type).
    pub(crate) fn record_foreign_generic(
        &mut self,
        name: IdentId,
        owner: Spec,
        params: Vec<rut_ir::Name>,
        template: TypeId,
    ) {
        self.decl_owner.insert(name, owner.clone());
        self.foreign_generics.insert(
            name,
            ForeignGeneric {
                owner,
                params,
                template,
            },
        );
    }

    /// The used generic fn bound in the module asked from (the per-file
    /// law; the ambient fallback) — the door the qualified-call lane
    /// asks, its rows laid eagerly at bind (a body never binds).
    pub(crate) fn find_foreign_generic_fn(
        &self,
        in_: ModuleId,
        name: IdentId,
    ) -> Option<&ForeignGenericFn> {
        self.foreign_generic_fns
            .get(&(Site::Module(in_), name))
            .or_else(|| self.foreign_generic_fns.get(&(Site::Ambient, name)))
    }

    /// Bind a used enum in `site`: the
    /// member paths (`EncodeErrorKind.Depth`) resolve through this
    /// registry; the descriptor row itself rides the carried type block.
    pub(crate) fn record_foreign_enum(
        &mut self,
        site: Site,
        name: IdentId,
        ty: TypeId,
        members: Vec<(rut_ir::Name, i64)>,
    ) {
        self.foreign_enums.insert((site, name), (ty, members));
    }

    /// The used enum bound in module `in_`'s file (the per-file law).
    pub(crate) fn find_foreign_enum(
        &self,
        in_: ModuleId,
        name: IdentId,
    ) -> Option<(TypeId, Vec<(IdentId, i64)>)> {
        self.foreign_enums
            .get(&(Site::Module(in_), name))
            .map(|(ty, members)| (*ty, members.iter().map(|(n, v)| (n.id, *v)).collect()))
    }

    /// Bind a used module's exported generic fn in `site`: the
    /// placeholder signature the call site
    /// checks against, and the declaring pkg that owns the emitted body.
    pub(crate) fn record_foreign_generic_fn(
        &mut self,
        site: Site,
        name: rut_ir::Name,
        owner: Spec,
        params: Vec<rut_ir::Name>,
        args: Vec<TypeId>,
        ret: TypeId,
    ) {
        self.foreign_generic_fns.insert(
            (site, name.id),
            ForeignGenericFn {
                name: name.clone(),
                owner,
                params,
                args,
                ret,
            },
        );
    }

    /// The id of a used module's exported trait, if the module used the
    /// name (the use-both gate).
    pub(crate) fn find_foreign_trait(&self, name: IdentId) -> Option<&ForeignIface> {
        self.foreign_iface_decls.get(&name)
    }

    /// Bind a dep module (`use calc::{ math }`) in `site`: the
    /// module's member rows, built off the dep's exports.
    pub(crate) fn record_foreign_mod(&mut self, site: Site, name: IdentId, module: DepMod) {
        self.foreign_mods.insert((site, name), module);
    }

    /// The dep module `name` resolves against in module `in_`'s file: a
    /// module the file's own `use` bound first, then the ambient
    /// pkg-name roots (a declared dep's tree names the whole unit).
    /// Cloned — the caller compiles against the rows while owning the
    /// context. `None` = the head names no dep module (the caller's
    /// ladder carries on).
    pub(crate) fn find_foreign_mod(&self, in_: ModuleId, name: IdentId) -> Option<DepMod> {
        self.foreign_mods
            .get(&(Site::Module(in_), name))
            .or_else(|| self.foreign_mods.get(&(Site::Ambient, name)))
            .cloned()
    }

    /// Bind a used struct's inherent-method rows: `methods` ride the
    /// exports verbatim,
    /// each fn id scope-qualified with the exporter's scope. (The
    /// rows' marker byte rides along for the consumer's own reads;
    /// since v31 the closed set is `{none, [disposal]}`.)
    pub(crate) fn record_members(
        &mut self,
        target: TypeId,
        methods: Vec<rut_ir::program::ExportedMethod>,
        is_intrinsic: bool,
    ) {
        if methods.is_empty() {
            return;
        }
        self.foreign_inherents.push(ForeignInherent {
            target,
            methods,
            is_intrinsic,
        });
    }

    /// the inherent-method rows bound from used modules' exports, read —
    /// keyed by the struct's own type row
    pub(crate) fn foreign_inherents(&self) -> &[ForeignInherent] {
        &self.foreign_inherents
    }

    /// this unit's own pkg spec. Every definition in the unit is the
    /// unit's own — the orphan rule's locality input, trivial since
    /// splicing retired.
    /// The pkg that owns `decl`'s instantiations: instantiation happens
    /// where the body lives. Every own decl's bodies live in this unit,
    /// a linked generic's in its exporter — the ledger key's owner
    /// anchor.
    pub(crate) fn owner_of_data(&self, decl: IdentId) -> Spec {
        self.decl_owner
            .get(&decl)
            .cloned()
            .unwrap_or_else(|| self.own_spec().clone())
    }
}

// ---- the binding rows ----

/// An foreign enum row: the minted ty plus `(variant name, discriminant)`.
pub(crate) type ForeignEnumRow = (TypeId, Vec<(rut_ir::Name, i64)>);
/// An inherent-method lookup hit: `(fn row, param list offset, params)`.
pub(crate) type InherentRow = (usize, usize, Vec<(rut_ir::Name, TypeId)>);
// ---- the per-file binding law ----

/// One binding site: a module of the unit's tree, or the ambient layer
/// every module resolves through (the prelude's primitive rows by kind).
/// The eight per-file binding tables key on `(Site, name)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Site {
    Module(ModuleId),
    Ambient,
}
/// A generic type bound from a used module's exports: the declaring
/// package owns every instantiation of it. The consumer holds the
/// TEMPLATE (its field descriptors, with `#<param>` placeholder leaves)
/// so it can lay a concrete instantiation out — the bodies compile in
/// the owner, which the consumer's instantiation names.
#[derive(Clone, Debug)]
pub(crate) struct ForeignGeneric {
    /// the declaring pkg's spec
    pub(crate) owner: Spec,
    /// the generic parameters, in declaration order
    pub(crate) params: Vec<rut_ir::Name>,
    /// the template row's id in THIS module's table (registered from the
    /// exporter's carried block; its field descriptors carry the
    /// `#<param>` placeholder leaves)
    pub(crate) template: TypeId,
}
/// A used function: the exporter's scope-qualified id and signature.
/// `is_async`/`host` are the host future lane's fields (a decl/native
/// exporter's `host async fn`): the call site weaves into the minted
/// frame whose rows register under `host`.
#[derive(Clone, Debug)]
pub(crate) struct ForeignFn {
    pub(crate) name: rut_ir::Name,
    pub(crate) func: u32,
    pub(crate) params: Vec<TypeId>,
    pub(crate) ret: TypeId,
    pub(crate) is_async: bool,
    pub(crate) host: Option<String>,
    /// the row's declared TYPE parameters (`pub host fn f<T>()`): the
    /// call spelling validates their count and the argv leads with one
    /// linked type id per parameter. `params` are the VALUE signature.
    pub(crate) type_params: u32,
    /// the declaring row's v36 linkage flag — an `intrinsic` free fn is
    /// lowered at the call site from the compiler's table
    pub(crate) is_intrinsic: bool,
}
/// A dep module bound by a use — the module's exported member rows,
/// built off the dep's surface (whose module rows spell their path
/// qualified: `math::sqrt`, the host rows' `net::connect` convention).
/// The qualified forms resolve through it: `math::sqrt(x)` and
/// `math::PI` after `use calc::{ math }`, and the pkg-rooted
/// `calc::math::sqrt(x)` through the ambient site
/// binding of the dep's name.
#[derive(Clone, Debug, Default)]
pub(crate) struct DepMod {
    /// the module's exported concrete fns: member name → row
    pub(crate) fns: std::collections::HashMap<IdentId, ForeignFn>,
    /// the module's exported GENERIC fns (the mirror-instantiation
    /// lane): member name → placeholder signature + owner
    pub(crate) generic_fns: std::collections::HashMap<IdentId, ForeignGenericFn>,
    /// the module's exported constants (manifest consts, a `pub use`
    /// re-export): member name → (type, raw bits)
    pub(crate) consts: std::collections::HashMap<IdentId, (TypeId, u64)>,
    /// the `pub mod` children, for deeper walks (`calc::math::deep::f()`)
    pub(crate) children: std::collections::HashMap<IdentId, DepMod>,
    /// the GATED TOMBSTONE: the module is a capability surface
    /// (`builtin::reflect`) whose key this unit's own manifest never
    /// declared, so its member rows are never built — the child carries
    /// that key and answers the module-leaf binding and the
    /// qualified-head walks with the gate message (rendered from it)
    /// instead of a walk miss
    pub(crate) gated: Option<&'static str>,
}
/// A trait exported by a used module's surface: the id of
/// the descriptor registered in THIS module's trait table, and the
/// trait's generic parameter count. The NAME resolves only when the
/// module used it — the gate is the use-both rule's enforcement point,
/// so an impl whose trait was never `use`d stays
/// invisible to dispatch but visible to the "use `I` .." diagnostic.
#[derive(Clone, Debug)]
pub(crate) struct ForeignIface {
    pub(crate) id: u32,
    pub(crate) generics: usize,
}
/// One used struct's inherent method surface: the exporter's struct
/// row and its method signatures + fn
/// ids. `target` is packed with the exporter's scope — a plain
/// struct's own row, a generic struct's TEMPLATE row (signatures spell
/// the `#<param>` placeholder rows a call site substitutes per
/// instantiation; `local` is zero — the bodies are emitted beside the
/// owner, keyed by the struct name via
/// [`PkgScope::foreign_generics`]).
#[derive(Clone, Debug)]
pub(crate) struct ForeignInherent {
    pub(crate) target: TypeId,
    /// (name, argument types with the receiver excluded, return, fn
    /// local, instance-vs-struct, the method's own generic parameters)
    pub(crate) methods: Vec<rut_ir::program::ExportedMethod>,
    /// the type row's v36 linkage flag — an `intrinsic` type's members
    /// lower at the call site from the compiler's table
    pub(crate) is_intrinsic: bool,
}
/// A used module's exported GENERIC fn: the owner pkg, the parameter
/// names in order, and the `#<param>`-spelled signature the call site
/// typechecks (and infers) against.
#[derive(Clone, Debug)]
pub(crate) struct ForeignGenericFn {
    pub(crate) name: rut_ir::Name,
    pub(crate) owner: Spec,
    pub(crate) params: Vec<rut_ir::Name>,
    pub(crate) args: Vec<TypeId>,
    pub(crate) ret: TypeId,
}
