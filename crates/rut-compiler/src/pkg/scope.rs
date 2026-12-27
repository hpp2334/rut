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
use rut_ir::{sym, IdentId};
use std::collections::HashMap;

use crate::filed::{InFile, PkgFiled};
use crate::graph::{CompileInputs, ImportIndex};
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
pub(crate) use foreigns::{
    DepMod, ForeignEnumRow, ForeignFn, ForeignGeneric, ForeignGenericFn, ForeignIface,
    ForeignInherent, GenMethodRow, InherentRow, Site,
};
pub(crate) use names::{gate_msg, NameKind, OneNameRow};

/// The kind of an own-package declaration binding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DeclKind {
    Fn,
    Struct,
    Enum,
    Interface,
    Alias,
    Const,
}

/// One own-package name → declaration key binding (PkgScope keeps only
/// these; the declaration rows live in `Build::decls`).
#[derive(Clone, Debug)]
pub(crate) struct DeclBinding {
    pub(crate) key: crate::keyed::NodeKey,
    pub(crate) name: rut_ir::Name,
    pub(crate) kind: DeclKind,
}

/// What a name denotes — the declaration's node or row; its type is
/// asked of `Types`.
pub(crate) enum Binding {
    /// a `const`: the module that declares it (an own-import binding's
    /// target, or the const's home) and the declared row
    Const(ModuleId, crate::keyed::NodeKey),
    /// an imported crossable constant: its declaration key (the value
    /// and type are read from the declaring package's `DeclSpec::Const`)
    ForeignConst(crate::keyed::NodeKey),
    /// a free function: the FILED decl node
    Fn(InFile<Handle<FnNode>>),
    /// an imported function: the foreign row (the exporter's scope-qualified id
    /// and its signature)
    ForeignFn(crate::pkg::scope::ForeignFn),
}

pub(crate) struct PkgScope<'a> {
    /// the package this scope names — its files (the declaration
    /// nodes' reads), its module tree, its spec and manifest facts
    pkg: &'a Pkg,
    /// level 1's source: what each file's imports bound — the ONE
    /// classification, moved in from the compile's inputs
    imported: ImportIndex,
    // ---- level 1 — the file's import bindings ----
    /// imported functions, bound before body compilation:
    /// `(binding site, name)` -> signature + the exporter's
    /// scope-qualified function id. Per-file (the per-file binding
    /// law): an `import` binds ITS OWN file — file A's `import { dup }
    /// from "pkga"` and file B's `import { dup } from "pkgb"` are two
    /// live bindings.
    foreign_fns: std::collections::HashMap<(Site, IdentId), ForeignFn>,
    /// imported types: `(binding site, name)` -> the exporter's
    /// scope-qualified type id — per-file (the binding law)
    foreign_types: std::collections::HashMap<(Site, IdentId), TypeId>,
    /// imported enums: `(binding site, name)`
    /// → (the enum's type id, its members as bound) — an imported enum's
    /// member paths (`EncodeErrorKind.Depth`) resolve through this
    /// registry; the descriptor row itself rides the carried type
    /// block. Per-file (the binding law).
    foreign_enums: std::collections::HashMap<(Site, IdentId), ForeignEnumRow>,
    /// generic functions bound from imported modules' exports:
    /// `(binding site, name)` → the placeholder signature + parameter
    /// names. The call asks the emitter for the body beside the owner.
    /// Per-file (the binding law).
    foreign_generic_fns: std::collections::HashMap<(Site, IdentId), ForeignGenericFn>,
    /// generic templates bound from imported modules' surfaces (see
    /// [`ForeignGeneric`])
    foreign_generics: std::collections::HashMap<IdentId, ForeignGeneric>,
    /// imported builtin ifaces: name -> contract
    /// ifaces an imported module's exports carry:
    /// name -> the descriptor registered in this module's table. The
    /// name binds only when the module imported it — the import-both
    /// gate.
    foreign_iface_decls: std::collections::HashMap<IdentId, ForeignIface>,
    /// Dep namespaces bound by an import (`import * as math from
    /// "calc"`) — the module-qualified access forms (`math::sqrt(x)`,
    /// `math::PI`) resolve through these rows. Keyed `(binding site,
    /// namespace name)`. Per-file for the namespace spellings.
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
    // ---- levels 2–3 — the package's own declaration bindings ----
    /// own-package name bindings: `(module, name)` → declaration key
    bindings: HashMap<(ModuleId, IdentId), DeclBinding>,
    /// imported generic templates' declared impl rows (iface-object TypeIds)
    foreign_generic_impls: std::collections::HashMap<IdentId, Vec<TypeId>>,
    /// the pairs that cross INTO this consumer, keyed by the type's
    /// row: the export row's crossable list (`GenTypeRow.impls` — the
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
    alias_visiting: std::cell::RefCell<std::collections::HashSet<IdentId>>,
    alias_done: std::cell::RefCell<std::collections::HashSet<IdentId>>,
    /// The FIRST spelling of every file-scope name — the one-name
    /// registry (the per-file one-name law): `(module, name)` →
    /// (the binding kind, the item's span, the citation text when the
    /// binder is an `import` leaf — its specifier). Keyed per FILE
    /// (module ↔ file is 1:1), so sibling modules never meet. Every
    /// collect pass writes it in order (imports → types →
    /// functions/consts); the SECOND registration errors, citing the
    /// first.
    one_name: std::collections::HashMap<(ModuleId, IdentId), OneNameRow>,
    /// Every import-bound name → the modules whose files bound it
    /// (imports are per file: the binding gate for exports used from
    /// other packages). Empty = flat (the package's own imports gate
    /// everything, exactly as before).
    import_sites: std::collections::HashMap<IdentId, Vec<ModuleId>>,
    // ---- level 4 — ambient and the hints ----
    /// the prelude's primitive numeric methods: method
    /// name → `(receiver prim, lowering id)` — ambient on primitives
    builtin_impls: std::collections::HashMap<IdentId, Vec<(TypeId, rut_ir::ops::Intrinsic)>>,
    /// the prelude's import-gated names, keyed by IdentId — a
    /// resolution miss that hits it names the fix: `import { Name }
    /// from "builtin"`. Filled from the compiled prelude exports' rows.
    prelude_pubs: std::collections::HashSet<IdentId>,
}

impl<'a> PkgScope<'a> {
    /// The scope, built whole over the package the load parsed: the
    /// graph's classification (`imports`, `deps`) rides as borrows — a
    /// record the compile reads is a borrow, never a copy.
    pub(crate) fn new(pkg: &'a Pkg, imported: ImportIndex) -> PkgScope<'a> {
        PkgScope {
            pkg,
            imported,
            foreign_fns: std::collections::HashMap::new(),
            foreign_types: std::collections::HashMap::new(),
            foreign_enums: std::collections::HashMap::new(),
            foreign_generic_fns: std::collections::HashMap::new(),
            foreign_generics: std::collections::HashMap::new(),
            foreign_iface_decls: std::collections::HashMap::new(),
            foreign_mods: std::collections::HashMap::new(),
            foreign_origins: std::collections::HashMap::new(),
            decl_owner: std::collections::HashMap::new(),
            bindings: HashMap::new(),
            foreign_generic_impls: std::collections::HashMap::new(),
            foreign_impls: std::collections::HashMap::new(),
            foreign_generic_impl_params: std::collections::HashMap::new(),
            foreign_generic_templates: std::collections::HashMap::new(),
            foreign_inherents: Vec::new(),
            alias_visiting: std::cell::RefCell::new(std::collections::HashSet::new()),
            alias_done: std::cell::RefCell::new(std::collections::HashSet::new()),
            one_name: std::collections::HashMap::new(),
            import_sites: std::collections::HashMap::new(),
            builtin_impls: std::collections::HashMap::new(),
            prelude_pubs: std::collections::HashSet::new(),
        }
    }

    /// A declaration's label by its node key (the compile-side label door).
    pub(crate) fn declared_label_for_key(
        &self,
        key: &crate::keyed::NodeKey,
    ) -> Option<rut_ir::Name> {
        if let Some(b) = self.bindings.values().find(|b| &b.key == key) {
            return Some(b.name.clone());
        }
        if key.pkg != *self.own_spec() {
            return None;
        }
        let any = rut_ast::AnyHandle {
            kind: key.node.kind,
            idx: key.node.idx,
        };
        if let Some(h) = any.downcast::<rut_ast::FnNode>() {
            return Some(self.ir_name(key.module, h.get(self.ast(key.module)).name));
        }
        if let Some(h) = any.downcast::<rut_ast::ModuleConstNode>() {
            return Some(self.ir_name(key.module, h.get(self.ast(key.module)).name));
        }
        None
    }

    pub(crate) fn param_name_for_key(
        &self,
        owner: &crate::keyed::NodeKey,
        param: IdentId,
    ) -> Option<rut_ir::Name> {
        if owner.pkg != *self.own_spec() {
            return None;
        }
        let any = rut_ast::AnyHandle {
            kind: owner.node.kind,
            idx: owner.node.idx,
        };
        let ast = self.ast(owner.module);
        if let Some(h) = any.downcast::<rut_ast::StructNode>() {
            if let Some(g) = h.get(ast).generics.iter().find(|g| g.ident == param) {
                return Some(self.ir_name(owner.module, *g));
            }
        }
        if let Some(h) = any.downcast::<rut_ast::InterfaceNode>() {
            if let Some(g) = h.get(ast).generics.iter().find(|g| g.ident == param) {
                return Some(self.ir_name(owner.module, *g));
            }
        }
        if let Some(h) = any.downcast::<rut_ast::FnNode>() {
            if let Some(g) = h.get(ast).generics.iter().find(|g| g.ident == param) {
                return Some(self.ir_name(owner.module, *g));
            }
        }
        if let Some(h) = any.downcast::<rut_ast::MethodDeclNode>() {
            if let Some(g) = h.get(ast).generics.iter().find(|g| g.ident == param) {
                return Some(self.ir_name(owner.module, *g));
            }
        }
        None
    }

    /// the package's module-file map — every position joins its module
    /// file, every decl's module is the file its position names
    pub(crate) fn files(&self) -> &'a PkgFiles {
        &self.pkg.files
    }

    /// this package — the whole-package handle a door needs when one
    /// of its parts is not enough (`Build::over` takes it for the
    /// diagnostics' files)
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
    pub(crate) fn in_pkg<T>(&self, at: InFile<T>) -> PkgFiled<T> {
        PkgFiled {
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

    /// Is the name bound by any import leaf of this compilation? The
    /// binding gate for imported exports (the prelude is imported,
    /// never ambient).
    /// The S7 refusal: the name at a path head spells a PACKAGE (a
    /// manifest dep, or the reserved `builtin`) — packages are
    /// imported, never spelled as heads. `Some(msg)` names the fix;
    /// `None` = an ordinary name (the caller's ladder carries on).
    pub(crate) fn pkg_head_refusal(&self, in_: ModuleId, head: rut_ast::Name) -> Option<String> {
        let spelling = self.spelling(in_, head);
        let is_pkg = spelling == sym::ENGINE_PKG
            || self.pkg.manifest.deps.contains_key(spelling)
            || self.pkg.manifest.dev_deps.contains_key(spelling);
        is_pkg.then(|| {
            format!(
                "`{spelling}` is a package — import it first: `import * as {spelling} from \"{spelling}\"`"
            )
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
    /// arms in a resolver. Level 1: the file's import bindings (an
    /// own-package binding, an imported const or function). Level 2:
    /// the package's own declarations (its module consts, its
    /// functions, its types). The `Binding` carries the declaration's
    /// node or row, never its type — the types map structure to
    /// identity, [`Types`]' job.
    pub(crate) fn lookup(&self, in_: ModuleId, id: IdentId) -> Option<Binding> {
        // level 1 — the import bindings, per file
        if let Some(target) = self.own_import_target(in_, id) {
            if let Some(key) = self.key_in(target, id, crate::pkg::scope::DeclKind::Const) {
                return Some(Binding::Const(target, key));
            }
        }
        if let Some(leaf) = self.imported.source_leaves().find(|b| {
            b.file == in_
                && b.kind == crate::graph::LeafKind::Const
                && matches!(
                    &b.target,
                    crate::graph::ImportTarget::Dep {
                        namespace: false,
                        alias,
                        ..
                    } if *alias == id
                )
        }) {
            if let crate::graph::ImportTarget::Dep {
                pkg,
                module,
                decl: Some(node),
                namespace: false,
                alias,
                ..
            } = &leaf.target
            {
                if *alias == id {
                    return Some(Binding::ForeignConst(crate::keyed::NodeKey {
                        pkg: pkg.clone(),
                        module: *module,
                        node: *node,
                    }));
                }
            }
        }
        if let Some(f) = self.foreign_fns.get(&(Site::Module(in_), id)) {
            return Some(Binding::ForeignFn(f.clone()));
        }
        if let Some(target) = self.own_import_target(in_, id) {
            if let Some(key) = self.key_in(target, id, crate::pkg::scope::DeclKind::Fn) {
                let any = rut_ast::AnyHandle {
                    kind: key.node.kind,
                    idx: key.node.idx,
                };
                if let Some(h) = any.downcast::<rut_ast::FnNode>() {
                    return Some(Binding::Fn(InFile::new(key.module, h)));
                }
            }
        }
        // level 2 — the package's own declarations, in the module asked
        // from
        if let Some(key) = self.key_in(in_, id, crate::pkg::scope::DeclKind::Const) {
            return Some(Binding::Const(in_, key));
        }
        if let Some(key) = self.key_in(in_, id, crate::pkg::scope::DeclKind::Fn) {
            let any = rut_ast::AnyHandle {
                kind: key.node.kind,
                idx: key.node.idx,
            };
            if let Some(h) = any.downcast::<rut_ast::FnNode>() {
                return Some(Binding::Fn(InFile::new(key.module, h)));
            }
        }
        // a type, an interface, a module edge — the type resolver's
        // ladders answer them (`the resolver asks the chain`); the
        // value question misses
        None
    }

    /// The terminal miss's hints, spelled once — the ladder's four
    /// rungs in one door: the `__builtin_*` namespace law, the
    /// import-gated prelude name, another file's `use`, and the
    /// loaded-dep export no `import` of this compilation bound. `None` =
    /// genuinely unknown (the caller keeps its plain unknown-name).
    /// `in_` is the module the miss is reported in — the name was
    /// read there, and the hints name ITS fixes.
    pub(crate) fn miss_hint(
        &self,
        in_: ModuleId,
        n: rut_ast::Name,
        inputs: &CompileInputs<'_>,
    ) -> Option<String> {
        self.builtin_spelling_err(in_, n)
            .or_else(|| self.not_in_prelude_scope(in_, n))
            .or_else(|| self.use_elsewhere_hint(in_, n))
            .or_else(|| self.unbound_hint(in_, n, inputs))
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
        let key = self.modules().name(id);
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

    /// The namespace-head walk: `name` must be an own-package
    /// NAMESPACE this file imported (`import * as ns from "./y"` — a
    /// namespace leaf of the import index). Answers the namespace's
    /// module. `None` = the head names no own namespace (the caller's
    /// ladder carries on — the dep-namespace lane, then the misses).
    pub(crate) fn resolve_ns_head(&self, from: ModuleId, name: rut_ast::Name) -> Option<ModuleId> {
        self.import_index()
            .own_namespace_target(self.files(), from, name.ident)
    }

    /// Walk a qualified path's INTERIOR segments as namespace re-export
    /// children: each must be a namespace the previous module
    /// re-exports ([`ModuleTree::namespace_child`]), visible from the
    /// importing file under the crossing predicate. Answers the final
    /// module; `Err` names the first segment that is not a namespace
    /// there, with the node walked so far. `in_` is the file the
    /// segment names were written in.
    pub(crate) fn walk_ns_path(
        &self,
        in_: ModuleId,
        start: ModuleId,
        segs: &[PathSeg],
    ) -> Result<ModuleId, (rut_ast::Name, ModuleId)> {
        let mut cur = start;
        for seg in segs {
            match self
                .modules()
                .namespace_child(cur, self.spelling(in_, seg.name))
            {
                Some((child, vis)) if self.vis_crosses(in_, cur, vis) => cur = child,
                _ => return Err((seg.name, cur)),
            }
        }
        Ok(cur)
    }
}
