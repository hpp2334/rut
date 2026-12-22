//! The compile-time mount table. The run chain is the only public door
//! (`Compiler::new` / `mount` / `compile` — the driver's), and this
//! table is the engine half it drives: the driver stages the world and
//! mounts the rows through [`Compiler::mount`], then calls
//! [`Compiler::compile`]. The loading model is documented at
//! `docs/src/reference/loading.md`.
//!
//! **One directory is one module.** Its `rut.jsonc` names the exact
//! package it answers to; the manifest grammar itself — the JSONC
//! text and `parse_manifest` — lives one crate up in rut-driver's
//! `bundle` module; the parsed [`crate::Manifest`] data (its
//! dep tables and its error shapes) is this crate's. This module is
//! the mount table that parsed manifest feeds:
//!
//! ```toml
//! [deps]
//! "gen" = { path = "dep/gen" }
//! ```
//!
//! Resolution is exact and single-step: a use path resolves only if a
//! pkg with that `name` is mounted — nothing is derived. Package
//! names are bare `[a-zA-Z0-9_]+` identifiers; a miss points at the
//! consumer manifest (`[deps]`).
//!
//! Two doors share that resolution: the raw mount lookup (`resolve`)
//! and the USE door (`resolve_use`), which adds the nameability law on
//! top and answers each head ONCE with a typed [`DepRef`] — the package
//! beside [`DepKind`]. A mounted head passes only when the consumer
//! DECLARES it (its manifest's `deps`, plus the program root's
//! `dev-deps`); the reserved head names the prelude — the MARKED
//! engine tree, a VIRTUAL dep every unit references and no row
//! declares. The mounted-but-undeclared miss
//! is D5, the
//! dedicated diagnostic. The sibling `own_use_head` answers the
//! own-package lane: a use head that is no declared dep may name the
//! consumer's OWN package — its spec (the root module) or a `mod` edge
//! visible-walked from the importing file.
//!
//! The dep kinds: `[deps]` is today's transitively-mounted table;
//! `[dev-deps]` mounts only while building the pkg itself (the walk's
//! law: the dev table mounts for the root only — the compiler never
//! sees one). The retired `[peer-deps]` table left the grammar (strict
//! keys) and its mount machinery is gone — two dep tables remain.
//!
//! The `Compiler` itself does no I/O — the crate's dependency line is
//! the proof (exactly `rut-ast` + `rut-ir`); wasm hosts mount in
//! memory, and the native reads ride the driver's `Fs` seam one crate
//! up (the pack lane lives there too).

mod error;
pub(crate) mod files;
mod mount;

pub(crate) use error::ResolveError;
pub(crate) use mount::Pkg;
pub use mount::{HostRow, Mounted};

use std::borrow::Cow;
use std::collections::BTreeMap;

use crate::session::files::ModuleFileId;
use rut_ast::lexer::diag::Diag;
use rut_ast::lexer::span::Span;
use rut_ir::sym;
use rut_ir::Interner;

use crate::identity::Spec;
use crate::module_tree::ModuleId;
use crate::GraphOutput;

/// A closure-check failure — the resolver's error text with the
/// file-prefix shape the driver reports.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClosureError(String);

impl std::fmt::Display for ClosureError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ClosureError {}

impl ClosureError {
    pub(crate) fn new(msg: impl Into<String>) -> ClosureError {
        ClosureError(msg.into())
    }
}

/// The business-owned mount table — THE SESSION. The host decides what
/// exists; the resolver maps exact specifiers. The driver's run chain
/// mounts the offered pkgs here and walks the graph over them — the
/// compile door's own machinery, one crate up.
///
/// The mounted-doc law: a file is parsed once, where it mounts. Each
/// [`Mounted`] is consumed at [`Compiler::mount`] into a `Pkg` that
/// owns the package's module-file map, and every lane reads that map.
/// The session owns ONE name table — every mount interns into it, and
/// [`Compiler::compile`] lends it to each graph stage as `&mut`.
#[derive(Default)]
pub struct Compiler {
    table: MountTable,
    /// the session's ONE interner: the mounts' parses interned here,
    /// the stages ride it, and ids compare across every unit
    names: Interner,
}

/// the mounted world a stage reads — every read door's only input
#[derive(Default)]
pub(crate) struct MountTable {
    modules: BTreeMap<Spec, Pkg>,
    /// the name index: every mounted key of one name, in key order
    by_name: BTreeMap<Box<str>, Vec<Spec>>,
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

/// THE USE-DOOR's answer: the package a head names, and how THIS unit may
/// reference it.
#[derive(Clone, Copy)]
pub(crate) struct DepRef<'a> {
    pub(crate) pkg: &'a Pkg,
    pub(crate) kind: DepKind,
}

/// The reserved spelling — the ONE place `sym::ENGINE_PKG` is compared.
pub(crate) fn is_reserved(name: &str) -> bool {
    name == sym::ENGINE_PKG
}

impl MountTable {
    /// Mount a pkg — infallible: a [`Spec`] is valid by construction.
    /// This is the ONE place a package's source is parsed: the staged
    /// texts move into the package's module-file map, never to be copied
    /// or re-read.
    pub(crate) fn mount(&mut self, pkg: Mounted, names: &mut Interner) {
        let spec = pkg.spec.clone();
        let pkg = Pkg::mount(pkg, names);
        if self.modules.insert(spec.clone(), pkg).is_none() {
            let keys = self.by_name.entry(spec.pkg().into()).or_default();
            keys.push(spec);
            keys.sort();
        }
    }

    /// The mounted pkgs, spec order (crate-private view with keys).
    pub(crate) fn modules(&self) -> impl Iterator<Item = (&Spec, &Pkg)> {
        self.modules.iter()
    }

    /// Exact resolution: the mount key must be mounted as-is — a miss is
    /// the bare [`ResolveError::NoModule`] text.
    pub(crate) fn resolve(&self, spec: &Spec) -> Result<&Pkg, ResolveError> {
        self.modules
            .get(spec)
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
            Some([only]) => Ok(&self.modules[only]),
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

    /// THE LABEL: the package's name while only one mounted package
    /// has it; its mount key otherwise.
    pub(crate) fn label<'a>(&'a self, spec: &'a Spec) -> Cow<'a, str> {
        match self.by_name.get(spec.pkg()).map(Vec::as_slice) {
            Some([only]) if only == spec && self.modules.contains_key(spec) => {
                Cow::Borrowed(spec.pkg())
            }
            _ => Cow::Owned(spec.to_string()),
        }
    }

    /// The prelude door: the mounted package the virtual dep names —
    /// THE MARKED ENGINE TREE (`engine_builtin`), never "whatever is
    /// mounted under the reserved name". A derived question over the
    /// mount map — no field beside it; by byte identity at most one
    /// tree carries the marker, and the first in spec order answers.
    pub(crate) fn prelude(&self) -> Option<&Pkg> {
        self.modules.values().find(|p| p.engine_builtin)
    }

    /// The single use-door: resolve `head` FOR `consumer` and answer
    /// HOW the unit may reference it — a [`DepRef`] carrying the package
    /// beside the [`DepKind`]. The reserved head names the prelude — the
    /// MARKED engine tree, a VIRTUAL dep: every unit references it, no
    /// manifest row declares it, so it passes the nameability law
    /// without one; no marked tree mounted is [`ResolveError::NoPrelude`]
    /// — the head refuses, it never falls through to a `deps` row (the
    /// grammar refuses one for this name). Every other head passes only
    /// when `consumer` DECLARES it — `declares`'s allowlist — otherwise
    /// D5, the dedicated mounted-but-undeclared diagnostic. `root` is
    /// the program root's mount key — the one consumer whose `dev-deps`
    /// are nameable (dev tables mount only for a self-build).
    pub(crate) fn resolve_use(
        &self,
        consumer: &Spec,
        head: &str,
        root: &Spec,
    ) -> Result<DepRef<'_>, ResolveError> {
        if is_reserved(head) {
            let kind = DepKind::Prelude;
            return match self.prelude() {
                Some(pkg) => Ok(DepRef { pkg, kind }),
                None => Err(ResolveError::NoPrelude {
                    spec: head.to_string(),
                    mounted: self.resolve_head(head).is_ok(),
                }),
            };
        }
        let pkg = self.resolve_head(head)?;
        let kind = if self.declares(consumer, head, root) {
            DepKind::Declared
        } else {
            // the diagnostic spells packages by their labels (the
            // mount edge included)
            let consumer_label = self.label(consumer);
            let via_label = pkg.mounted_by.as_ref().map(|m| self.label(m));
            return Err(ResolveError::not_declared(
                head,
                consumer_label.as_ref(),
                via_label.as_deref(),
            ));
        };
        Ok(DepRef { pkg, kind })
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
    /// [`crate::ModuleTree::head`] is the one home: the pkg's scope
    /// tree rides in, the package's own name lives IN the tree.
    pub(crate) fn own_use_head(
        &self,
        consumer: &Spec,
        head: &str,
        from: ModuleId,
    ) -> Option<ModuleId> {
        let pkg = self.resolve(consumer).ok()?;
        pkg.layout.head(from, head)
    }

    /// The nameability allowlist: the heads `consumer` may `use` — its
    /// own manifest's `deps` table, plus `dev-deps` when
    /// the consumer IS the program root. Read off `pkg.manifest` (the
    /// STRUCTURAL form every producer stamps — the walk's jsonc read, a
    /// parsed source zip's manifest, a host's `Mounted::manifest(..)` /
    /// `parse_manifest(..)`), never jsonc text: a stamped pkg is the
    /// one mechanism, and hosts build worlds where no file exists.
    fn declares(&self, consumer: &Spec, head: &str, root: &Spec) -> bool {
        let Some(c) = self.modules.get(consumer) else {
            return false;
        };
        c.manifest.deps.contains_key(head)
            || (c.spec == *root && c.manifest.dev_deps.contains_key(head))
    }
}

impl Compiler {
    pub fn new() -> Compiler {
        Compiler::default()
    }

    /// Mount a pkg — infallible: a [`Spec`] is valid by construction.
    /// This is the ONE place a package's source is parsed: the staged
    /// texts move into the package's module-file map, never to be copied
    /// or re-read.
    pub fn mount(&mut self, pkg: Mounted) {
        let Self { table, names } = self;
        table.mount(pkg, names);
    }

    /// The mounted pkgs' specs, in spec order. (The parsed packages
    /// themselves are the session's — rows are asked of the session:
    /// [`Compiler::host_rows`].)
    pub fn specs(&self) -> impl Iterator<Item = &Spec> + '_ {
        self.table.modules.keys()
    }

    /// Compile `root` and its transitive uses. The stages borrow the
    /// session's name table: it is lent to each stage as `&mut`, so a
    /// later compile (or mount) sees every id.
    pub fn compile(&mut self, root: &Spec) -> GraphOutput {
        let graph = {
            let Self { table, names } = self;
            crate::graph::compile_pkgs(table, root, names)
        };
        if !graph.ok {
            return GraphOutput {
                diags: graph.diags,
                program: None,
            };
        }
        match crate::link::Linker::link(graph.programs) {
            Ok(mut p) => {
                // the rendered trace label is the USER's program (the entry
                // package), never the first post-order dependency (which is
                // the engine's `builtin` pkg in every world)
                p.name = self.table.label(root).into_owned();
                GraphOutput {
                    diags: graph.diags,
                    program: Some(p),
                }
            }
            Err(e) => {
                let mut diags = graph.diags;
                diags.push(Diag::new(Span::new(0, 0), format!("link: {e}")));
                GraphOutput {
                    diags,
                    program: None,
                }
            }
        }
    }

    /// One mounted package's derived host rows (the demand side's
    /// door): the `host fn` decls of the package the compile reads —
    /// its module-file map — lowered through the one row-lowering. A
    /// file that did not parse contributes no rows (the compile reports
    /// the syntax).
    pub fn host_rows(&self, spec: &Spec) -> Vec<HostRow> {
        self.table
            .resolve(spec)
            .map(|pkg| crate::host::rows_of(&pkg.files, &pkg.layout))
            .unwrap_or_default()
    }

    /// Render diagnostics against the SESSION's own files: every
    /// mounted file's text is its module file's own `Source` (borrowed
    /// here, never copied), keyed by the diag's file string — the one
    /// spelling `diag_file` lays (`label` for a root, `label/<mod path>`
    /// for a child). A diag whose file nothing mounted here renders
    /// position-only (the renderer's own rule).
    pub fn render_diags(&self, diags: &[Diag]) -> String {
        let mut sources: BTreeMap<String, &str> = BTreeMap::new();
        for pkg in self.table.modules.values() {
            let label = self.table.label(&pkg.spec);
            for (i, key) in pkg.files.keys().enumerate() {
                let whole = pkg.files.module_file_span(ModuleFileId(i as u32));
                sources.insert(crate::graph::diag_file(&label, key), pkg.files.text(whole));
            }
        }
        rut_ast::lexer::diag::render_diags_grouped(diags, &sources, None)
    }

    /// Runs the driver's closure check (root presence + every mounted
    /// file's use-head resolution with the existing message shapes) and
    /// returns the first failure as the error's Display text.
    pub fn check_closure(&self, root: &Spec) -> Result<(), ClosureError> {
        if self.table.resolve(root).is_err() {
            return Err(ClosureError::new(format!(
                "entrypoint `{}` is not offered — .pkg(..)/.mount(..) it (or offer the walk's root) before .compile()",
                self.table.label(root)
            )));
        }
        // every mounted pkg's `use` heads, read off the mounted module
        // files — no parse here: a file that did not parse contributes
        // no heads (the compile reports the syntax), and a head's miss
        // names the file it was written in
        for (spec, pkg) in self.table.modules() {
            let label = self.table.label(spec);
            for (head, key) in
                crate::graph::used_dep_heads(&self.table, spec, root, &pkg.files, &pkg.layout)
            {
                if let Err(e) = self.table.resolve_use(spec, &head, root) {
                    return Err(ClosureError::new(if key.is_empty() {
                        e.to_string()
                    } else {
                        format!("`{label}` ({key}): {e}")
                    }));
                }
            }
        }
        Ok(())
    }
}
