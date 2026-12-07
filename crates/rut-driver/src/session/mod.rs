//! The compile-time mount table — crate-internal: the run chain is
//! the only public door (`Session::builder()..build()..compile()`).
//! The loading model is documented at `docs/src/reference/loading.md`.
//!
//! **One directory is one module.** Its `rut.jsonc` names the exact
//! package it answers to and how to reach its surface and body; the
//! manifest grammar itself — the parsed [`crate::bundle::Manifest`], its
//! dep tables and its error shapes — lives in the [`crate::bundle`]
//! module ([`crate::bundle::parse_manifest`]). This module is the mount table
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
//! the consumer DECLARES it (its manifest's `deps`, plus the
//! program root's `dev-deps`; `core` rides unconditionally). The
//! mounted-but-undeclared miss is D5, the dedicated diagnostic. The
//! sibling [`Session::own_use_head`] answers the own-package lane: a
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
//! The `Session` itself does no I/O (wasm hosts mount in memory); the
//! native reads ride the [`crate::Fs`] seam and the pack lane over it
//! ([`crate::Packer`], the directory's one door).

mod error;
mod mount;

pub(crate) use error::ResolveError;
pub(crate) use mount::stage_srczip;
pub(crate) use mount::{HostRow, Mounted, MountedBody};

use std::collections::BTreeMap;

use crate::bundle::{valid_mount_key, ManifestError};

/// The business-owned mount table. The host decides what exists; the
/// resolver maps exact specifiers. Crate-internal: the public run
/// chain ([`crate::Session`]) is the only door — this is where
/// `.compile()` mounts the offered pkgs and walks the graph.
#[derive(Clone, Debug, Default)]
pub(crate) struct Session {
    modules: BTreeMap<String, Mounted>,
    /// A mounted compiled bundle's pack-time scope ledger (scope →
    /// the spec that owned it when the closure was packed, engine
    /// mounts included). A decoded program's foreign ids spell these
    /// pack-time scopes; the graph's compiled-mount arm resolves each
    /// through this table to the module to ensure — a reference with no
    /// row is a load error (refuse, never guess).
    bundle_scopes: BTreeMap<rut_core::id::ScopeId, String>,
}

impl Session {
    pub(crate) fn new() -> Session {
        Session::default()
    }

    /// THE ARCHIVE LANE's probe: does any mounted module ride a
    /// COMPILED body? A graph over such a session mounts compiled
    /// archives and remounts them — the identity law's lane (see
    /// `GraphCompiler::will_pack`).
    pub(crate) fn mounts_compiled(&self) -> bool {
        self.modules
            .values()
            .any(|m| matches!(m.body, MountedBody::Compiled(_)))
    }

    /// Mount a pkg. Its `spec` is a mount key — a bare package name or
    /// a content identity (`name@fp16`, a `deps/` group's key).
    pub(crate) fn mount(&mut self, mut pkg: Mounted) -> Result<(), ManifestError> {
        if !valid_mount_key(&pkg.spec) {
            return Err(ManifestError(format!(
                "`{}` is not a package name — expected `[a-zA-Z0-9_]+` or `name@<16 hex>`",
                pkg.spec
            )));
        }
        // the core-only exemptions' identity law: a pkg claiming
        // `core`/`core_host` gains the engine marker only by carrying
        // the ENGINE tree's own bytes (the std cut and the store
        // mirror do; a forged variant's fingerprint diverges and the
        // variant mounts non-exempt — the gates treat it as what it
        // is). The claim itself is never refused: the lanes are
        // legitimate (the cut, the CDN artifact, a path dep), the
        // forgery just never gains the raw rows.
        if !pkg.engine_core
            && (pkg.spec == crate::core::CORE_PKG || pkg.spec == crate::core::CORE_HOST_PKG)
            && pkg.is_engine_tree()
        {
            pkg.engine_core = true;
        }
        self.modules.insert(pkg.spec.clone(), pkg);
        Ok(())
    }

    /// Programmatic single-pkg mount (the run chain's and the
    /// packer's mounts) — no file. First mount wins is the CALLER's
    /// law; this table keeps the last.
    pub(crate) fn register_module(
        &mut self,
        spec: &str,
        pkg: Mounted,
    ) -> Result<(), ManifestError> {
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
    pub(crate) fn resolve(&self, spec: &str) -> Result<&Mounted, ResolveError> {
        if !valid_mount_key(spec) {
            return Err(ResolveError::BadSpec {
                spec: spec.to_string(),
            });
        }
        if let Some(m) = self.modules.get(spec) {
            return Ok(m);
        }
        if crate::bundle::valid_spec(spec) {
            let matches: Vec<&str> = self
                .modules
                .keys()
                .filter(|k| crate::bundle::mount_name(k) == spec)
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
    /// only when `consumer` DECLARES it — [`Session::declares`]'s
    /// allowlist — otherwise D5, the dedicated
    /// mounted-but-undeclared diagnostic. `core` passes
    /// unconditionally: the graph already rides the prelude into every
    /// unit. `root` is the program root's spec — the one consumer whose
    /// `dev-deps` are nameable (dev tables mount only for a self-build).
    pub(crate) fn resolve_use(
        &self,
        consumer: &str,
        head: &str,
        root: &str,
    ) -> Result<&Mounted, ResolveError> {
        let pkg = self.resolve(head)?;
        if head == "core" || self.declares(consumer, head, root) {
            Ok(pkg)
        } else {
            // the diagnostic spells BARE names on both sides (an
            // identity-keyed group's row reads like any dep's — the
            // mount edge included)
            Err(ResolveError::not_declared(
                head,
                crate::bundle::mount_name(consumer),
                pkg.mounted_by.as_deref().map(crate::bundle::mount_name),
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
    /// [`rut_lir::check::mod_head`] is the one home: the pkg's scope
    /// tree rides in, the pkg's spec answers the own-package arm.
    pub(crate) fn own_use_head(&self, consumer: &str, head: &str, from: &str) -> Option<String> {
        let pkg = self.resolve(consumer).ok()?;
        rut_lir::check::mod_head(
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
    /// bundle's in-archive manifest, a host's `Mounted::manifest(..)` /
    /// `parse_manifest(..)`), never jsonc text: a stamped pkg is the
    /// one mechanism, and hosts build worlds where no file exists.
    fn declares(&self, consumer: &str, head: &str, root: &str) -> bool {
        let Some(c) = self.modules.get(consumer) else {
            return false;
        };
        c.manifest.deps.contains_key(head)
            || (c.spec == root && c.manifest.dev_deps.contains_key(head))
    }

    /// The mounted host pkgs' declared rows, partitioned by
    /// registration scope — the driver's distillation of its mount
    /// knowledge into the vm-side value `HostRegistry::install_host_pkg`
    /// checks against. One walk replaces the whole helper family:
    /// scope = spec (the registration naming has no override), each row
    /// carries its `(params, ret)` keyed by its scope-relative name
    /// (`name` at the root, `path::name` under a module — the full
    /// registration string is `scope::<rel>`), and async rows expand
    /// into their family (`__start` params→opaque, `__yield`
    /// opaque,opaque→i32, `__take` opaque→ret, `__cancel` opaque→nil)
    /// onto that same qualified name, exactly as
    /// `register_async!`'s emitter spells them. Snapshot semantics:
    /// build once per boot lane; rebuild if mounts change after.
    pub(crate) fn host_pkg_context(&self) -> rut_vm::interp::HostPkgContext {
        use rut_core::types::{TY_I32, TY_NIL, TY_OPAQUE};
        let mut ctx = rut_vm::interp::HostPkgContext::default();
        for (spec, m) in &self.modules {
            let MountedBody::Host { host_funcs, .. } = &m.body else {
                continue; // only host bodies declare host rows
            };
            // the registration scope is the pkg's BARE name (the same
            // spelling `ensure_host` registers under — an identity-
            // keyed group's rows land where the embedder's registry
            // spells them)
            let scope = crate::bundle::mount_name(spec);
            for row in host_funcs {
                let rel = row.rel_name();
                ctx.declare(scope, &rel, row.params.clone(), row.ret);
                if !row.is_async {
                    continue;
                }
                // the row family (the weave's wire, phase 4): start
                // answers the state cell (the Completer box, `opaque`),
                // yield is the resumption probe, take marshals the
                // answer through the decl's own return type, cancel is
                // the best-effort abort arm
                ctx.declare(
                    scope,
                    &format!("{rel}__start"),
                    row.params.clone(),
                    TY_OPAQUE,
                );
                ctx.declare(
                    scope,
                    &format!("{rel}__yield"),
                    vec![TY_OPAQUE, TY_OPAQUE],
                    TY_I32,
                );
                ctx.declare(scope, &format!("{rel}__take"), vec![TY_OPAQUE], row.ret);
                ctx.declare(scope, &format!("{rel}__cancel"), vec![TY_OPAQUE], TY_NIL);
            }
        }
        ctx
    }

    /// Record one row of a compiled bundle's pack-time scope ledger
    /// (the archive reader answers every `rut.scopes` row at decode —
    /// the ledger's one read).
    pub(crate) fn record_bundle_scope(&mut self, scope: rut_core::id::ScopeId, spec: &str) {
        self.bundle_scopes.insert(scope, spec.to_string());
    }

    /// The spec a pack-time scope belonged to, per the mounted ledger.
    pub(crate) fn bundle_scope(&self, scope: rut_core::id::ScopeId) -> Option<&str> {
        self.bundle_scopes.get(&scope).map(String::as_str)
    }

    /// The first free scope number above every recorded ledger row — a
    /// freshly mounted archive's namespace base (`None` when the
    /// numbering space is exhausted). Boot owns 0 and passes through
    /// every map; each archive's rows shift above everything recorded
    /// so far, so two independently packed bundles can share one
    /// session without their pack-time numberings ever arguing.
    pub(crate) fn bundle_scope_next_base(&self) -> Option<rut_core::id::ScopeId> {
        let max = self
            .bundle_scopes
            .keys()
            .copied()
            .max()
            .unwrap_or(rut_core::id::BOOT_SCOPE);
        let next = max.checked_add(1)?;
        if next as u32 > rut_core::id::MAX_SCOPE {
            None
        } else {
            Some(next)
        }
    }

    /// The mounted pkgs, spec order.
    pub(crate) fn modules(&self) -> impl Iterator<Item = (&String, &Mounted)> {
        self.modules.iter()
    }
}
