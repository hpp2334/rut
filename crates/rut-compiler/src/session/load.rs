//! The package value: one shape. A [`StagedPkg`] is pure data — a named
//! package. The driver's load lane (the pack flow's discovery engine
//! and the source-zip staging) yields them; the run chain adds them to
//! [`crate::Compiler`] and [`crate::Compiler::compile`] CONSUMES each
//! one into a [`Pkg`] — the parsed form the compile-time package table
//! holds. Walker-found
//! metadata (the pkg's own manifest — dep tables included) is pub data
//! on the staged value; the walk's own bookkeeping (where the pkg's
//! files live) never rides — it died with the walk's move to
//! rut-native.
//!
//! The files are ONE shape: a [`ModuleSource`] row per module file —
//! the root (`src/index.rut`, every package's root) first, then the
//! files its import edges reach. A `host function` row is an ordinary decl of that
//! source: the pkg's own compile collects the rows and lays the
//! bodyless thunks; the demand side re-reads them through
//! [`crate::LoadedPackages::host_rows`] (or the `host_rows` demand
//! query). No kind, no second body shape.
//!
//! THE PARSED-ONCE LAW lives here: a file is parsed once, when its
//! package is compiled. `Pkg::load` moves every staged text into the
//! package's module-file map and parses it into the package's own name
//! table (`Pkg.names`); every lane reads that map — no lane joins,
//! copies, or re-parses a file's text (the gate:
//! `tests/parse_once_gate.rs`).
//!
//! This module is the row vocabulary ONLY — the compiler's public
//! input face. The Bundle-reading staging (the srczip halves that turn
//! archive bytes into these rows) lives in rut-driver's run lane: this
//! crate is pure, it never reads bytes.

use crate::filed::InFile;
use crate::session::files::PkgFiles;
use rut_ast::{ItemRef, Vis};
use rut_ir::{IdentId, Interner};

use crate::identity::Spec;
use crate::manifest::Manifest;
use crate::mods::{ModuleEdges, ModuleSource};
use crate::module_tree::{ModuleId, ModuleTree, ModuleTreeBuilder, ReexportTarget};

/// One declared host row: the module name it lives under (`""` = the
/// pkg root's own surface, `"net"`, `"net/tls"`), its own name, the
/// signature, the async flag (`is_async` marks a `host async fn` —
/// the row family expands at the call site), and the declared vis
/// (`is_pub` — the export-row gate: `Vis::Pub` crosses, any narrower
/// vis is intra-package only; the row is an ordinary decl).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostRow {
    /// the module's segments relative to the pkg root, root first (empty
    /// for a row on the root surface; `["net"]` / `["net", "tls"]` under
    /// a `mod` tree)
    pub(crate) module: Box<[Box<str>]>,
    /// the row's own name (`connect`) — never path-qualified
    pub(crate) name: String,
    /// The signature as SHAPES (the shaped host contract, L5) — the
    /// structural spelling both sides of the boundary compare. The
    /// compile lane resolves them to type ids ONCE per row through
    /// `Types::shape_ty`; the demand side carries them verbatim to the
    /// embedder's contract check.
    pub(crate) params: Vec<rut_ir::types::Shape>,
    pub(crate) ret: rut_ir::types::Shape,
    pub(crate) is_async: bool,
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
    /// The scope-relative registration spelling: `name` at the root,
    /// `module::…::name` under a module (each module segment a `::`
    /// component — `["net", "tls"]` + `handshake` spells
    /// `net::tls::handshake`) — what the VM's `rut_vm::HostPkg` builder
    /// accepts and the package table's per-scope keys carry (the pkg
    /// scope prefixes at the install).
    pub fn rel_name(&self) -> String {
        let mut out = String::new();
        for seg in self.module.iter() {
            if !out.is_empty() {
                out.push_str("::");
            }
            out.push_str(seg);
        }
        if !out.is_empty() {
            out.push_str("::");
        }
        out.push_str(&self.name);
        out
    }

    /// The row's value-signature parameter shapes (the type-parameter
    /// prefixes included).
    pub fn params(&self) -> &[rut_ir::types::Shape] {
        &self.params
    }

    /// The row's return shape.
    pub fn ret(&self) -> rut_ir::types::Shape {
        self.ret
    }

    /// Whether the row is a `host async function`.
    pub fn is_async(&self) -> bool {
        self.is_async
    }

    /// The FULL registration name — `pkg::path::name` (`myhost::net::connect`).
    /// The one source for the registration string: the export rows'
    /// host ids and the expected-fns table both spell it
    /// through here; flat rows are the empty-module case — they spell
    /// `pkg::name` (`myhost::name`).
    pub(crate) fn full_name(&self, pkg: &str) -> String {
        format!("{pkg}::{}", self.rel_name())
    }
}

/// A package as the loader hands it to the compiler: its identity, its
/// module files, its manifest, its provenance. Nothing in it is parsed.
/// Pure data — the driver's load lane stages it, it is added to
/// [`crate::Compiler`] and consumed by `compile` (or the `host_rows`
/// query):
/// the texts move into the package's module-file map (the parsed-once
/// law — a file is parsed once, when its package is compiled; no lane
/// joins, copies, or re-parses a file's text).
#[derive(Clone, Debug)]
pub struct StagedPkg {
    /// the package key — the package's name and the fingerprint of its files
    pub spec: Spec,
    /// every module file — the root first, then the files its import
    /// edges reach, in name order. A `host function` row rides beside
    /// the ordinary source as an ordinary decl of its file.
    pub files: Vec<ModuleSource>,
    /// The pkg's own parsed manifest — the STRUCTURAL form every
    /// producer stamps: the walk's `rut.jsonc` read, a bundle group's
    /// in-archive manifest, a hand pkg's builder stamp (the driver's
    /// `PkgBuilder::manifest`). Json
    /// text is only a loader input; this is
    /// the one mechanism — the dep tables (`deps`, `dev-deps`) are read
    /// off it, never off pkg fields (the old flat `deps` field folded
    /// in here). For a walked pkg the WHOLE
    /// manifest rides, dev rows included, so a program root's
    /// self-build allowlist reads its own `dev-deps` back later.
    pub manifest: Manifest,
    /// the package whose `deps` row first brought this one in — the
    /// parent package's package key whose dep row declared it (a dir
    /// walk), the source-zip root whose group it rides, or `None` (a
    /// hand offer, or the walk's own root). Pure diagnostic data: the
    /// uses diagnostic's later "declared by `a`" clause reads it.
    pub declared_by: Option<Spec>,
    /// This pkg IS the engine's `builtin` tree — set by the driver's
    /// embedded constructor and its load-lane adoption (the
    /// byte-identity check lives beside the embedded tree in
    /// rut-driver). The engine-only exemptions' identity key: a pkg
    /// merely NAMED `builtin` carries no marker, the load law refuses
    /// the claim, and the gates read the marker — never the
    /// user-controlled spec string. THE MARKED TREE IS THE PRELUDE:
    /// `PackageTable::prelude` answers it, so the reserved `use` head
    /// names it and it rides every other unit as the virtual dep.
    pub engine_builtin: bool,
}

/// A package as the compile's table holds it — PARSED ONCE, at
/// compile (or in the `host_rows` demand query). The one home of a
/// package's text: the package's module-file map —
/// every file moved out of the staged [`StagedPkg`] into `files` (the
/// root file first, named `""`, then the children in module-name order,
/// named by their module names) — and the module tree laid from the
/// same rows. Every lane — the program check, the walk, the
/// decl rows, the host rows — READS this map; none parses or copies.
pub(crate) struct Pkg {
    pub(crate) spec: Spec,
    pub(crate) files: PkgFiles,
    pub(crate) modules: ModuleTree,
    pub(crate) manifest: Manifest,
    pub(crate) engine_builtin: bool,
    /// the package's own name table (N1): minted at the load, the table
    /// `PkgFiles::parse` parsed its files into; nothing writes it after
    /// the load, and each compile copies it
    pub(crate) names: Interner,
}

/// The shape, never the bytes: a package's identity and its files.
impl std::fmt::Debug for Pkg {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pkg")
            .field("spec", &self.spec)
            .field("files", &self.files.len())
            .field("engine_builtin", &self.engine_builtin)
            .finish()
    }
}

impl Pkg {
    /// Load a staged package: its texts move into the package's
    /// module-file map (nothing is cloned — a file's buffer is its own
    /// `Source`), parsed into the package's OWN name table (minted
    /// here, N1), and the module tree is laid once from the same rows.
    /// The list is ordered here — a stable sort by the rows' names
    /// ([`ModuleEdges::name_of`] of the module path), so the root row
    /// (`index.rut`) is first — and the first row must be the root.
    pub(crate) fn load(pkg: StagedPkg) -> Pkg {
        let mut names = Interner::new();
        let StagedPkg {
            spec,
            files,
            manifest,
            declared_by: _,
            engine_builtin,
        } = pkg;
        // the load orders the list: a stable sort by the rows' names,
        // so `index.rut` (name `""`) is first
        let mut files = files;
        files.sort_by(|a, b| {
            ModuleEdges::name_of(&a.module_path).cmp(&ModuleEdges::name_of(&b.module_path))
        });
        assert!(
            files.first().is_some_and(|f| f.module_path == "index.rut"),
            "a staged package carries its root module file"
        );
        // each row's module path, read off the row before the text moves
        let rows: Vec<String> = files.iter().map(|m| m.module_path.clone()).collect();
        let files = PkgFiles::parse(files, &mut names);
        // the module tree, laid ONCE from the same rows: each row's
        // node is keyed by its module path, its module path is the
        // row's own, and the re-export rows are read off the same
        // file's `export … from` edges. Row `i` IS row `i` — the
        // construction is asserted after every `add_row` (the loader
        // stages by reachability, so this holds for every loader-built
        // package; a hand-built `StagedPkg` that breaks it is a caller
        // bug, and the package load stays infallible).
        let mut builder = ModuleTreeBuilder::new();
        let (root, children) = rows
            .split_first()
            .expect("a staged package carries its root module file");
        let root_id = builder.add_row(root);
        assert_eq!(
            root_id,
            ModuleId(0),
            "a staged package's root row is the tree's root"
        );
        set_reexport_rows(&mut builder, &files, root_id, root);
        for (i, module_path) in children.iter().enumerate() {
            let id = builder.add_row(module_path);
            assert_eq!(
                id,
                ModuleId(i as u32 + 1),
                "a staged package's rows are name-ordered: `{module_path}` lands past its own name"
            );
            set_reexport_rows(&mut builder, &files, id, module_path);
        }
        let modules = builder.build();
        Pkg {
            spec,
            files,
            modules,
            manifest,
            engine_builtin,
            names,
        }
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
    files: &PkgFiles,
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
