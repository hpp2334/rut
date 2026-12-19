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
//! top: a mounted head passes only when the consumer DECLARES it (its
//! manifest's `deps`, plus the program root's `dev-deps`; `builtin`
//! rides unconditionally). The mounted-but-undeclared miss is D5, the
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
mod mount;

pub(crate) use error::ResolveError;
pub(crate) use mount::Pkg;
pub use mount::{HostRow, Mounted};

use std::collections::BTreeMap;

use rut_ast::lexer::diag::Diag;
use rut_ast::lexer::span::Span;
use rut_ast::ModuleFileId;
use rut_ir::Interner;

use crate::identity::valid_mount_key;
use crate::manifest::ManifestError;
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
/// [`Compiler::compile`] lends it to the walk for the walk's duration.
#[derive(Default)]
pub struct Compiler {
    modules: BTreeMap<String, Pkg>,
    /// the session's ONE interner: the mounts' parses interned here,
    /// the walk rides it, and ids compare across every unit
    names: Interner,
}

impl Compiler {
    pub fn new() -> Compiler {
        Compiler::default()
    }

    /// Mount a pkg. Its `spec` is a mount key — a bare package name or
    /// a content identity (`name@fp16`, a `deps/` group's key). This is
    /// the ONE place a package's source is parsed: the staged texts
    /// move into the package's module-file map, never to be copied or
    /// re-read.
    pub fn mount(&mut self, pkg: Mounted) -> Result<(), ManifestError> {
        if !valid_mount_key(&pkg.spec) {
            return Err(ManifestError::new(format!(
                "`{}` is not a package name — expected `[a-zA-Z0-9_]+` or `name@<16 hex>`",
                pkg.spec
            )));
        }
        let pkg = Pkg::mount(pkg, &mut self.names);
        self.modules.insert(pkg.spec.clone(), pkg);
        Ok(())
    }

    /// The mounted pkgs' specs, in spec order. (The parsed packages
    /// themselves are the session's — rows are asked of the session:
    /// [`Compiler::host_rows`].)
    pub fn specs(&self) -> impl Iterator<Item = &str> + '_ {
        self.modules.keys().map(String::as_str)
    }

    /// Compile `root_spec` and its transitive uses. The walk rides the
    /// session's name table: it is lent out for the walk's duration and
    /// taken back, so a later compile (or mount) sees every id.
    pub fn compile(&mut self, root_spec: &str) -> GraphOutput {
        let names = std::mem::take(&mut self.names);
        let units = crate::graph::compile_units(self, root_spec, names);
        self.names = units.names;
        if !units.ok {
            return GraphOutput {
                diags: units.diags,
                program: None,
            };
        }
        match crate::link::Linker::link(units.programs) {
            Ok(mut p) => {
                // the rendered trace label is the USER's program (the entry
                // package), never the first post-order dependency (which is
                // the engine's `builtin` pkg in every world)
                p.name = root_spec.to_string();
                GraphOutput {
                    diags: units.diags,
                    program: Some(p),
                }
            }
            Err(e) => {
                let mut diags = units.diags;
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
    pub fn host_rows(&self, spec: &str) -> Vec<HostRow> {
        self.resolve(spec)
            .map(|pkg| crate::host::rows_of(&pkg.files))
            .unwrap_or_default()
    }

    /// Render diagnostics against the SESSION's own files: every
    /// mounted file's text is its module file's own `Source` (borrowed
    /// here, never copied), keyed by the diag's file string — the one
    /// spelling `diag_file` lays (`spec` for a root, `spec/<mod path>`
    /// for a child). A diag whose file nothing mounted here renders
    /// position-only (the renderer's own rule).
    pub fn render_diags(&self, diags: &[Diag]) -> String {
        let mut sources: BTreeMap<String, &str> = BTreeMap::new();
        for pkg in self.modules.values() {
            for (i, key) in pkg.files.keys().enumerate() {
                let whole = pkg.files.module_file_span(ModuleFileId(i as u32));
                sources.insert(
                    crate::graph::diag_file(&pkg.spec, key),
                    pkg.files.text(whole),
                );
            }
        }
        rut_ast::lexer::diag::render_diags_grouped(diags, &sources, None)
    }

    /// Runs the driver's closure check (root presence + every mounted
    /// file's use-head resolution with the existing message shapes) and
    /// returns the first failure as the error's Display text.
    pub fn check_closure(&self, root_spec: &str) -> Result<(), ClosureError> {
        if self.resolve(root_spec).is_err() {
            return Err(ClosureError::new(format!(
                "entrypoint `{root_spec}` is not offered — .pkg(..)/.mount(..) it (or offer the walk's root) before .compile()"
            )));
        }
        // every mounted pkg's `use` heads, read off the mounted module
        // files — no parse here: a file that did not parse contributes
        // no heads (the compile reports the syntax), and a head's miss
        // names the file it was written in
        for (spec, pkg) in self.modules() {
            for (head, key) in crate::graph::dep_use_heads(self, spec, root_spec, &pkg.files) {
                if let Err(e) = self.resolve_use(spec, &head, root_spec) {
                    return Err(ClosureError::new(if key.is_empty() {
                        e.to_string()
                    } else {
                        format!("`{spec}` ({key}): {e}")
                    }));
                }
            }
        }
        Ok(())
    }

    /// The mounted pkgs, spec order (crate-private view with keys).
    pub(crate) fn modules(&self) -> impl Iterator<Item = (&String, &Pkg)> {
        self.modules.iter()
    }

    /// Exact resolution: the mount key must be mounted as-is — a miss
    /// is the bare [`ResolveError::NoModule`] text (`resolve` is the
    /// ONE path every reference-site miss flows through). A key is a
    /// bare name or a content identity (`deps/` groups mount under
    /// their identity). A BARE miss bridges to the groups: exactly one
    /// identity spelling that name binds it (the loaded-bundle lane —
    /// a consumer outside the archive names its groups bare); several
    /// are the loud ambiguity (coexistence never guesses).
    pub(crate) fn resolve(&self, spec: &str) -> Result<&Pkg, ResolveError> {
        if !valid_mount_key(spec) {
            return Err(ResolveError::BadSpec {
                spec: spec.to_string(),
            });
        }
        if let Some(m) = self.modules.get(spec) {
            return Ok(m);
        }
        if crate::manifest::valid_spec(spec) {
            let matches: Vec<&str> = self
                .modules
                .keys()
                .filter(|k| crate::identity::mount_name(k) == spec)
                .map(String::as_str)
                .collect();
            match matches.len() {
                1 => return Ok(&self.modules[matches[0]]),
                n if n > 1 => {
                    return Err(ResolveError::Ambiguous {
                        spec: spec.to_string(),
                        n,
                        list: matches
                            .iter()
                            .map(|m| format!("`{m}`"))
                            .collect::<Vec<_>>()
                            .join(", "),
                    });
                }
                _ => {}
            }
        }
        Err(ResolveError::NoModule {
            spec: spec.to_string(),
        })
    }

    /// The single use-door: resolve `head` FOR `consumer` under the
    /// nameability law. The order: a malformed name is
    /// [`ResolveError::BadSpec`]; an UNMOUNTED head keeps the
    /// [`ResolveError::NoModule`] shape; a MOUNTED head passes
    /// only when `consumer` DECLARES it — `declares`'s
    /// allowlist — otherwise D5, the dedicated
    /// mounted-but-undeclared diagnostic. `builtin` passes
    /// unconditionally: the graph already rides the prelude into every
    /// unit. `root` is the program root's spec — the one consumer whose
    /// `dev-deps` are nameable (dev tables mount only for a self-build).
    pub(crate) fn resolve_use(
        &self,
        consumer: &str,
        head: &str,
        root: &str,
    ) -> Result<&Pkg, ResolveError> {
        let pkg = self.resolve(head)?;
        if head == rut_ir::sym::ENGINE_PKG || self.declares(consumer, head, root) {
            Ok(pkg)
        } else {
            // the diagnostic spells BARE names on both sides (an
            // identity-keyed group's row reads like any dep's — the
            // mount edge included)
            Err(ResolveError::not_declared(
                head,
                crate::identity::mount_name(consumer),
                pkg.mounted_by.as_deref().map(crate::identity::mount_name),
            ))
        }
    }

    /// The own-package answer for a use head — the sibling the use
    /// validation consults beside `resolve_use`. `Some` when the
    /// CONSUMER's own package claims the head: a `mod` edge
    /// visible-walked from `from` (the importing file's mod path; the
    /// current module first, then the ancestors, nearest wins — the
    /// qualified positions' walk exactly), or the consumer's OWN spec
    /// naming the root module. The walk ignores edge visibility: mod
    /// edges are intra-package namespaces, the LEAF gate decides what
    /// crosses. A flat package (no mod children) claims nothing — its
    /// own name was never a legal use head there. The shared law
    /// [`crate::ModuleTree::head`] is the one home: the pkg's scope
    /// tree rides in, the pkg's spec answers the own-package arm.
    pub(crate) fn own_use_head(&self, consumer: &str, head: &str, from: &str) -> Option<String> {
        let pkg = self.resolve(consumer).ok()?;
        pkg.layout.head(&pkg.spec, from, head)
    }

    /// The nameability allowlist: the heads `consumer` may `use` — its
    /// own manifest's `deps` table, plus `dev-deps` when
    /// the consumer IS the program root. Read off `pkg.manifest` (the
    /// STRUCTURAL form every producer stamps — the walk's jsonc read, a
    /// parsed source zip's manifest, a host's `Mounted::manifest(..)` /
    /// `parse_manifest(..)`), never jsonc text: a stamped pkg is the
    /// one mechanism, and hosts build worlds where no file exists.
    fn declares(&self, consumer: &str, head: &str, root: &str) -> bool {
        let Some(c) = self.modules.get(consumer) else {
            return false;
        };
        c.manifest.deps.contains_key(head)
            || (c.spec == root && c.manifest.dev_deps.contains_key(head))
    }
}
