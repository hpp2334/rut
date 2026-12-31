//! The compile-time package table. The one public door is
//! [`Compiler::compile`] over the package model's `&[P]` (`P:
//! PackageInput`), and this table is the engine half it drives: the
//! package model owns parsed docs/names/manifests; the table borrows a
//! transient projection for one compile. The loading model is documented at
//! `docs/src/reference/loading.md`.
//!
//! **One directory is one module.** Its `rut.jsonc` names the exact
//! package it answers to; the manifest grammar itself — the JSONC
//! text, `parse_manifest`, and the parsed manifest data — lives one
//! crate up in rut-driver's package model. This module is the package
//! table that the parsed manifest's facts feed:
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
//! The compiler itself does no I/O and no parsing — the crate's dependency
//! line is the proof (exactly `rut-ast` + `rut-abi` + `wasm-encoder`);
//! the package model owns every byte read and parse.

mod error;
pub(crate) mod files;
mod load;

pub(crate) use error::ResolveError;
pub(crate) use load::Pkg;
pub(crate) use load::{HostBindingId, HostBindings, HostKey, HostRow};

use std::borrow::Cow;
use std::collections::BTreeMap;

use rut_ast::sym;

use crate::input::PackageInput;
use crate::key::Spec;
use crate::link::Linked;

/// The one-shot compile entry: statically dispatched over the package
/// model's `&[P]` (`P: PackageInput`). The compiler borrows the model for
/// the compile only — it parses nothing, owns no package model, and keeps
/// no builder storage.
pub struct Compiler;

/// One compile diagnostic with its package key and source position.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageDiag {
    pub pkg: Spec,
    pub file: String,
    pub start: u32,
    pub end: u32,
    pub kind: String,
    pub message: String,
}

/// The one-shot compile's result: structured diagnostics and the linked
/// program's pure emitted artifact — no package view, rendering, query or
/// dump.
pub struct Compilation {
    pub(crate) diags: Vec<crate::session::PackageDiag>,
    pub(crate) linked: Option<Linked>,
    pub(crate) emitted: std::sync::OnceLock<Result<crate::Emitted, crate::EmitError>>,
    /// the diagnostic file label for each loaded package's module rows
    /// (row order = `ModuleId`), built by the one package-label law.
    pub(crate) module_files: BTreeMap<Spec, Vec<String>>,
}

impl Compilation {
    /// Package-keyed structured diagnostics (empty on a clean compile).
    pub fn diags(&self) -> &[PackageDiag] {
        &self.diags
    }

    /// Emit the one guest core wasm module + its metadata (the result
    /// is computed once and retained on the compilation).
    pub fn emit_wasm(&self) -> Result<crate::Emitted, crate::EmitError> {
        self.emitted
            .get_or_init(|| crate::wasm::emit_wasm(self))
            .clone()
    }

    /// The one located emit diagnostic: the file label follows the
    /// package/module label law (`label` at the root, `label/<module>`
    /// for a child), the span is the filed source site.
    pub(crate) fn emit_diag(
        &self,
        pkg: &Spec,
        at: crate::session::files::ModuleFileSpan,
        msg: impl Into<String>,
    ) -> rut_ast::lexer::diag::Diag {
        let file = self
            .module_files
            .get(pkg)
            .and_then(|rows| rows.get(at.file.0 as usize))
            .cloned()
            .unwrap_or_default();
        let diag = rut_ast::lexer::diag::Diag::new(at.span(), msg);
        if file.is_empty() {
            diag
        } else {
            diag.in_file(file)
        }
    }
}

/// the session's packages — the borrowed transient projection of one
/// compile over the package model (`P: PackageInput`)
#[derive(Default)]
pub(crate) struct PackageTable<'a> {
    /// one row per loaded package: the transient compile view beside the
    /// provenance read off the package model (who declared it into the
    /// program — the program's fact, never the package's)
    rows: BTreeMap<Spec, LoadedPkg<'a>>,
    /// the name index: every loaded key of one name, in key order
    by_name: BTreeMap<Box<str>, Vec<Spec>>,
}

/// The table's row: one record — the loaded package and the package
/// whose `deps` row first brought it in. Written together by
/// [`PackageTable::load`]; a map beside the rows would be two
/// structures written in lockstep.
pub(crate) struct LoadedPkg<'a> {
    pkg: Pkg<'a>,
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
    pub(crate) pkg: &'a Pkg<'a>,
}

/// The reserved spelling — the ONE place `sym::ENGINE_PKG` is compared.
pub(crate) fn is_reserved(name: &str) -> bool {
    name == sym::ENGINE_PKG
}

impl<'a> PackageTable<'a> {
    /// Load a pkg — infallible: a [`Spec`] is valid by construction.
    /// This is the ONE place a package's source is parsed: the staged
    /// texts move into the package's module-file map, never to be copied
    /// or re-read. The staged provenance is read before the texts move,
    /// and the row is written in one piece.
    pub(crate) fn load<P: PackageInput>(&mut self, source: &'a P) {
        let spec = source.spec().clone();
        let declared_by = source.declared_by().cloned();
        let pkg = Pkg::load(source);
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
    pub(crate) fn packages(&self) -> impl Iterator<Item = (&Spec, &Pkg<'a>)> {
        self.rows.values().map(|row| (&row.pkg.spec, &row.pkg))
    }

    /// Exact resolution: the package key must be loaded as-is — a miss is
    /// the bare [`ResolveError::NoModule`] text.
    pub(crate) fn resolve(&self, spec: &Spec) -> Result<&Pkg<'a>, ResolveError> {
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
    pub(crate) fn resolve_head(&self, head: &str) -> Result<&Pkg<'a>, ResolveError> {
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

    pub(crate) fn label<'b>(&'b self, spec: &'b Spec) -> Cow<'b, str> {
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
    pub(crate) fn prelude(&self) -> Option<&Pkg<'a>> {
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
        c.declares_dep(head) || (c.spec == *root && c.declares_dev_dep(head))
    }
}

impl Compiler {
    /// The one terminal: borrow the package model slice, build the transient
    /// package table, gate/compile/link, and answer the compilation. Every
    /// diagnostic lands in [`Compilation::diags`]; the linked program is
    /// present only when the list is empty. Each package compile copies its
    /// own package's name table (N2) — nothing accumulates across compiles.
    #[allow(clippy::needless_lifetimes)] // the package model's borrow lifetime is explicit at the entry seam
    pub fn compile<'a, P: PackageInput>(packages: &'a [P], root: &Spec) -> Compilation {
        let mut table = PackageTable::default();
        for pkg in packages {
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
                    message: d.message.clone(),
                }
            })
            .collect();
        let module_files: BTreeMap<Spec, Vec<String>> = table
            .packages()
            .map(|(spec, pkg)| {
                let label = table.label(spec).into_owned();
                (spec.clone(), pkg.files.module_diag_files(&label))
            })
            .collect();
        Compilation {
            diags: package_diags,
            linked: outcome.linked,
            emitted: std::sync::OnceLock::new(),
            module_files,
        }
    }
}
