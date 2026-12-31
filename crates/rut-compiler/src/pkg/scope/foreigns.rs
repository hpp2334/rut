//! Level 1 — the import bindings: the write doors the bind lane lays
//! the foreign rows through, the per-file read doors every lane asks
//! (`find_foreign_*` answers the module asked from), and the binding
//! rows themselves. `Dep` stays where it names or quotes the package;
//! everything bound from one is `foreign` (the one-word law).

use crate::vocab::types::TypeId;
use rut_ast::IdentId;

use super::PkgScope;
use crate::key::Spec;
use crate::keyed::{IfaceKey, NodeId, NodeKey};
use crate::module_tree::ModuleId;
use crate::pkg::ImportIndex;

/// A typed own-package import binding: a namespace binds a module target; a
/// named leaf binds its resolved declaration's module and node. Every
/// own-package resolution lane asks this door, never the local spelling.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OwnBinding {
    Module(ModuleId),
    Decl { module: ModuleId, node: NodeId },
}

impl<'a> PkgScope<'a> {
    /// the imported types, read (the conformance reader's foreign arm)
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

    /// an imported generic template's declared impl rows, read
    pub(crate) fn foreign_generic_impls_of(&self, name: IdentId) -> Option<Vec<TypeId>> {
        self.foreign_generic_impls.get(&name).cloned()
    }

    /// Record an imported generic template's declared impl rows — the
    /// iface-object rows (placeholder arguments) the per-instantiation
    /// substitution reads.
    pub(crate) fn record_foreign_generic_impls(&mut self, name: IdentId, rows: Vec<TypeId>) {
        self.foreign_generic_impls.insert(name, rows);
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
    ) -> Option<Vec<crate::vocab::Name>> {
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
        self.pkg.declares_capability(key)
    }

    /// the import index, read (the gate's walk)
    pub(crate) fn import_index(&self) -> &ImportIndex {
        &self.imported
    }

    /// every bound trait name (the must-bind gate's ambient set)
    pub(crate) fn foreign_iface_decls_iter(&self) -> impl Iterator<Item = IdentId> + '_ {
        self.foreign_iface_decls.keys().copied()
    }

    /// the origin pkg of a bound name — recorded beside the binding
    pub(crate) fn record_foreign_origin(&mut self, id: IdentId, origin: Spec) {
        self.foreign_origins.insert(id, origin);
    }

    /// a prelude `export` name — the not-in-scope hint's set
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

    /// the same rows' template parameter names, in declaration order
    pub(crate) fn record_foreign_generic_impl_params(
        &mut self,
        name: IdentId,
        params: Vec<crate::vocab::Name>,
    ) {
        self.foreign_generic_impl_params.insert(name, params);
    }

    /// the bound names' origin pkgs, read
    pub(crate) fn foreign_origins_of(&self) -> &std::collections::HashMap<IdentId, Spec> {
        &self.foreign_origins
    }

    /// The NAME side of a foreign trait binding: the descriptor lives
    /// in `Types`' trait table; the name binds here (the import-both
    /// gate's enforcement point).
    pub(crate) fn record_foreign_iface_decl(
        &mut self,
        name: Option<IdentId>,
        id: u32,
        generics: usize,
        key: IfaceKey,
    ) {
        if let Some(n) = name {
            self.foreign_iface_decls
                .insert(n, ForeignIface { id, generics, key });
        }
    }

    /// Is the name imported by module `in_`'s file? The STRICT
    /// per-file gate — a name no `import` wrote is bound nowhere.
    /// Serves the lanes whose tables stay unit-global by law (iface
    /// descriptors, generic templates — impls may live in a different
    /// module than their trait); every re-keyed value-lane table
    /// answers per-file through its `(site, name)` key instead. An
    /// own-package binding claims the name for its file: the dep lanes
    /// must not bind it there.
    pub(crate) fn import_bound_in_file(&self, in_: ModuleId, name: IdentId) -> bool {
        if self.own_binding(in_, name).is_some() {
            return false;
        }
        self.import_sites
            .get(&name)
            .is_some_and(|sites| sites.contains(&in_))
    }

    /// The typed own-package import binding for local name `local` in
    /// module `in_`'s file — a namespace binds its module, a named leaf binds
    /// its resolved declaration target (`import { X as Y } from "./imp"`).
    /// `None` = the name is not own-bound there (the dep lanes carry on).
    pub(crate) fn own_binding(&self, in_: ModuleId, local: IdentId) -> Option<OwnBinding> {
        self.imported.source_leaves().find_map(|b| {
            if b.file != in_ || b.name(self.files()).ident != local {
                return None;
            }
            match &b.target {
                crate::pkg::ImportTarget::Own {
                    target,
                    decl: Some(node),
                    ..
                } => Some(OwnBinding::Decl {
                    module: *target,
                    node: *node,
                }),
                crate::pkg::ImportTarget::Own { target, .. }
                | crate::pkg::ImportTarget::OwnNamespace { target, .. } => {
                    Some(OwnBinding::Module(*target))
                }
                crate::pkg::ImportTarget::Dep { .. } => None,
            }
        })
    }

    /// Bind an imported function before body compilation. `site` is
    /// the importing module — the per-file binding law: the row
    /// resolves only in the file whose own `import` wrote the name.
    /// `host` carries the row's registration name (`<scope>::<name>`)
    /// when the exporter is a host row. `is_intrinsic` is the
    /// declaring row's v36 linkage flag (the call site lowers it from
    /// the compiler's table).
    #[allow(clippy::too_many_arguments)] // the arity IS the pass's shape — plumbing, not an API to nest
    pub(crate) fn record_foreign_fn(
        &mut self,
        site: Site,
        name: crate::vocab::Name,
        func: u32,
        params: Vec<TypeId>,
        ret: TypeId,
        host_key: Option<crate::session::HostKey>,
        type_params: u32,
        is_intrinsic: bool,
        decl: Option<NodeKey>,
    ) {
        self.foreign_fns.insert(
            (site, name.id),
            ForeignFn {
                name: name.clone(),
                func,
                params,
                ret,
                host_key,
                type_params,
                is_intrinsic,
                decl,
            },
        );
    }

    /// Bind a numeric method of a primitive (core only): the methods
    /// the primitive's own `primitive` body declares —
    /// `(method name → receiver prim, lowering id)`.
    /// AMBIENT — primitive receivers resolve their methods without an
    /// import; the body compiler expands the call inline.
    pub(crate) fn add_builtin_impl(
        &mut self,
        name: IdentId,
        prim: TypeId,
        intrinsic: crate::vocab::ops::Intrinsic,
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
    ) -> Option<crate::vocab::ops::Intrinsic> {
        self.builtin_impls
            .get(&name)?
            .iter()
            .find(|(p, _)| *p == recv)
            .map(|(_, i)| *i)
    }

    /// The imported fn bound in module `in_`'s file (the per-file
    /// binding law). Core's functions are all import-gated, so a
    /// function miss falls through to the ordinary unknown-name
    /// diagnostic.
    pub(crate) fn find_foreign_fn(&self, in_: ModuleId, name: IdentId) -> Option<&ForeignFn> {
        self.foreign_fns.get(&(Site::Module(in_), name))
    }

    /// Bind an imported type name to the exporter's scope-qualified id, in
    /// `site` (the per-file binding law).
    pub(crate) fn record_foreign_type(&mut self, site: Site, name: IdentId, ty: TypeId) {
        self.foreign_types.insert((site, name), ty);
    }

    /// The imported type bound in module `in_`'s file — the bare-name
    /// type ladder's per-file answer.
    pub(crate) fn find_foreign_type(&self, in_: ModuleId, name: IdentId) -> Option<TypeId> {
        self.foreign_types.get(&(Site::Module(in_), name)).copied()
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
        params: Vec<crate::vocab::Name>,
        template: TypeId,
        decl: NodeKey,
    ) {
        self.decl_owner.insert(name, owner.clone());
        self.foreign_generics.insert(
            name,
            ForeignGeneric {
                owner,
                params,
                template,
                decl,
            },
        );
    }

    /// The imported generic function bound in the module asked from
    /// (the per-file law) — the door the qualified-call lane asks, its
    /// rows laid eagerly at bind (a body never binds).
    pub(crate) fn find_foreign_generic_fn(
        &self,
        in_: ModuleId,
        name: IdentId,
    ) -> Option<&ForeignGenericFn> {
        self.foreign_generic_fns.get(&(Site::Module(in_), name))
    }

    /// Bind an imported enum in `site`: the
    /// member paths (`EncodeErrorKind.Depth`) resolve through this
    /// registry; the descriptor row itself rides the carried type block.
    pub(crate) fn record_foreign_enum(
        &mut self,
        site: Site,
        name: IdentId,
        ty: TypeId,
        members: Vec<(crate::vocab::Name, i64)>,
    ) {
        self.foreign_enums.insert((site, name), (ty, members));
    }

    /// The imported enum bound in module `in_`'s file (the per-file law).
    pub(crate) fn find_foreign_enum(
        &self,
        in_: ModuleId,
        name: IdentId,
    ) -> Option<(TypeId, Vec<(IdentId, i64)>)> {
        self.foreign_enums
            .get(&(Site::Module(in_), name))
            .map(|(ty, members)| (*ty, members.iter().map(|(n, v)| (n.id, *v)).collect()))
    }

    /// Bind an imported module's exported generic function in `site`: the
    /// placeholder signature the call site
    /// checks against, and the declaring pkg that owns the emitted body.
    #[allow(clippy::too_many_arguments)] // the row IS the call site's whole shape — plumbing
    pub(crate) fn record_foreign_generic_fn(
        &mut self,
        site: Site,
        name: crate::vocab::Name,
        owner: Spec,
        decl_module: Vec<Box<str>>,
        params: Vec<crate::vocab::Name>,
        args: Vec<TypeId>,
        ret: TypeId,
        is_intrinsic: bool,
        decl: Option<NodeKey>,
    ) {
        self.foreign_generic_fns.insert(
            (site, name.id),
            ForeignGenericFn {
                name: name.clone(),
                owner,
                decl_module,
                params,
                args,
                ret,
                is_intrinsic,
                decl,
            },
        );
    }

    /// The id of an imported module's exported trait, if the module used the
    /// name (the import-both gate).
    pub(crate) fn find_foreign_trait(&self, name: IdentId) -> Option<&ForeignIface> {
        self.foreign_iface_decls.get(&name)
    }

    /// Bind a dep namespace (`import * as math from "calc"`) in
    /// `site`: the namespace's member rows, built off the dep's
    /// exports.
    pub(crate) fn record_foreign_mod(&mut self, site: Site, name: IdentId, module: DepMod) {
        self.foreign_mods.insert((site, name), module);
    }

    /// The dep namespace `name` resolves against in module `in_`'s
    /// file — the file's own `import` bound it (the per-file law).
    /// Cloned — the caller compiles against the rows while owning the
    /// context. `None` = the head names no dep namespace (the caller's
    /// ladder carries on).
    pub(crate) fn find_foreign_mod(&self, in_: ModuleId, name: IdentId) -> Option<DepMod> {
        self.foreign_mods.get(&(Site::Module(in_), name)).cloned()
    }

    /// Bind a used struct's inherent-method rows: `methods` ride the
    /// exports verbatim,
    /// each fn id scope-qualified with the exporter's scope. (The
    /// rows' marker byte rides along for the consumer's own reads;
    /// since v31 the closed set is `{none, [disposal]}`.)
    pub(crate) fn record_members(
        &mut self,
        target: TypeId,
        methods: Vec<crate::pkg::scope::GenMethodRow>,
        is_intrinsic: bool,
        owner: Option<NodeKey>,
        method_keys: Vec<Option<NodeKey>>,
    ) {
        if methods.is_empty() {
            return;
        }
        self.foreign_inherents.push(ForeignInherent {
            target,
            methods,
            is_intrinsic,
            owner,
            method_keys,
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
    /// The declaration key of a generic type bound by name.
    pub(crate) fn foreign_generic_decl(&self, name: IdentId) -> Option<NodeKey> {
        self.foreign_generics.get(&name).map(|g| g.decl.clone())
    }

    pub(crate) fn owner_of_data(&self, decl: IdentId) -> Spec {
        self.decl_owner
            .get(&decl)
            .cloned()
            .unwrap_or_else(|| self.own_spec().clone())
    }
}

// ---- the binding rows ----

/// An foreign enum row: the minted ty plus `(variant name, discriminant)`.
pub(crate) type ForeignEnumRow = (TypeId, Vec<(crate::vocab::Name, i64)>);
/// An inherent-method lookup hit: `(function row, param list offset, params)`.
pub(crate) type InherentRow = (usize, usize, Vec<(crate::vocab::Name, TypeId)>);
// ---- the per-file binding law ----

/// One binding site: a module of the package — the per-file law, one
/// module per file (the one-module law). The per-file binding tables
/// key on `(Site, name)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Site {
    Module(ModuleId),
}
/// A generic type bound from an imported module's exports: the
/// declaring package owns every instantiation of it. The consumer holds
/// the TEMPLATE (its field descriptors, with `#<param>` placeholder
/// leaves) so it can lay a concrete instantiation out — the bodies
/// compile in the owner, which the consumer's instantiation names.
#[derive(Clone, Debug)]
pub(crate) struct ForeignGeneric {
    /// the declaring pkg's spec
    pub(crate) owner: Spec,
    /// the generic parameters, in declaration order
    pub(crate) params: Vec<crate::vocab::Name>,
    /// the template row's id in THIS module's table (its field
    /// descriptors carry the placeholder leaves)
    pub(crate) template: TypeId,
    /// the declaration's program-wide key
    pub(crate) decl: NodeKey,
}

/// An imported function: the exporter's scope-qualified id and
/// signature. An `async` declaration's ret is its composed `Future<T>`;
/// `host` carries the registration name for a `host function` row — a
/// `host async function` is one row whose ret is `Future<T>`.
#[derive(Clone, Debug)]
pub(crate) struct ForeignFn {
    pub(crate) name: crate::vocab::Name,
    pub(crate) func: u32,
    pub(crate) params: Vec<TypeId>,
    pub(crate) ret: TypeId,
    pub(crate) host_key: Option<crate::session::HostKey>,
    /// the row's declared TYPE parameters (`export host function
    /// f<T>()`): the call spelling validates their count and the argv
    /// leads with one linked type id per parameter. `params` are the
    /// VALUE signature.
    pub(crate) type_params: u32,
    /// the declaring row's v36 linkage flag — an `intrinsic` free
    /// function is lowered at the call site from the compiler's table
    pub(crate) is_intrinsic: bool,
    /// the declaration node key (Phase 2's keyed call target)
    pub(crate) decl: Option<NodeKey>,
}
/// A dep namespace bound by an import — the namespace's exported member
/// rows, built off the dep's surface (whose rows spell their path
/// qualified: `math::sqrt`, the host rows' `net::connect` convention).
/// The qualified forms resolve through it: `math::sqrt(x)` and
/// `math::PI` after `import * as math from "calc"`, and the deeper
/// walks through the namespace rows' children.
#[derive(Clone, Debug, Default)]
pub(crate) struct DepMod {
    /// the namespace's exported concrete functions: member name → row
    pub(crate) fns: std::collections::HashMap<IdentId, ForeignFn>,
    /// the namespace's exported GENERIC functions (the
    /// mirror-instantiation lane): member name → placeholder signature
    /// + owner
    pub(crate) generic_fns: std::collections::HashMap<IdentId, ForeignGenericFn>,
    /// the namespace's exported declaration rows: member name → the
    /// declaring `NodeKey` (a const's type/value read from its one
    /// `DeclSpec::Const` row at use)
    pub(crate) decls: std::collections::HashMap<IdentId, crate::keyed::NodeKey>,
    /// the namespace's exported CONCRETE types: member name → the row's
    /// type id, final in the program's ONE table (the row the binding
    /// stage reads)
    pub(crate) types: std::collections::HashMap<IdentId, TypeId>,
    /// the namespace's exported GENERIC types (templates): member name →
    /// owner + parameter names + the template row
    pub(crate) generic_types: std::collections::HashMap<IdentId, ForeignGeneric>,
    /// the namespace children, for deeper walks (`ns::deep::f()`)
    pub(crate) children: std::collections::HashMap<IdentId, DepMod>,
    /// the surface's module path — the module's file path in the dep
    /// (`net.rut`, `index.rut`) — the S9 refusal's `{file}`
    pub(crate) module_path: Option<Box<str>>,
    /// the GATED TOMBSTONE: the namespace is a capability surface
    /// (`builtin::reflect`) whose key this unit's own manifest never
    /// declared, so its member rows are never built — the tree carries
    /// that key and answers the qualified-head walks with the gate
    /// message (rendered from it) instead of a walk miss
    pub(crate) gated: Option<crate::keyed::CapabilityKey>,
}
/// A trait exported by an imported module's surface: the id of
/// the descriptor registered in THIS module's trait table, and the
/// trait's generic parameter count. The NAME resolves only when the
/// module imported it — the import-both gate's enforcement point,
/// so an implement whose trait was never imported stays
/// invisible to dispatch but visible to the "import `I` .." diagnostic.
#[derive(Clone, Debug)]
pub(crate) struct ForeignIface {
    pub(crate) id: u32,
    pub(crate) generics: usize,
    pub(crate) key: IfaceKey,
}
/// One imported struct's inherent method surface: the exporter's struct
/// row and its method signatures + function
/// ids. `target` is packed with the exporter's scope — a plain
/// struct's own row, a generic struct's TEMPLATE row (signatures spell
/// the `#<param>` placeholder rows a call site substitutes per
/// instantiation; `local` is zero — the bodies are emitted beside the
/// owner, keyed by the struct name via
/// [`PkgScope::foreign_generics`]).
/// One inherent method row of a foreign struct (the body compiler's
/// read view of the compiled data).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct GenMethodRow {
    pub(crate) name: crate::vocab::Name,
    pub(crate) params: Vec<TypeId>,
    pub(crate) ret: TypeId,
    pub(crate) fid: u32,
    pub(crate) generics: Vec<crate::vocab::Name>,
    pub(crate) marker: u8,
    pub(crate) vis: crate::vocab::types::FieldVis,
}

#[derive(Clone, Debug)]
pub(crate) struct ForeignInherent {
    pub(crate) target: TypeId,
    /// (name, argument types with the receiver excluded, return, fn
    /// local, instance-vs-struct, the method's own generic parameters)
    pub(crate) methods: Vec<crate::pkg::scope::GenMethodRow>,
    /// the type row's v36 linkage flag — an `intrinsic` type's members
    /// lower at the call site from the compiler's table
    pub(crate) is_intrinsic: bool,
    /// the owner declaration's node key (Phase 2's keyed call target)
    pub(crate) owner: Option<NodeKey>,
    /// each method row's declaration node key, parallel to `methods`
    pub(crate) method_keys: Vec<Option<NodeKey>>,
}
/// An imported module's exported GENERIC function: the owner pkg, the
/// parameter names in order, and the `#<param>`-spelled signature the
/// call site typechecks (and infers) against. `is_intrinsic` marks the
/// engine's generic rows (the launcher's `completer`) — the call
/// lowers from the compiler's table, never a mirror instantiation; an
/// `async` generic export's ret is its composed `Future<T>`.
#[derive(Clone, Debug)]
pub(crate) struct ForeignGenericFn {
    pub(crate) name: crate::vocab::Name,
    pub(crate) owner: Spec,
    pub(crate) decl_module: Vec<Box<str>>,
    pub(crate) params: Vec<crate::vocab::Name>,
    pub(crate) args: Vec<TypeId>,
    pub(crate) ret: TypeId,
    pub(crate) is_intrinsic: bool,
    /// the declaration node key (Phase 2's keyed call target)
    pub(crate) decl: Option<NodeKey>,
}
