//! The compile-time package table. The run chain is the only public door
//! (`Compiler::new` / `add_pkg` / `compile` — the driver's), and this
//! table is the engine half it drives: the driver stages the world and
//! adds the rows through [`Compiler::add_pkg`], then calls
//! [`Compiler::compile`] once. The loading model is documented at
//! `docs/src/reference/loading.md`.
//!
//! **One directory is one module.** Its `rut.jsonc` names the exact
//! package it answers to; the manifest grammar itself — the JSONC
//! text and `parse_manifest` — lives one crate up in rut-driver's
//! `bundle` module; the parsed [`crate::Manifest`] data (its
//! dep tables and its error shapes) is this crate's. This module is
//! the package table that parsed manifest feeds:
//!
//! ```toml
//! [deps]
//! "gen" = { path = "dep/gen" }
//! ```
//!
//! Resolution is exact and single-step: a use path resolves only if a
//! pkg with that `name` is loaded — nothing is derived. Package
//! names are bare `[a-zA-Z0-9_]+` identifiers; a miss points at the
//! consumer manifest (`[deps]`).
//!
//! Two doors share that resolution: the raw package lookup (`resolve`)
//! and the DEP door (`resolve_dep`), which adds the nameability law on
//! top and answers a bare specifier ONCE with a typed [`DepRef`] — the
//! package beside [`DepKind`]. A loaded name passes only when the
//! consumer DECLARES it (its manifest's `deps`, plus the program
//! root's `dev-deps`); the reserved BARE NAME names the prelude — the
//! MARKED engine tree, a VIRTUAL dep every unit references and no row
//! declares. The loaded-but-undeclared miss is D5, the dedicated
//! diagnostic. An own-package specifier never reaches this door — the
//! graph resolves it against the consumer's own rows
//! ([`crate::ModuleEdges::resolve`]).
//!
//! The dep kinds: `[deps]` is today's transitively loaded table;
//! `[dev-deps]` loads only while building the pkg itself (the walk's
//! law: the dev table loads for the root only — the compiler never
//! sees one). The retired `[peer-deps]` table left the grammar (strict
//! keys) and its machinery is gone — two dep tables remain.
//!
//! The `Compiler` builder itself does no I/O — the crate's dependency line is
//! the proof (exactly `rut-ast`, `rut-abi`, `rut-wasmcheck` and
//! `wasm-encoder`); wasm hosts load in
//! memory, and the native reads ride the driver's `Fs` seam one crate
//! up (the pack lane lives there too).

mod error;
pub(crate) mod files;
mod load;

pub(crate) use error::ResolveError;
pub(crate) use load::Pkg;
pub use load::{HostBindingId, HostBindings, HostKey, HostRow, StagedPkg};

use std::borrow::Cow;
use std::collections::BTreeMap;

use rut_ast::lexer::diag::Diag;
use rut_ast::sym;

use crate::identity::Spec;
use crate::link::Linked;
use crate::module_tree::ModuleId;

/// The builder of added staged packages — the one-shot compile face.
/// The host decides what exists; the resolver maps exact specifiers.
/// The driver's run chain adds the offered pkgs here and compiles them
/// once — the compile door's own machinery, one crate up.
///
/// The parsed-once law: a file is parsed once, when its package is
/// compiled. Each [`StagedPkg`] added through [`Compiler::add_pkg`] is
/// consumed at [`Compiler::compile`] into a `Pkg` that owns the
/// package's module-file map and its own name table (`Pkg.names`,
/// minted at its load); every lane reads that map. [`Compiler::compile`]
/// copies each package's own table for its compile, so nothing is
/// shared between packages (N1, N2).
pub struct Compiler {
    staged: Vec<StagedPkg>,
}

/// One compile diagnostic with its package key and source position.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageDiag {
    pub pkg: Spec,
    pub file: String,
    pub start: u32,
    pub end: u32,
    pub kind: String,
    pub msg: String,
}

/// The one-shot compile's result: the retained typed bodies/linked
/// dispatch tables beside the parsed package view the compile consumed.
pub struct Compilation {
    pub(crate) diags: Vec<crate::session::PackageDiag>,
    pub(crate) raw_diags: Vec<Diag>,
    pub(crate) root: Spec,
    pub(crate) packages: LoadedPackages,
    pub(crate) linked: Option<Linked>,
    pub(crate) emitted: std::sync::OnceLock<Result<crate::Emitted, crate::EmitError>>,
}

impl Compilation {
    /// The compile's pure `HostKey -> HostBindingId` mapping.
    pub fn host_bindings(&self) -> &HostBindings {
        self.packages.host_bindings()
    }

    /// Package-keyed structured diagnostics (empty on a clean compile).
    pub fn diags(&self) -> &[PackageDiag] {
        &self.diags
    }

    /// Render the compile diagnostics against the parsed package files.
    pub fn render_diags(&self) -> String {
        self.packages.render_diags(&self.raw_diags)
    }

    /// The root package's flattened tagged AST JSON; `None` when the root
    /// package itself has more than one module or the compile failed.
    pub fn root_ast_json(&self) -> Option<String> {
        self.packages.root_ast_json(&self.root)
    }

    /// Structured wasm/text summary derived from `Emitted` metadata
    /// (never reparses wasm bytes).
    pub fn wasm_dump(&self) -> String {
        match self.emit_wasm() {
            Ok(emitted) => crate::wasm::dump_of(&emitted),
            Err(_) => String::new(),
        }
    }

    /// Emit the one guest core wasm module + its metadata (the result
    /// is computed once and retained on the compilation).
    pub fn emit_wasm(&self) -> Result<crate::Emitted, crate::EmitError> {
        self.emitted
            .get_or_init(|| crate::wasm::emit_wasm(self))
            .clone()
    }
}

/// The sealed read-only view of the packages a compile parsed: its
/// files are the texts diagnostics render against, and the pure host
/// binding table its compile assigned.
pub struct LoadedPackages {
    table: PackageTable,
    host_bindings: HostBindings,
}

/// the session's packages — every read door's only input
#[derive(Default)]
pub(crate) struct PackageTable {
    /// one row per loaded package: the parsed package beside the
    /// provenance the table read off the staged rows (who declared it
    /// into the program — the program's fact, never the package's)
    rows: BTreeMap<Spec, LoadedPkg>,
    /// the name index: every loaded key of one name, in key order
    by_name: BTreeMap<Box<str>, Vec<Spec>>,
}

/// The table's row: one record — the loaded package and the package
/// whose `deps` row first brought it in. Written together by
/// [`PackageTable::load`]; a map beside the rows would be two
/// structures written in lockstep.
pub(crate) struct LoadedPkg {
    pkg: Pkg,
    declared_by: Option<Spec>,
}

/// How a unit references the package a bare specifier names — the
/// dep-door's answer, spelled once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DepKind {
    /// a manifest row of the consumer names it (`deps`, or the program
    /// root's `dev-deps`)
    Declared,
    /// the prelude — the reserved head, a VIRTUAL dep: every unit
    /// references it, no row declares it
    Prelude,
}

/// THE USE-DOOR's answer: the package a head names.
#[derive(Clone, Copy)]
pub(crate) struct DepRef<'a> {
    pub(crate) pkg: &'a Pkg,
}

/// The reserved spelling — the ONE place `sym::ENGINE_PKG` is compared.
pub(crate) fn is_reserved(name: &str) -> bool {
    name == sym::ENGINE_PKG
}

impl PackageTable {
    /// Load a pkg — infallible: a [`Spec`] is valid by construction.
    /// This is the ONE place a package's source is parsed: the staged
    /// texts move into the package's module-file map, never to be copied
    /// or re-read. The staged provenance is read before the texts move,
    /// and the row is written in one piece.
    pub(crate) fn load(&mut self, pkg: StagedPkg) {
        let spec = pkg.spec.clone();
        let declared_by = pkg.declared_by.clone();
        let pkg = Pkg::load(pkg);
        if self
            .rows
            .insert(spec.clone(), LoadedPkg { pkg, declared_by })
            .is_none()
        {
            let keys = self.by_name.entry(spec.pkg().into()).or_default();
            keys.push(spec);
            keys.sort();
        }
    }

    /// The loaded pkgs, spec order (crate-private view with keys).
    pub(crate) fn packages(&self) -> impl Iterator<Item = (&Spec, &Pkg)> {
        self.rows.values().map(|row| (&row.pkg.spec, &row.pkg))
    }

    /// Exact resolution: the package key must be loaded as-is — a miss is
    /// the bare [`ResolveError::NoModule`] text.
    pub(crate) fn resolve(&self, spec: &Spec) -> Result<&Pkg, ResolveError> {
        self.rows
            .get(spec)
            .map(|row| &row.pkg)
            .ok_or_else(|| ResolveError::NoModule {
                spec: spec.to_string(),
            })
    }

    /// The name door: a package name resolves to a package when exactly
    /// one content claims it — `0` is [`ResolveError::NoModule`], `1`
    /// answers it, `2+` is the loud [`ResolveError::Ambiguous`].
    pub(crate) fn resolve_head(&self, head: &str) -> Result<&Pkg, ResolveError> {
        if !crate::manifest::valid_pkg_name(head) {
            return Err(ResolveError::BadSpec {
                spec: head.to_string(),
            });
        }
        match self.by_name.get(head).map(Vec::as_slice) {
            Some([only]) => Ok(&self.rows[only].pkg),
            Some(keys) if keys.len() > 1 => Err(ResolveError::Ambiguous {
                spec: head.to_string(),
                n: keys.len(),
                list: keys
                    .iter()
                    .map(|m| format!("`{m}`"))
                    .collect::<Vec<_>>()
                    .join(", "),
            }),
            _ => Err(ResolveError::NoModule {
                spec: head.to_string(),
            }),
        }
    }

    /// THE LABEL: the package's name while only one loaded package
    /// has it; its package key otherwise.
    /// Every loaded package key, in key order.
    pub(crate) fn specs(&self) -> Vec<Spec> {
        self.rows.keys().cloned().collect()
    }

    pub(crate) fn label<'a>(&'a self, spec: &'a Spec) -> Cow<'a, str> {
        match self.by_name.get(spec.pkg()).map(Vec::as_slice) {
            Some([only]) if only == spec && self.rows.contains_key(spec) => {
                Cow::Borrowed(spec.pkg())
            }
            _ => Cow::Owned(spec.to_string()),
        }
    }

    /// The prelude door: the loaded package the virtual dep names —
    /// THE MARKED ENGINE TREE (`engine_builtin`), never "whatever is
    /// loaded under the reserved name". A derived question over the
    /// row map — no field beside it; by byte identity at most one
    /// tree carries the marker, and the first in spec order answers.
    pub(crate) fn prelude(&self) -> Option<&Pkg> {
        self.rows
            .values()
            .map(|row| &row.pkg)
            .find(|p| p.engine_builtin)
    }

    /// Who declared a package into the program: the package whose
    /// `deps` row first brought it in — the row record's own fact
    /// ([`LoadedPkg`]), read beside the package, never a field of it.
    pub(crate) fn declared_by(&self, spec: &Spec) -> Option<&Spec> {
        self.rows.get(spec).and_then(|row| row.declared_by.as_ref())
    }

    /// The single dep-door: resolve the BARE SPECIFIER `name` FOR
    /// `consumer` and answer HOW the unit may reference it — a
    /// [`DepRef`] carrying the package beside the [`DepKind`]. The
    /// reserved name (`builtin`) names the prelude — the MARKED engine
    /// tree, a VIRTUAL dep: every unit references it, no manifest row
    /// declares it, so it passes the nameability law without one; no
    /// marked tree loaded is [`ResolveError::NoPrelude`] — the
    /// specifier refuses, it never falls through to a `deps` row. Every
    /// other name passes only when `consumer` DECLARES it —
    /// `declares`'s allowlist — otherwise D5, the dedicated
    /// loaded-but-undeclared diagnostic. `root` is the program root's
    /// package key — the one consumer whose `dev-deps` are nameable
    /// (dev tables load only for a self-build).
    pub(crate) fn resolve_dep(
        &self,
        consumer: &Spec,
        head: &str,
        root: &Spec,
    ) -> Result<DepRef<'_>, ResolveError> {
        if is_reserved(head) {
            return match self.prelude() {
                Some(pkg) => Ok(DepRef { pkg }),
                None => Err(ResolveError::NoPrelude {
                    spec: head.to_string(),
                    loaded: self.resolve_head(head).is_ok(),
                }),
            };
        }
        let pkg = self.resolve_head(head)?;
        if !self.declares(consumer, head, root) {
            // the diagnostic spells packages by their labels (the
            // declare edge included)
            let consumer_label = self.label(consumer);
            let via_label = self.declared_by(&pkg.spec).map(|m| self.label(m));
            return Err(ResolveError::not_declared(
                head,
                consumer_label.as_ref(),
                via_label.as_deref(),
            ));
        }
        Ok(DepRef { pkg })
    }

    /// The nameability allowlist: the heads `consumer` may `use` — its
    /// own manifest's `deps` table, plus `dev-deps` when
    /// the consumer IS the program root. Read off `pkg.manifest` (the
    /// STRUCTURAL form every producer stamps — the walk's jsonc read, a
    /// parsed source zip's manifest, a host's `Pkg::builder(..)` stamp /
    /// `parse_manifest(..)`), never jsonc text: a stamped pkg is the
    /// one mechanism, and hosts build worlds where no file exists.
    fn declares(&self, consumer: &Spec, head: &str, root: &Spec) -> bool {
        let Some(row) = self.rows.get(consumer) else {
            return false;
        };
        let c = &row.pkg;
        c.manifest.deps.contains_key(head)
            || (c.spec == *root && c.manifest.dev_deps.contains_key(head))
    }
}

impl Compiler {
    #[allow(clippy::new_without_default)] // the builder's one constructor
    pub fn new() -> Compiler {
        Compiler { staged: Vec::new() }
    }

    /// Builder step: add one staged package. Pure data movement —
    /// nothing is parsed until `compile` consumes the builder.
    pub fn add_pkg(&mut self, pkg: StagedPkg) {
        self.staged.push(pkg);
    }

    /// The one terminal: consume the builder, parse each added
    /// package once, gate/compile/link, and answer the compilation.
    /// It carries the whole program check — `root` is offered, every
    /// loaded package's `use` heads resolve, and the manifest graph
    /// gates (parse panels, file cycles, doubled spellings) — then
    /// compiles packages in topological order, each resolving its own
    /// imports over its own trees and its dependencies' compiled data,
    /// and links. Every diagnostic lands in [`Compilation::diags`];
    /// the linked program is present only when the list is empty. Each
    /// package compile copies its own package's name table (N2) —
    /// nothing accumulates across compiles.
    pub fn compile(self, root: &Spec) -> Compilation {
        let mut table = PackageTable::default();
        for pkg in self.staged {
            table.load(pkg);
        }
        let host_bindings = crate::host::bindings_of(&table);
        let outcome = crate::graph::Walk::compile(&table, root, &host_bindings);
        let package_diags: Vec<PackageDiag> = outcome
            .diags
            .iter()
            .map(|d| {
                let pkg = d
                    .file
                    .as_deref()
                    .and_then(|file| {
                        table
                            .rows
                            .iter()
                            .find(|(spec, _)| {
                                let label = table.label(spec);
                                file == label.as_ref() || file.starts_with(&format!("{label}/"))
                            })
                            .map(|(spec, _)| spec.clone())
                    })
                    .unwrap_or_else(|| root.clone());
                PackageDiag {
                    pkg,
                    file: d.file.clone().unwrap_or_default(),
                    start: d.span.lo,
                    end: d.span.hi,
                    kind: "error".to_string(),
                    msg: d.msg.clone(),
                }
            })
            .collect();
        Compilation {
            diags: package_diags,
            raw_diags: outcome.diags,
            root: root.clone(),
            packages: LoadedPackages {
                table,
                host_bindings,
            },
            linked: outcome.linked,
            emitted: std::sync::OnceLock::new(),
        }
    }
}

impl LoadedPackages {
    /// Parse staged packages once into the read-only view (the demand
    /// side's pre-compile door — no compile, no link).
    pub fn from_staged(pkgs: Vec<StagedPkg>) -> LoadedPackages {
        let mut table = PackageTable::default();
        for pkg in pkgs {
            table.load(pkg);
        }
        let host_bindings = crate::host::bindings_of(&table);
        LoadedPackages {
            table,
            host_bindings,
        }
    }

    /// The pure compiler host binding table (`HostKey <-> HostBindingId`).
    pub fn host_bindings(&self) -> &HostBindings {
        &self.host_bindings
    }

    /// Every parsed package's declared host rows, in spec order: the
    /// `host fn` decls lowered through the one row-lowering. A file
    /// that did not parse contributes no rows (the compile reports the
    /// syntax).
    pub fn host_rows(&self) -> Vec<(Spec, Vec<HostRow>)> {
        self.table
            .packages()
            .map(|(spec, pkg)| {
                (
                    spec.clone(),
                    crate::host::rows_of(&pkg.files, spec, pkg.engine_builtin),
                )
            })
            .collect()
    }

    /// Every loaded package key, in key order.
    pub fn specs(&self) -> Vec<Spec> {
        self.table.specs()
    }

    /// The loaded package keys claiming `name`, in key order.
    pub fn specs_named(&self, name: &str) -> Vec<Spec> {
        self.table
            .rows
            .values()
            .filter(|row| row.pkg.spec.pkg() == name)
            .map(|row| row.pkg.spec.clone())
            .collect()
    }

    /// The marked engine prelude's package key, if loaded.
    pub fn engine_builtin_spec(&self) -> Option<&Spec> {
        self.table.prelude().map(|pkg| &pkg.spec)
    }

    /// One package module's exact module path (`index.rut`, `net/index.rut`).
    pub fn module_path(&self, spec: &Spec, module: ModuleId) -> Option<&str> {
        let pkg = &self.table.rows.get(spec)?.pkg;
        ((module.0 as usize) < pkg.files.len()).then(|| pkg.modules.module_path(module))
    }

    /// Resolve an exact source host locator `(package_name, module_path, leaf)`
    /// to the compiler `HostKey` — unique package name, exact module path
    /// (`row_of_module_path`), refusing doubled spellings; `None` unless
    /// the package declares that `Linkage::Host` row.
    pub fn host_locator(&self, package: &str, module_path: &str, leaf: &str) -> Option<HostKey> {
        let specs = self.specs_named(package);
        let [spec] = specs.as_slice() else {
            return None;
        };
        self.host_key_in(spec, module_path, leaf)
    }

    /// Resolve an exact source host locator within one package key.
    pub fn host_key_in(&self, spec: &Spec, module_path: &str, leaf: &str) -> Option<HostKey> {
        let pkg = &self.table.rows.get(spec)?.pkg;
        if !pkg.modules.doubled().is_empty() {
            return None;
        }
        let module = pkg.modules.row_of_module_path(module_path)?;
        let key = HostKey::for_decl(spec, module, leaf, pkg.engine_builtin);
        crate::host::rows_of(&pkg.files, spec, pkg.engine_builtin)
            .iter()
            .any(|row| row.key() == &key)
            .then_some(key)
    }

    /// How many packages the view holds — the `Debug` read.
    pub fn package_count(&self) -> usize {
        self.table.rows.len()
    }

    /// The root package's flattened AST JSON when that package is a
    /// single module file; `None` for a multi-module root or missing pkg.
    pub(crate) fn root_ast_json(&self, root: &Spec) -> Option<String> {
        let pkg = self.table.resolve(root).ok()?;
        pkg.files.root_ast_json()
    }

    /// Render diagnostics against this view's own files: every
    /// loaded file's text is its module file's own `Source` (borrowed
    /// here, never copied), keyed by the diag's file string — the one
    /// spelling `diag_file` lays (`label` for a root, `label/<module name>`
    /// for a child). A diag whose file nothing loaded here renders
    /// position-only (the renderer's own rule).
    pub fn render_diags(&self, diags: &[Diag]) -> String {
        let mut sources: BTreeMap<String, &str> = BTreeMap::new();
        for row in self.table.rows.values() {
            let pkg = &row.pkg;
            let label = self.table.label(&pkg.spec);
            for m in pkg.files.modules() {
                let whole = pkg.files.module_file_span(m);
                sources.insert(
                    crate::graph::diag_file(&label, pkg.files.name(m)),
                    pkg.files.text(whole),
                );
            }
        }
        rut_ast::lexer::diag::render_diags_grouped(diags, &sources, None)
    }
}

/// Parse staged packages once and answer their declared host rows
/// (the `Bundle::expected_host_fns` / `host_pkg_ctx` lane — declared
/// rows without compiling).
pub fn host_rows(pkgs: Vec<StagedPkg>) -> Vec<(Spec, Vec<HostRow>)> {
    LoadedPackages::from_staged(pkgs).host_rows()
}
