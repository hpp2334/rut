//! The compile-time package table. The run chain is the only public door
//! (`Compiler::new` / `load` / `compile` — the driver's), and this
//! table is the engine half it drives: the driver stages the world and
//! loads the rows through [`Compiler::load`], then calls
//! [`Compiler::compile`]. The loading model is documented at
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
//! and the USE door (`resolve_use`), which adds the nameability law on
//! top and answers each head ONCE with a typed [`DepRef`] — the package
//! beside [`DepKind`]. A loaded head passes only when the consumer
//! DECLARES it (its manifest's `deps`, plus the program root's
//! `dev-deps`); the reserved head names the prelude — the MARKED
//! engine tree, a VIRTUAL dep every unit references and no row
//! declares. The loaded-but-undeclared miss
//! is D5, the
//! dedicated diagnostic. The sibling `own_use_head` answers the
//! own-package lane: a use head that is no declared dep may name the
//! consumer's OWN package — its spec (the root module) or a `mod` edge
//! visible-walked from the importing file.
//!
//! The dep kinds: `[deps]` is today's transitively loaded table;
//! `[dev-deps]` loads only while building the pkg itself (the walk's
//! law: the dev table loads for the root only — the compiler never
//! sees one). The retired `[peer-deps]` table left the grammar (strict
//! keys) and its machinery is gone — two dep tables remain.
//!
//! The `Compiler` itself does no I/O — the crate's dependency line is
//! the proof (exactly `rut-ast` + `rut-ir`); wasm hosts load in
//! memory, and the native reads ride the driver's `Fs` seam one crate
//! up (the pack lane lives there too).

mod error;
pub(crate) mod files;
mod load;

pub(crate) use error::ResolveError;
pub(crate) use load::Pkg;
pub use load::{HostRow, StagedPkg};

use std::borrow::Cow;
use std::collections::BTreeMap;

use rut_ast::lexer::diag::Diag;
use rut_ast::lexer::span::Span;
use rut_ir::sym;
use rut_ir::Interner;

use crate::identity::Spec;
use crate::module_tree::ModuleId;
use crate::GraphOutput;

/// A program-check failure — the resolver's error text with the
/// file-prefix shape the driver reports.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProgramError(String);

impl std::fmt::Display for ProgramError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ProgramError {}

impl ProgramError {
    pub(crate) fn new(msg: impl Into<String>) -> ProgramError {
        ProgramError(msg.into())
    }
}

/// The business-owned package table — THE SESSION. The host decides what
/// exists; the resolver maps exact specifiers. The driver's run chain
/// loads the offered pkgs here and walks the graph over them — the
/// compile door's own machinery, one crate up.
///
/// The parsed-once law: a file is parsed once, when its package is
/// loaded. Each [`StagedPkg`] is consumed at [`Compiler::load`] into a
/// `Pkg` that owns the package's module-file map, and every lane reads
/// that map. The session owns ONE name table — every load interns into
/// it, and [`Compiler::compile`] lends it to each graph stage as `&mut`.
#[derive(Default)]
pub struct Compiler {
    table: PackageTable,
    /// the session's ONE interner: the loads' parses interned here,
    /// the stages ride it, and ids compare across every unit
    names: Interner,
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

/// How a unit references the package a `use` head names — the use-door's
/// answer, spelled once.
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
    pub(crate) fn load(&mut self, pkg: StagedPkg, names: &mut Interner) {
        let spec = pkg.spec.clone();
        let declared_by = pkg.declared_by.clone();
        let pkg = Pkg::load(pkg, names);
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

    /// The single use-door: resolve `head` FOR `consumer` and answer
    /// HOW the unit may reference it — a [`DepRef`] carrying the package
    /// beside the [`DepKind`]. The reserved head names the prelude — the
    /// MARKED engine tree, a VIRTUAL dep: every unit references it, no
    /// manifest row declares it, so it passes the nameability law
    /// without one; no marked tree loaded is [`ResolveError::NoPrelude`]
    /// — the head refuses, it never falls through to a `deps` row (the
    /// grammar refuses one for this name). Every other head passes only
    /// when `consumer` DECLARES it — `declares`'s allowlist — otherwise
    /// D5, the dedicated loaded-but-undeclared diagnostic. `root` is
    /// the program root's package key — the one consumer whose `dev-deps`
    /// are nameable (dev tables load only for a self-build).
    pub(crate) fn resolve_use(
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

    /// The own-package answer for a use head — the sibling the use
    /// validation consults beside `resolve_use`. `Some` when the
    /// CONSUMER's own package claims the head: a `mod` edge
    /// visible-walked from `from` (the importing file's mod path; the
    /// current module first, then the ancestors, nearest wins — the
    /// qualified positions' walk exactly), or the consumer's OWN name
    /// naming the root module. The walk ignores edge visibility: mod
    /// edges are intra-package namespaces, the LEAF gate decides what
    /// crosses. A flat package (no mod children) claims nothing — its
    /// own name was never a legal use head there. The shared law
    /// [`crate::ModuleTree::head`] is the one home: the pkg's module
    /// tree rides in, the package's own name lives IN the tree.
    pub(crate) fn own_use_head(
        &self,
        consumer: &Spec,
        head: &str,
        from: ModuleId,
    ) -> Option<ModuleId> {
        let pkg = self.resolve(consumer).ok()?;
        pkg.modules.head(from, head)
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
    pub fn new() -> Compiler {
        Compiler::default()
    }

    /// Load a pkg — infallible: a [`Spec`] is valid by construction.
    /// This is the ONE place a package's source is parsed: the staged
    /// texts move into the package's module-file map, never to be copied
    /// or re-read.
    pub fn load(&mut self, pkg: StagedPkg) {
        let Self { table, names } = self;
        table.load(pkg, names);
    }

    /// The loaded pkgs' specs, in spec order. (The parsed packages
    /// themselves are the session's — rows are asked of the session:
    /// [`Compiler::host_rows`].)
    pub fn specs(&self) -> impl Iterator<Item = &Spec> + '_ {
        self.table.rows.keys()
    }

    /// Compile `root` and its transitive uses. The stages borrow the
    /// session's name table: it is lent to each stage as `&mut`, so a
    /// later compile (or load) sees every id.
    pub fn compile(&mut self, root: &Spec) -> GraphOutput {
        let graph = {
            let Self { table, names } = self;
            crate::graph::compile_pkgs(table, root, names)
        };
        let diags = graph.diags.clone();
        if !diags.is_empty() || !graph.has(root) {
            return GraphOutput {
                diags,
                program: None,
            };
        }
        match crate::link::Linker::link(graph.into_programs()) {
            Ok(mut p) => {
                // the rendered trace label is the USER's program (the entry
                // package), never the first post-order dependency (which is
                // the engine's `builtin` pkg in every world)
                p.name = self.table.label(root).into_owned();
                GraphOutput {
                    diags,
                    program: Some(p),
                }
            }
            Err(e) => {
                let mut diags = diags;
                diags.push(Diag::new(Span::new(0, 0), format!("link: {e}")));
                GraphOutput {
                    diags,
                    program: None,
                }
            }
        }
    }

    /// One loaded package's derived host rows (the demand side's
    /// door): the `host fn` decls of the package the compile reads —
    /// its module-file map — lowered through the one row-lowering. A
    /// file that did not parse contributes no rows (the compile reports
    /// the syntax).
    pub fn host_rows(&self, spec: &Spec) -> Vec<HostRow> {
        self.table
            .resolve(spec)
            .map(|pkg| crate::host::rows_of(&pkg.files, &pkg.modules))
            .unwrap_or_default()
    }

    /// Render diagnostics against the SESSION's own files: every
    /// loaded file's text is its module file's own `Source` (borrowed
    /// here, never copied), keyed by the diag's file string — the one
    /// spelling `diag_file` lays (`label` for a root, `label/<mod path>`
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
                    crate::graph::diag_file(&label, pkg.files.key(m)),
                    pkg.files.text(whole),
                );
            }
        }
        rut_ast::lexer::diag::render_diags_grouped(diags, &sources, None)
    }

    /// Checks that `root` is loaded and every loaded package's `use`
    /// heads resolve — the program is whole. Answers the first failure
    /// as the error's Display text: the same collected graph and gate's
    /// head half the compile rides.
    pub fn check_program(&self, root: &Spec) -> Result<(), ProgramError> {
        if self.table.resolve(root).is_err() {
            return Err(ProgramError::new(format!(
                "entrypoint `{}` is not offered — .pkg(..)/.load(..) it (or offer the walk's root) before .compile()",
                self.table.label(root)
            )));
        }
        // every loaded pkg's `use` heads, read off the collected graph —
        // the program root first so its `dev-deps` stay nameable; a file
        // that did not parse contributes no sites (the compile reports
        // the syntax), and a head's miss names the file it was written in
        let mut specs = vec![root.clone()];
        for (spec, _) in self.table.packages() {
            if spec != root {
                specs.push(spec.clone());
            }
        }
        let graph = match crate::graph::ProgramGraph::collect(&self.table, &specs) {
            Ok(graph) => graph,
            Err(diags) => {
                let msg = diags
                    .into_iter()
                    .next()
                    .map(|d| d.msg)
                    .unwrap_or_else(|| "the program graph did not collect".to_string());
                return Err(ProgramError::new(msg));
            }
        };
        for node in graph.nodes() {
            let label = self.table.label(&node.pkg.spec);
            let files = &node.pkg.files;
            for site in &node.uses {
                let diag = match &site.head {
                    crate::graph::Head::Unresolved(d) => d,
                    // the program check is the use-door's resolution only:
                    // an ambiguous head resolves through both doors, and
                    // the gate reports its one diagnostic
                    crate::graph::Head::Ambiguous(_)
                    | crate::graph::Head::Dep(_)
                    | crate::graph::Head::Own(_) => continue,
                };
                let key = files.key(site.node.file);
                return Err(ProgramError::new(if key.is_empty() {
                    diag.msg.clone()
                } else {
                    format!("`{label}` ({key}): {}", diag.msg)
                }));
            }
        }
        Ok(())
    }
}
