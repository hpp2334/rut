//! The compile-time mount table. The run chain is
//! the only public door (`Session::builder()..build()..compile()` —
//! the driver's), and this table is the engine half it drives: the
//! driver stages the world and mounts the rows through
//! [`Session::mount`], then calls [`crate::graph::compile_graph`].
//! The loading model is documented at `docs/src/reference/loading.md`.
//!
//! **One directory is one module.** Its `rut.jsonc` names the exact
//! package it answers to and how to reach its surface and body; the
//! manifest grammar itself — the JSONC text and `parse_manifest` —
//! lives one crate up in rut-driver's `bundle` module; the parsed
//! [`crate::manifest::Manifest`] data (its dep tables and its error
//! shapes) is this crate's. This module is the mount table
//! that parsed manifest feeds:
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
//! Two doors share that resolution: [`Session::resolve`] (the raw
//! mount lookup) and [`Session::resolve_use`] — the USE door, which
//! adds the nameability law on top: a mounted head passes only when
//! the consumer DECLARES it (its manifest's `deps`, plus the program root's
//! `dev-deps`; `builtin` rides unconditionally). The
//! mounted-but-undeclared miss is D5, the dedicated diagnostic. The
//! sibling `own_use_head` answers the own-package lane: a
//! use head that is no declared dep may name the consumer's OWN
//! package — its spec (the root module) or a `mod` edge visible-walked
//! from the importing file.
//!
//! The dep kinds: `[deps]` is today's transitively-mounted
//! table; `[dev-deps]`
//! mounts only while building the pkg itself (the walk's law: the
//! dev table mounts for the root only — the Session never sees one).
//! The retired `[peer-deps]` table
//! left the grammar (strict keys) and its mount machinery is gone —
//! two dep tables remain.
//!
//! The `Session` itself does no I/O — the crate's dependency line is
//! the proof (exactly `rut-ast` + `rut-ir`); wasm hosts mount in
//! memory, and the native reads ride the driver's `Fs` seam one crate
//! up (the pack lane lives there too).

mod error;
mod mount;

pub use error::ResolveError;
pub use mount::{HostRow, Mounted, MountedBody};

use std::collections::BTreeMap;

use crate::identity::valid_mount_key;
use crate::manifest::ManifestError;

/// The business-owned mount table. The host decides what exists; the
/// resolver maps exact specifiers. The driver's run chain mounts the
/// offered pkgs here and walks the graph over them — the compile
/// door's own machinery, one crate up.
#[derive(Clone, Debug, Default)]
pub struct Session {
    modules: BTreeMap<String, Mounted>,
}

impl Session {
    pub fn new() -> Session {
        Session::default()
    }

    /// Mount a pkg. Its `spec` is a mount key — a bare package name or
    /// a content identity (`name@fp16`, a `deps/` group's key).
    pub fn mount(&mut self, pkg: Mounted) -> Result<(), ManifestError> {
        if !valid_mount_key(&pkg.spec) {
            return Err(ManifestError(format!(
                "`{}` is not a package name — expected `[a-zA-Z0-9_]+` or `name@<16 hex>`",
                pkg.spec
            )));
        }
        self.modules.insert(pkg.spec.clone(), pkg);
        Ok(())
    }

    /// Programmatic single-pkg mount (the run chain's and the
    /// packer's mounts) — no file. First mount wins is the CALLER's
    /// law; this table keeps the last.
    pub fn register_module(&mut self, spec: &str, pkg: Mounted) -> Result<(), ManifestError> {
        self.mount(pkg.named(spec))
    }

    /// Exact resolution: the mount key must be mounted as-is — a miss
    /// is the bare [`ResolveError::NoModule`] text (`resolve` is the
    /// ONE path every reference-site miss flows through). A key is a
    /// bare name or a content identity (`deps/` groups mount under
    /// their identity). A BARE miss bridges to the groups: exactly one
    /// identity spelling that name binds it (the loaded-bundle lane —
    /// a consumer outside the archive names its groups bare); several
    /// are the loud ambiguity (coexistence never guesses).
    pub fn resolve(&self, spec: &str) -> Result<&Mounted, ResolveError> {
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
    pub fn resolve_use(
        &self,
        consumer: &str,
        head: &str,
        root: &str,
    ) -> Result<&Mounted, ResolveError> {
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
    /// validation consults beside [`Session::resolve_use`]. `Some` when
    /// the CONSUMER's own package claims the head: a `mod` edge
    /// visible-walked from `from` (the importing file's mod path; the
    /// current module first, then the ancestors, nearest wins — the
    /// qualified positions' walk exactly), or the consumer's OWN spec
    /// naming the root module. The walk ignores edge visibility: mod
    /// edges are intra-package namespaces, the LEAF gate decides what
    /// crosses. A flat package (no mod children) claims nothing — its
    /// own name was never a legal use head there. The shared law
    /// [`crate::check::mod_head`] is the one home: the pkg's scope
    /// tree rides in, the pkg's spec answers the own-package arm.
    pub(crate) fn own_use_head(&self, consumer: &str, head: &str, from: &str) -> Option<String> {
        let pkg = self.resolve(consumer).ok()?;
        crate::check::mod_head(
            &crate::graph::mod_inputs_of(pkg, Vec::new()),
            &pkg.spec,
            from,
            head,
        )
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

    /// The mounted pkgs, spec order.
    pub fn modules(&self) -> impl Iterator<Item = (&String, &Mounted)> {
        self.modules.iter()
    }
}
