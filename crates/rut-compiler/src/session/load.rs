//! The package value: one shape. The package model (rut-driver) owns the
//! parsed module documents, the package name table, the manifest data and
//! provenance; [`crate::PackageInput`] is the one contract this crate
//! consumes — statically dispatched (`P: PackageInput`). [`Pkg`] is the
//! compile-time transient projection: borrowed docs/name table plus the
//! owned module tree and package key.
//!
//! THE PARSED-ONCE LAW lives in the package model: a file is parsed once,
//! when its package is constructed. `Pkg::load` borrows the parsed docs and
//! lays the module-file map and module tree; every lane reads that map — no
//! lane joins, copies, or re-parses a file's text (the gate:
//! `tests/parse_once_gate.rs`).
//!
//! This module holds the host-row vocabulary; the package input trait is
//! `input.rs`, and the Bundle-reading staging lives in rut-driver's package
//! model: this crate is pure, it never reads bytes or parses source.

use crate::filed::InFile;
use crate::input::PackageInput;
use crate::session::files::PkgFiles;
use rut_ast::{Doc, IdentId, Interner, ItemRef, Vis};
use std::collections::BTreeMap;

use crate::key::Spec;
use crate::mods::ModuleEdges;
use crate::module_tree::{ModuleId, ModuleTree, ModuleTreeBuilder, ReexportTarget};

/// The computed runtime id of one host binding (`u32(hash(Spec, RowHash))`).
/// Every declared host function row carries one; the engine never sees the
/// compiler's `HostKey`.
#[repr(transparent)]
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug, Default)]
pub(crate) struct HostBindingId(pub(crate) u32);

impl HostBindingId {
    /// The id for raw bits (the decode direction — fixtures, the driver's
    /// mapping pass). No validation: the shared binding-id law assigns
    /// every id.
    #[inline]
    pub(crate) const fn from_bits(bits: u32) -> HostBindingId {
        HostBindingId(bits)
    }

    /// The raw bits (the encode direction — indexing doors).
    #[inline]
    pub(crate) const fn as_bits(self) -> u32 {
        self.0
    }
}

impl std::fmt::Display for HostBindingId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// The compiler-side identity of one host row: its package, its module
/// row and its leaf name. The engine never sees this value; the Linker
/// resolves it to the computed `HostBindingId` and emits only that plus a
/// display label.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct HostKey {
    /// the owning package's identity
    pub(crate) spec: Spec,
    /// the declaring module row (`ModuleId(0)` is forced for the marked
    /// engine prelude's flat host pkg)
    pub(crate) module: ModuleId,
    /// the row's leaf name (`connect`, `reflect_type_name`, `trace_length`)
    pub(crate) name: Box<str>,
}

impl HostKey {
    /// The declaration-derived constructor: the engine prelude's flat
    /// host namespace forces `ModuleId(0)`; every other package keeps
    /// the declaring module row.
    pub(crate) fn for_decl(
        spec: &Spec,
        module: ModuleId,
        name: &str,
        engine_builtin: bool,
    ) -> HostKey {
        HostKey {
            spec: spec.clone(),
            module: if engine_builtin { ModuleId(0) } else { module },
            name: name.into(),
        }
    }

    /// The explicit constructor for the engine's flat `builtin` host pkg:
    /// the builtin package spec with `ModuleId(0)`.
    pub(crate) fn builtin(spec: &Spec, leaf: &str) -> HostKey {
        HostKey {
            spec: spec.clone(),
            module: ModuleId(0),
            name: leaf.into(),
        }
    }

    /// The display-only label (`pkg:module:leaf`, `pkg:leaf` at the
    /// root, e.g. `builtin:reflect_type_name`). Derived once from the
    /// compiler's module-path metadata; no lookup ever parses it.
    pub(crate) fn display(&self, module_path: &str) -> Box<str> {
        let mut out = String::new();
        out.push_str(self.spec.pkg());
        let module = crate::mods::ModuleEdges::name_of(module_path);
        if !module.is_empty() {
            out.push(':');
            out.push_str(&module);
        }
        out.push(':');
        out.push_str(&self.name);
        out.into()
    }
}

/// One declared host row: its key, the signature as shapes, and the
/// declared vis (`is_pub` — the export-row gate: `Vis::Pub` crosses, any
/// narrower vis is intra-package only; the row is an ordinary decl). A
/// `host async fn`'s ret shape is `Shape::future(answer)` — the
/// asyncness is the type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HostRow {
    /// the compiler-side host identity
    pub(crate) key: HostKey,
    /// The signature as SHAPES (the shaped host contract, L5) — the
    /// structural spelling both sides of the boundary compare. The
    /// compile lane resolves them to type ids ONCE per row through
    /// `Types::shape_ty`; the demand side carries them verbatim to the
    /// embedder's contract check.
    pub(crate) params: Vec<rut_abi::shape::Shape>,
    pub(crate) ret: rut_abi::shape::Shape,
    /// the row's declared TYPE parameters (`pub host fn f<T>()`) —
    /// the compiler's own lane. The wire `params` lead with one `u32`
    /// per type parameter (the linked type id crosses prepended), so
    /// the engine binding's Rust shape is unchanged; this count tells
    /// the surface builder how many of `params` those are.
    pub(crate) type_params: usize,
    /// the row's spelled visibility: `pub host fn` lays an export row
    /// (the qualified-use leaf gate reads the same spelling), a bare
    /// `host fn` stays intra-package — the thunk still exists and the
    /// embedder still binds it.
    pub(crate) is_pub: bool,
}

impl HostRow {
    /// The row's compiler-side host identity.
    pub(crate) fn key(&self) -> &HostKey {
        &self.key
    }

    /// The row's value-signature parameter shapes (the type-parameter
    /// prefixes included).
    pub(crate) fn params(&self) -> &[rut_abi::shape::Shape] {
        &self.params
    }

    /// The row's declared type-parameter count.
    pub(crate) fn type_params(&self) -> usize {
        self.type_params
    }

    /// The row's leaf name.
    pub(crate) fn name(&self) -> &str {
        &self.key.name
    }
}

/// The pure compiler binding pass's answer: every declared host row's
/// `HostKey` mapped to the one computed `HostBindingId` law —
/// `u32(hash(Spec, RowHash))` over the shared `rut-abi::provider` row
/// descriptor — so the public mapping, the emitted demand and the guest
/// import field all spell the same id. No dense counter exists.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct HostBindings {
    ids: BTreeMap<HostKey, HostBindingId>,
}

impl HostBindings {
    pub(crate) fn from_entries(
        entries: impl IntoIterator<Item = (HostKey, HostBindingId)>,
    ) -> HostBindings {
        let mut ids = BTreeMap::new();
        for (key, id) in entries {
            ids.insert(key, id);
        }
        HostBindings { ids }
    }

    /// The computed binding id of one host key, if the loaded packages
    /// declare that row.
    pub(crate) fn id(&self, key: &HostKey) -> Option<HostBindingId> {
        self.ids.get(key).copied()
    }
}

/// A package as the compile's table holds it — a BORROWED view of the
/// package model's parsed docs and name table plus the transient facts
/// the compile needs: the dep/dev-dep head snapshots, the capability keys,
/// the owned module tree and the package key. Never a second package model.
pub(crate) struct Pkg<'a> {
    pub(crate) spec: Spec,
    pub(crate) files: PkgFiles<'a>,
    pub(crate) modules: ModuleTree,
    /// transient snapshot of the manifest `deps` heads
    pub(crate) deps: Vec<String>,
    /// transient snapshot of the manifest `dev-deps` heads
    pub(crate) dev_deps: Vec<String>,
    /// transient snapshot of the declared capability keys (`builtin`)
    pub(crate) capabilities: Vec<String>,
    pub(crate) engine_builtin: bool,
    /// the package model's own name table the docs were parsed into
    pub(crate) names: &'a Interner,
}

/// The shape, never the bytes: a package's identity and its files.
impl std::fmt::Debug for Pkg<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pkg")
            .field("spec", &self.spec)
            .field("files", &self.files.len())
            .field("engine_builtin", &self.engine_builtin)
            .finish()
    }
}

impl<'a> Pkg<'a> {
    /// Load the transient compile view of one package-model row: borrow
    /// its parsed docs and name table, sort the module rows by module name
    /// (root first), and lay the module tree once. The package model owns
    /// the docs and parses nothing here.
    pub(crate) fn load<P: PackageInput>(pkg: &'a P) -> Pkg<'a> {
        let spec = pkg.spec().clone();
        let deps: Vec<String> = pkg.deps().map(str::to_string).collect();
        let dev_deps: Vec<String> = pkg.dev_deps().map(str::to_string).collect();
        let capabilities: Vec<String> = pkg.capabilities().map(str::to_string).collect();
        let engine_builtin = pkg.engine_builtin();
        let names = PackageInput::names(pkg);
        let mut modules: Vec<(&'a str, &'a Doc)> = pkg.modules().collect();
        // the load orders the list: a stable sort by the rows' names,
        // so `index.rut` (name `""`) is first
        modules.sort_by(|a, b| ModuleEdges::name_of(a.0).cmp(&ModuleEdges::name_of(b.0)));
        assert!(
            modules.first().is_some_and(|m| m.0 == "index.rut"),
            "a package carries its root module file"
        );
        let rows: Vec<String> = modules.iter().map(|m| m.0.to_string()).collect();
        let files = PkgFiles::from_parsed(modules);
        // the module tree, laid ONCE from the same rows: each row's
        // node is keyed by its module path, its module path is the
        // row's own, and the re-export rows are read off the same
        // file's `export … from` edges.
        let mut builder = ModuleTreeBuilder::new();
        let (root, children) = rows
            .split_first()
            .expect("a package carries its root module file");
        let root_id = builder.add_row(root);
        assert_eq!(
            root_id,
            ModuleId(0),
            "a package's root row is the tree's root"
        );
        set_reexport_rows(&mut builder, &files, root_id, root);
        for (i, module_path) in children.iter().enumerate() {
            let id = builder.add_row(module_path);
            assert_eq!(
                id,
                ModuleId(i as u32 + 1),
                "a package's rows are name-ordered: `{module_path}` lands past its own name"
            );
            set_reexport_rows(&mut builder, &files, id, module_path);
        }
        let modules = builder.build();
        Pkg {
            spec,
            files,
            modules,
            deps,
            dev_deps,
            capabilities,
            engine_builtin,
            names,
        }
    }

    /// Does this package's manifest declare dependency head `head`?
    pub(crate) fn declares_dep(&self, head: &str) -> bool {
        self.deps.iter().any(|d| d == head)
    }

    /// Does this package's manifest declare dev-dependency head `head`?
    pub(crate) fn declares_dev_dep(&self, head: &str) -> bool {
        self.dev_deps.iter().any(|d| d == head)
    }

    /// Does this package's manifest declare the capability `key`?
    pub(crate) fn declares_capability(&self, key: &str) -> bool {
        self.capabilities.iter().any(|c| c == key)
    }

    /// the first root item of `module` whose name's ident is `id` —
    /// the dep lookup the graph's import resolution asks once per leaf
    /// (the leaf's classification, the dep lanes' gates, the own
    /// lane's reads). An exported decl names itself; a non-private
    /// edge names each LOCAL name it binds at the file's root (the
    /// re-export rows the tree carries); a private edge binds only.
    /// Each answer is a loop over the file's item list comparing ids —
    /// the tree is the index (Law 1), nothing is built from it.
    pub(crate) fn decl_named(&self, module: ModuleId, id: IdentId) -> Option<InFile<ItemRef>> {
        let ast = self.files.ast(module);
        for &it in self.files.items(module) {
            let named = match it {
                ItemRef::Import(h) => {
                    let d = h.get(ast);
                    d.vis() != Vis::Self_ && d.local_names().any(|n| n.ident == id)
                }
                ItemRef::Fn(h) => h.get(ast).name.ident == id,
                ItemRef::Alias(h) => h.get(ast).name.ident == id,
                ItemRef::ModuleConst(h) => h.get(ast).name.ident == id,
                ItemRef::Enum(h) => h.get(ast).name.ident == id,
                ItemRef::Struct(h) => h.get(ast).name.ident == id,
                ItemRef::Interface(h) => h.get(ast).name.ident == id,
                _ => false,
            };
            if named {
                return Some(InFile::new(module, it));
            }
        }
        None
    }

    /// every module declaring `id` at its root, in row order — the
    /// "declared in module `x`" hint
    pub(crate) fn modules_declaring(&self, id: IdentId) -> impl Iterator<Item = ModuleId> + '_ {
        self.files
            .modules()
            .filter(move |&m| self.decl_named(m, id).is_some())
    }
}

/// Feed one module file's `export … from` edges into its tree node —
/// each row sliced off the file's own import items (the shared,
/// editor-built [`ModuleTree`] keeps them as text — Law 1's stated
/// boundary: every `Name`'s own span, joined with its file's text).
/// A private `import` is no row (it binds, never re-exports); an
/// `export`/`export(pkg)` edge is — its vis rides the row.
fn set_reexport_rows(
    builder: &mut ModuleTreeBuilder,
    files: &PkgFiles<'_>,
    id: ModuleId,
    module_path: &str,
) {
    let ast = files.ast(id);
    let from = module_path.to_string();
    let mut rows: Vec<(String, Vis, ReexportTarget)> = Vec::new();
    for it in files.items(id) {
        let ItemRef::Import(h) = it else {
            continue;
        };
        let d = h.get(ast);
        let vis = d.vis();
        if vis == Vis::Self_ {
            continue;
        }
        let spec = d.spec.text.clone();
        match &d.clause {
            rut_ast::ImportClause::Named(names) => {
                for n in names {
                    let local = files.text(InFile::new(id, n.alias.unwrap_or(n.name).span));
                    let leaf = files.text(InFile::new(id, n.name.span)).to_string();
                    let target = reexport_target(&from, &spec, leaf);
                    rows.push((local.to_string(), vis, target));
                }
            }
            rut_ast::ImportClause::Namespace(n) => {
                let local = files.text(InFile::new(id, n.span)).to_string();
                // a namespace re-export names the target module's
                // SURFACE (the namespace law) — a bare specifier
                // crosses to the dependency, an own specifier lays a
                // Namespace row (`namespace_child`'s answer)
                let target = match rut_ast::parser::spec_kind(&spec) {
                    Ok(rut_ast::parser::SpecKind::Bare) => {
                        ReexportTarget::Foreign(spec.into(), local.clone().into())
                    }
                    Ok(_) => {
                        let stem = ModuleEdges::resolve(&from, &spec).unwrap_or_default();
                        let segs: Vec<Box<str>> = if stem.is_empty() {
                            Vec::new()
                        } else {
                            stem.split('/').map(Box::from).collect()
                        };
                        ReexportTarget::Namespace(segs)
                    }
                    Err(_) => ReexportTarget::Foreign(spec.into(), local.clone().into()),
                };
                rows.push((local, vis, target));
            }
        }
    }
    builder.set_reexports(
        id,
        rows.iter()
            .map(|(name, vis, target)| (name.as_str(), *vis, target.clone())),
    );
}

/// what one re-export edge names, resolved against the package's own
/// rows: a bare specifier crosses to the dependency (the dep's name,
/// the leaf as its barrel spells it); an own specifier names the
/// target row — its name segments, and the leaf
fn reexport_target(from: &str, spec: &str, leaf: String) -> ReexportTarget {
    match rut_ast::parser::spec_kind(spec) {
        Ok(rut_ast::parser::SpecKind::Bare) => ReexportTarget::Foreign(spec.into(), leaf.into()),
        Ok(_) => {
            let stem = ModuleEdges::resolve(from, spec).unwrap_or_default();
            let segs: Vec<Box<str>> = if stem.is_empty() {
                Vec::new()
            } else {
                stem.split('/').map(Box::from).collect()
            };
            ReexportTarget::Own(segs, leaf.into())
        }
        // the grammar already refused a malformed spelling (P8) — the
        // row stands on the escape sentence's fork
        Err(_) => ReexportTarget::Foreign(spec.into(), leaf.into()),
    }
}
