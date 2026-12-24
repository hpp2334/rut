//! The package's names — levels 1–4 of one scope chain, asked from a
//! module (Law 2's `PkgScope`): the name-keyed tables the declare,
//! bind and body lanes read, behind private fields and doors. A scope
//! maps names to declarations; the type rows live beside it in
//! [`Types`](crate::pkg::state::Types). The chain's one question is
//! [`PkgScope::lookup`]; the tree's read doors take the module they
//! read in — the file is a parameter of every question, and the only
//! current file is a walk's own (the body compiler's, held in its
//! [`Flow`](crate::pkg::body::Flow)).
//!
//! The per-question module replaces the walk's old ambient module
//! cursor (a local misfiled as shared state). Phase 0's leak experiment
//! measured the cursor's one leak window (the skip-a-restore path in
//! the exports lay) and found no reader behind it: with and without
//! the restore, the linked programs' bytes were identical — so this
//! phase records **no bytes moved** and re-pins nothing.

use rut_ast::*;
use rut_ir::types::TypeId;
use rut_ir::IdentId;
use std::collections::HashMap;

use crate::filed::{InFile, InPkg};
use crate::graph::{BoundDep, UseIndex};
use crate::identity::Spec;
use crate::module_tree::{ModuleId, ModuleTree};
use crate::session::files::{ModuleFileSpan, PkgFiles};
use crate::session::Pkg;

mod decls;
mod foreigns;
mod labels;
mod names;

// the surface's re-exports: the records the scope's owner files
// define that are named outside `scope`
pub(crate) use decls::{
    AliasDecl, AliasTarget, DataDecl, EnumDecl, FieldRow, IfaceDeclInfo, ModuleConstRow,
};
pub(crate) use foreigns::{
    DepMod, ForeignEnumRow, ForeignFn, ForeignGeneric, ForeignGenericFn, ForeignIface,
    ForeignInherent, InherentRow, Site,
};
pub(crate) use names::{gate_msg, NameKind};

/// What a name denotes — the declaration's node or row; its type is
/// asked of `Types`.
pub(crate) enum Binding {
    /// a `const`: the module that declares it (an own-use binding's
    /// target, or the const's home) and the declared row
    Const(ModuleId, ModuleConstRow),
    /// a used constant's value row: the dep lane's `(type, bits)`
    ConstVal(TypeId, u64),
    /// a free fn: the FILED decl node
    Fn(InFile<Handle<FnNode>>),
    /// a used fn: the foreign row (the exporter's scope-qualified id
    /// and its signature)
    ForeignFn(crate::pkg::scope::ForeignFn),
}

pub(crate) struct PkgScope<'a> {
    /// the package this scope names — its files (the declaration
    /// nodes' reads), its module tree, its spec and manifest facts
    pkg: &'a Pkg,
    /// level 1's source: what each file's `use` bound — the ONE
    /// classification, moved in from the compile's inputs
    uses: UseIndex,
    /// the bound dependencies — `dep_exports`' source (the
    /// terminal-miss hint's input)
    deps: Vec<BoundDep>,
    // ---- level 1 — the file's use bindings ----
    /// used functions, bound before body compilation:
    /// `(binding site, name)` -> signature + the exporter's
    /// scope-qualified function id. Per-file (the per-file binding
    /// law): a `use` binds ITS OWN file — file A's `use pkga::{dup}`
    /// and file B's `use pkgb::{dup}` are two live bindings. Ambient
    /// primitive rows bind under [`Site::Ambient`], the wildcard site
    /// every module resolves through; the prelude's `pub` fns are
    /// use-gated.
    foreign_fns: std::collections::HashMap<(Site, IdentId), ForeignFn>,
    /// used constants (native modules: `calc::PI`):
    /// `(binding site, name)` -> (type, bits) — per-file
    foreign_consts: std::collections::HashMap<(Site, IdentId), (TypeId, u64)>,
    /// used types: `(binding site, name)` -> the exporter's
    /// scope-qualified type id — per-file (the binding law)
    foreign_types: std::collections::HashMap<(Site, IdentId), TypeId>,
    /// used enums: `(binding site, name)`
    /// → (the enum's type id, its members as bound) — a used enum's
    /// member paths (`EncodeErrorKind.Depth`) resolve through this
    /// registry; the descriptor row itself rides the carried type
    /// block. Per-file (the binding law).
    foreign_enums: std::collections::HashMap<(Site, IdentId), ForeignEnumRow>,
    /// generic fns bound from used modules' exports:
    /// `(binding site, name)` → the placeholder signature + parameter
    /// names. The call asks the emitter for the body beside the owner.
    /// Per-file (the binding law).
    foreign_generic_fns: std::collections::HashMap<(Site, IdentId), ForeignGenericFn>,
    /// generic templates bound from used modules' surfaces (see
    /// [`ForeignGeneric`])
    foreign_generics: std::collections::HashMap<IdentId, ForeignGeneric>,
    /// used prelude builtin ifaces: name -> contract
    /// ifaces a used module's exports carry:
    /// name -> the descriptor registered in this module's table. The
    /// name binds only when the module used it — the use-both gate.
    foreign_iface_decls: std::collections::HashMap<IdentId, ForeignIface>,
    /// Dep modules bound by a use (`use calc::{ math }`) — the
    /// module-qualified access forms (`math::sqrt(x)`, `math::PI`, and
    /// the pkg-rooted `calc::math::sqrt(x)`) resolve through these
    /// rows. Keyed `(binding site, module name)`; the pkg-name root
    /// binds ambient (a declared dep's tree is the whole package's naming,
    /// like the trait lane). Per-file for the module spellings.
    foreign_mods: std::collections::HashMap<(Site, IdentId), DepMod>,
    /// the origin pkg of every bound (used) name: a used
    /// type's or trait's DECLARING pkg, recorded beside the binding —
    /// the origin map covers only spliced text, a linked dep contributes
    /// no text, so its names carry their exporter's spec here
    foreign_origins: std::collections::HashMap<IdentId, Spec>,
    /// the pkg whose source declared each record/enum: spliced decls
    /// carry their splice origin, linked generics their exporter, own
    /// decls this package — the instantiation ledger's owner anchor
    /// (`(owner, decl, args)` keys are global across the graph)
    decl_owner: std::collections::HashMap<IdentId, Spec>,
    // ---- levels 2–3 — the package's own declarations ----
    /// free fn decl nodes: (name, Fn node), the node FILED — read
    /// through its own file's tree (the compile dispatch enters its file)
    fn_nodes: Vec<(rut_ir::Name, InFile<Handle<FnNode>>)>,
    /// `offer fn` names: the host-callable surface
    offers: Vec<rut_ir::Name>,
    /// the `offer fn` decl nodes (name, Fn node), the node FILED —
    /// index-aligned with [`PkgScope::offers`] — the uniqueness gate cites
    /// the first offer's module from these (the name alone cannot:
    /// sibling same-name offers share one IdentId)
    offer_nodes: Vec<(rut_ir::Name, InFile<Handle<FnNode>>)>,
    /// declared structs, in declaration order — read by id through
    /// [`PkgScope::fn_decl`]'s type-keyed siblings
    datas: Vec<(IdentId, DataDecl)>,
    /// declared enums, in declaration order
    enums: Vec<(IdentId, EnumDecl)>,
    /// type aliases: `type X = A;` / `type X = A | B;`
    aliases: Vec<AliasDecl>,
    /// declared interfaces, in declaration order (the descriptor's id
    /// indexes `Types`' trait table)
    iface_decls: Vec<(IdentId, IfaceDeclInfo)>,
    /// declared module consts, in declaration order
    module_consts: Vec<ModuleConstRow>,
    /// used generic templates' declared impl rows (iface-object TypeIds)
    foreign_generic_impls: std::collections::HashMap<IdentId, Vec<TypeId>>,
    /// the pairs that cross INTO this consumer, keyed by the type's
    /// row: the export row's crossable list (`ExportedType.impls` — the
    /// visibility-filtered view the declaring package laid), recorded
    /// at bind for every exported plain type. A `pub(pkg)` member's
    /// pair never rides it — WHETHER a pair crosses is the consumer's
    /// own verdict, and this binding is where a consumer's bindings
    /// live.
    foreign_impls: std::collections::HashMap<TypeId, Vec<u32>>,
    /// the generic impl templates' parameter names, in declaration order
    /// (the same rows as `foreign_generic_impls`; used when a carried
    /// instantiation's base name was never bound in this file)
    foreign_generic_impl_params: std::collections::HashMap<IdentId, Vec<rut_ir::Name>>,
    /// the generic type's TEMPLATE row, keyed by its base name — registered
    /// for every exported generic so a factory-carried instantiation can
    /// find the inherent surface without a source spelling of the name
    foreign_generic_templates: std::collections::HashMap<IdentId, TypeId>,
    /// inherent-method rows bound from used modules' exports: the
    /// struct-method rows a consumer's
    /// `b.append(..)` / `Logger.new(..)` resolve through — keyed by the
    /// struct's own type row (a name-keyed binding's home is the name
    /// world — Law 2)
    foreign_inherents: Vec<ForeignInherent>,
    /// The alias verdicts' memo (the one-resolution law's twin):
    /// `validate_alias` settles each declared alias's target once —
    /// pass 1b, at the declaration — and every later reader (a field,
    /// a bound, a body's spelling) reads the remembered answer. Keyed
    /// by the alias's name id (one decl per name — the conservative
    /// cross-module duplicate law). A name keys it, so it lives in the
    /// name world (Law 2); the settling lane holds the scope shared and
    /// settles through the memo's own cell.
    alias_targets: std::cell::RefCell<HashMap<IdentId, AliasTarget>>,
    /// The FIRST spelling of every file-scope name — the one-name
    /// registry (the per-file one-name law): `(module, name)` →
    /// (the binding kind, the item's span, the use head when the
    /// binder is a `use` leaf). Keyed per FILE (module ↔ file is 1:1),
    /// so sibling modules never meet. Every collect pass writes it in
    /// order (uses → types/`mod` edges → fns/consts); the SECOND
    /// registration errors, citing the first. The use head rides the
    /// tree's own `Name` — its span renders the citation.
    one_name: std::collections::HashMap<
        (ModuleId, IdentId),
        (NameKind, ModuleFileSpan, Option<rut_ast::Name>),
    >,
    /// Every `use`-bound name → the modules whose files bound it
    /// (uses are per file: the binding gate for exports used from
    /// other packages). Empty = flat (the package's own uses gate
    /// everything, exactly as before).
    use_sites: std::collections::HashMap<IdentId, Vec<ModuleId>>,
    // ---- level 4 — ambient and the hints ----
    /// the prelude's primitive numeric methods: method
    /// name → `(receiver prim, lowering id)` — ambient on primitives
    builtin_impls: std::collections::HashMap<IdentId, Vec<(TypeId, rut_ir::ops::Intrinsic)>>,
    /// the prelude's import-gated `pub` names, keyed by IdentId — a
    /// resolution miss that hits it names the fix: `use builtin::{ Name }`.
    /// Filled from the compiled prelude exports' rows.
    prelude_pubs: std::collections::HashSet<IdentId>,
    /// the prelude's `Future<T>` generic template, recorded from the
    /// compiled prelude exports whether or not this file spelled the
    /// name — the weave mints struct instances without a source `use`.
    /// One name's binding (Decision 18) — written at bind, read by
    /// `Types::mk_future`.
    future_generic: Option<ForeignGeneric>,
}

impl<'a> PkgScope<'a> {
    /// The scope, built whole over the package the load parsed: the
    /// graph's classification (`uses`, `deps`) rides as borrows — a
    /// record the compile reads is a borrow, never a copy.
    pub(crate) fn new(pkg: &'a Pkg, uses: UseIndex) -> PkgScope<'a> {
        PkgScope {
            pkg,
            uses,
            deps: Vec::new(),
            foreign_fns: std::collections::HashMap::new(),
            foreign_consts: std::collections::HashMap::new(),
            foreign_types: std::collections::HashMap::new(),
            foreign_enums: std::collections::HashMap::new(),
            foreign_generic_fns: std::collections::HashMap::new(),
            foreign_generics: std::collections::HashMap::new(),
            foreign_iface_decls: std::collections::HashMap::new(),
            foreign_mods: std::collections::HashMap::new(),
            foreign_origins: std::collections::HashMap::new(),
            decl_owner: std::collections::HashMap::new(),
            fn_nodes: Vec::new(),
            offers: Vec::new(),
            offer_nodes: Vec::new(),
            datas: Vec::new(),
            enums: Vec::new(),
            aliases: Vec::new(),
            iface_decls: Vec::new(),
            module_consts: Vec::new(),
            foreign_generic_impls: std::collections::HashMap::new(),
            foreign_impls: std::collections::HashMap::new(),
            foreign_generic_impl_params: std::collections::HashMap::new(),
            foreign_generic_templates: std::collections::HashMap::new(),
            foreign_inherents: Vec::new(),
            alias_targets: std::cell::RefCell::new(std::collections::HashMap::new()),
            one_name: std::collections::HashMap::new(),
            use_sites: std::collections::HashMap::new(),
            builtin_impls: std::collections::HashMap::new(),
            prelude_pubs: std::collections::HashSet::new(),
            future_generic: None,
        }
    }

    /// Park the bound dependencies on the scope (after `bind::deps`
    /// ran over them).
    pub(crate) fn set_deps(&mut self, deps: Vec<BoundDep>) {
        self.deps = deps;
    }

    /// Take the use index out for the binding passes (per-file bindings
    /// read it while mutating the scope).
    pub(crate) fn take_uses(&mut self) -> UseIndex {
        std::mem::replace(&mut self.uses, UseIndex::new(Vec::new(), Vec::new()))
    }

    pub(crate) fn put_uses(&mut self, uses: UseIndex) {
        self.uses = uses;
    }

    /// the package's module-file map — every position joins its module
    /// file, every decl's module is the file its position names
    pub(crate) fn files(&self) -> &'a PkgFiles {
        &self.pkg.files
    }

    /// this package — the whole-package handle a door needs when one
    /// of its parts is not enough (`Build::scratch`'s constructor
    /// takes it for the scratch's diagnostics' files)
    pub(crate) fn pkg(&self) -> &'a Pkg {
        self.pkg
    }

    /// the module tree this compilation resolves against
    pub(crate) fn modules(&self) -> &'a ModuleTree {
        &self.pkg.modules
    }

    /// this package's own pkg spec (= the module name). Every decl's
    /// origin IS its module — source crosses no boundary since
    /// splicing was retired, so the orphan rule's
    /// inputs are this spec and the bound names' exporters
    pub(crate) fn own_spec(&self) -> &Spec {
        &self.pkg.spec
    }

    /// File a declaration under ITS package — the L7 key's one mint:
    /// the node rides its module (`InFile`) and this scope's own spec.
    /// Every body, instantiation, signature and parameter key is
    /// spelled through this door, never by hand.
    pub(crate) fn in_pkg<T>(&self, at: InFile<T>) -> InPkg<T> {
        InPkg {
            pkg: self.own_spec().clone(),
            at,
        }
    }

    /// The capability keys THIS package's own manifest declares
    /// (`Builtin::declared_keys()`) — the declaring side's half of the
    /// capability contract.
    pub(crate) fn declared_keys(&self) -> Vec<&'static str> {
        self.pkg.manifest.builtin.declared_keys()
    }

    /// THIS package is the engine's own tree (the marker, set by the
    /// embedded constructor and adopted for byte-identical trees) — the
    /// one key of every engine privilege.
    pub(crate) fn engine_builtin(&self) -> bool {
        self.pkg.engine_builtin
    }

    /// Is the name bound by any `use` leaf of this compilation? The
    /// binding gate for used exports (the prelude is used, never
    /// ambient).
    pub(crate) fn used(&self, id: IdentId) -> bool {
        self.uses
            .source_leaves()
            .any(|b| b.name(self.files()).ident == id)
    }

    /// Does a `use` ITEM name this head? A qualified head spelling one
    /// of these is the cross-package spelling the position grammar
    /// refuses, and the diagnostic names the use fix.
    pub(crate) fn used_pkg_head(&self, id: IdentId) -> bool {
        self.uses.head_ids().any(|h| h == id)
    }

    /// The loaded deps' value-lane export names — the terminal-miss
    /// hint's input: a name in here that no `use` bound in this file
    /// spells the exact fix ("no `use` statement names it") instead of
    /// a plain unknown-name.
    pub(crate) fn dep_exports(&self) -> impl Iterator<Item = IdentId> + '_ {
        self.deps.iter().flat_map(|dep| {
            dep.exports
                .funcs
                .iter()
                .map(|f| f.name.id)
                .chain(dep.exports.fn_generics.iter().map(|g| g.name.id))
                .chain(dep.exports.consts.iter().map(|c| c.name.id))
                .chain(dep.exports.type_exports.iter().map(|t| t.name.id))
        })
    }

    /// the tree of module `m` — THE read door for a bare handle's span
    /// (the file is a parameter; a walk's own module rides its Flow)
    pub(crate) fn ast(&self, m: ModuleId) -> &'a Ast {
        self.files().ast(m)
    }

    /// a typed handle's own range, filed under `m` (a bare handle is a
    /// local of the walk in progress; the walk supplies its module)
    pub(crate) fn at<T: NodeStore>(&self, m: ModuleId, h: Handle<T>) -> ModuleFileSpan {
        let sp = h.span(self.ast(m));
        InFile::new(m, sp)
    }

    /// a slot-enum value's own range, filed under `m`
    /// (`ItemRef`/`ExprRef`/`TyRef`/… through `.any()`)
    pub(crate) fn at_any(&self, m: ModuleId, h: AnyHandle) -> ModuleFileSpan {
        let sp = h.span(self.ast(m));
        InFile::new(m, sp)
    }

    /// a tree name's own range, filed under `m`
    pub(crate) fn name_at(&self, m: ModuleId, n: rut_ast::Name) -> ModuleFileSpan {
        InFile::new(m, n.span)
    }

    /// The source door: an AST name's own spelling, sliced from the
    /// module file `m` it was written in. This is where a row's label
    /// comes from when the source `rut_ast::Name` is in hand — `m` is
    /// the file the name's span indexes.
    pub(crate) fn spelling(&self, m: ModuleId, n: rut_ast::Name) -> &str {
        self.text(self.name_at(m, n))
    }

    /// A position's text — the module file it belongs to, sliced at its
    /// range.
    pub(crate) fn text(&self, at: ModuleFileSpan) -> &str {
        self.files().text(at)
    }

    /// A source name paired with its spelling as an IR row label.
    /// `m` is the file the name's span indexes.
    pub(crate) fn ir_name(&self, m: ModuleId, n: rut_ast::Name) -> rut_ir::Name {
        rut_ir::Name::new(n.ident, self.spelling(m, n))
    }

    /// A param slot's annotation node — `Some` only for a named
    /// `Param` that spells a type. `p` is a LOCAL of the walk in
    /// progress (read through the walk's tree); a param of another
    /// file's decl reads through that file's tree
    /// ([`PkgScope::param_ty_in`]). `m` is the walk's own module.
    pub(crate) fn param_ty(&self, m: ModuleId, p: ParamRef) -> Option<TyRef> {
        self.param_ty_in(self.ast(m), p)
    }

    /// [`PkgScope::param_ty`] against an EXPLICIT tree — the read door for a
    /// param node of a file the walk has not entered (a callee's decl
    /// read before its window opens).
    pub(crate) fn param_ty_in(&self, ast: &Ast, p: ParamRef) -> Option<TyRef> {
        match p {
            ParamRef::Param(h) => h.get(ast).ty,
            _ => None,
        }
    }

    /// A param slot's `self`-ness — `true` for a `self` receiver,
    /// `false` for anything else.
    pub(crate) fn is_self_param(&self, p: ParamRef) -> bool {
        matches!(p, ParamRef::SelfParam(_))
    }

    // ---- the chain's one question ----

    /// What does `id` denote in module `in_`? Levels 1–4 in order —
    /// the precedence IS the order of the levels, never the order of
    /// arms in a resolver. Level 1: the file's `use` bindings (an
    /// own-package binding, a used const or fn; the ambient layer is
    /// the fallback, the per-file binding law). Level 2: the package's
    /// own declarations (its module consts, its fns, its types). The
    /// `Binding` carries the declaration's node or row, never its
    /// type — the types map structure to identity, [`Types`]' job.
    pub(crate) fn lookup(&self, in_: ModuleId, id: IdentId) -> Option<Binding> {
        // level 1 — the use bindings, per file
        if let Some(target) = self.own_use_target(in_, id) {
            if let Some(row) = self.const_in(target, id) {
                return Some(Binding::Const(target, row));
            }
        }
        for site in [Site::Module(in_), Site::Ambient] {
            if let Some((ty, bits)) = self.foreign_consts.get(&(site, id)) {
                return Some(Binding::ConstVal(*ty, *bits));
            }
        }
        for site in [Site::Module(in_), Site::Ambient] {
            if let Some(f) = self.foreign_fns.get(&(site, id)) {
                return Some(Binding::ForeignFn(f.clone()));
            }
        }
        if let Some(target) = self.own_use_target(in_, id) {
            if let Some(node) = self.fn_in(target, id) {
                return Some(Binding::Fn(node));
            }
        }
        // level 2 — the package's own declarations, in the module asked
        // from
        if let Some(row) = self.const_in(in_, id) {
            return Some(Binding::Const(in_, row));
        }
        if let Some(node) = self.fn_in(in_, id) {
            return Some(Binding::Fn(node));
        }
        // a type, an interface, a module edge — the type resolver's
        // ladders answer them (`the resolver asks the chain`); the
        // value question misses
        None
    }

    /// The terminal miss's hints, spelled once — the ladder's four
    /// rungs in one door: the `__builtin_*` namespace law, the
    /// import-gated prelude name, another file's `use`, and the
    /// loaded-dep export no `use` of this compilation bound. `None` =
    /// genuinely unknown (the caller keeps its plain unknown-name).
    /// `in_` is the module the miss is reported in — the name was
    /// read there, and the hints name ITS fixes.
    pub(crate) fn miss_hint(&self, in_: ModuleId, n: rut_ast::Name) -> Option<String> {
        self.builtin_spelling_err(in_, n)
            .or_else(|| self.not_in_prelude_scope(in_, n))
            .or_else(|| self.use_elsewhere_hint(in_, n))
            .or_else(|| self.unbound_hint(in_, n))
    }

    /// The module node a declaration belongs to — the position IS its
    /// module (the one-module law: the filed id is the node).
    pub(crate) fn mod_of(&self, at: ModuleFileSpan) -> ModuleId {
        at.file
    }

    /// The capability a row of module `id` belongs to: `Some(key)` iff THIS package is the engine's own
    /// tree AND the module's path names a key its own manifest declares.
    pub(crate) fn capability(&self, id: ModuleId) -> Option<&'static str> {
        if !self.engine_builtin() {
            return None;
        }
        let key = self.modules().key(id);
        self.declared_keys()
            .iter()
            .copied()
            .find(|k| *k == key.as_str())
    }

    /// The visibility predicate (the flat `is_pub = vis == Vis::Pub`
    /// grown up): may `from` see a decl declared in `def_mod` with
    /// visibility `vis`? [`ModuleTree::vis_crosses`] is the one law.
    pub(crate) fn vis_crosses(&self, from: ModuleId, def_mod: ModuleId, vis: Vis) -> bool {
        self.modules().vis_crosses(from, def_mod, vis)
    }

    /// The qualified-head walk: `name` must be a `mod` child of the
    /// module `from` or of one of its ancestors, nearest scope wins.
    /// Answers the child node. One extra law: the package's OWN pkg name
    /// names the root module (the only spelling that reaches the root's
    /// decls from a child — `pkg::helper` from `pkg/grid`). The shared
    /// law [`ModuleTree::head`] is the one home; this reads the
    /// package's tree and spec into it. `name`'s span indexes `from`'s file.
    pub(crate) fn resolve_mod_head(&self, from: ModuleId, name: rut_ast::Name) -> Option<ModuleId> {
        self.modules().head(from, self.spelling(from, name))
    }

    /// Walk a qualified path's INTERIOR segments as child mods: each
    /// must be a `mod` child of the module the previous segment
    /// resolved to. Answers the final module; `Err` names the first
    /// segment that is not a module there, with the node walked so far.
    /// The shared law [`ModuleTree::walk`] is the one home; this reads
    /// the package's tree into it and maps the failing index back to its
    /// identifier. `in_` is the file the segment names were written in.
    pub(crate) fn walk_mod_path(
        &self,
        in_: ModuleId,
        start: ModuleId,
        segs: &[PathSeg],
    ) -> Result<ModuleId, (rut_ast::Name, ModuleId)> {
        let segs_txt: Vec<&str> = segs.iter().map(|s| self.spelling(in_, s.name)).collect();
        self.modules()
            .walk(start, &segs_txt)
            .map_err(|(i, cur)| (segs[i].name, cur))
    }
}
