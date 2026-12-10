//! THE PROGRAM VALUE — a program closure as a FROZEN value: the two
//! origins are the WIRE ([`Bundle::parse`], a packed SOURCE ZIP) and
//! HANDS ([`Bundle::builder`] — the compose lane, [`Pkg`] rows its open
//! record). Reads only: `pkgs()`/`pkg_name()`/`manifest()`/`is_host()`/
//! [`Bundle::expected_host_fns`]. The run consumes it through
//! `Session::builder()` (the run module's compose door).
//!
//! (The zip reader behind `parse` lives in `bundle/`; the staged yield
//! — `Walk`, `Mounted` — is the crate-internal machinery the compose
//! door folds.)

use super::RunError;
use crate::bundle::{Manifest, PkgType};
use crate::run::Walk;
use crate::session::{Mounted, MountedBody};
use crate::Mode;
use std::collections::BTreeMap;

/// A program closure as a FROZEN value — the capsule law, taken to
/// the type level: the fields are private and there are NO compose
/// doors. A program has TWO origins — the WIRE ([`Bundle::parse`],
/// a packed source zip) and HANDS ([`Bundle::builder()`]). From nothing
/// else. Reads only.
#[derive(Debug, Clone)]
pub struct Bundle {
    /// the ROOT package's parsed `rut.jsonc` — the bundle's kind and
    /// dep tables live here
    manifest: Manifest,
    /// the ROOT pkg's mount name — the run's entrypoint (a parsed
    /// root's manifest name; a hand pkg's compose spelling)
    pkg_name: String,
    pkgs: Vec<Pkg>,
}

/// One recorded miss — why a declared dep or child mod did not
/// mount. The walk RECORDS the miss and continues (a partial but
/// coherent program: an unbound `use` of the missing pkg fails at
/// compile with the NoModule diagnostic); the SOURCE lane carries the
/// rows on [`crate::Packed::missing`].
#[derive(Debug, Clone)]
pub struct MissingDep {
    name: String,
    url: String,
    why: MissWhy,
}

impl MissingDep {
    /// the walk-side constructor — the mount door's recorded yield.
    pub(crate) fn new(name: impl Into<String>, url: impl Into<String>, why: MissWhy) -> MissingDep {
        MissingDep {
            name: name.into(),
            url: url.into(),
            why,
        }
    }

    /// the mid-edit row's constructor — the mount door's recorded
    /// child miss. No url: the miss is a child FILE, not a dep (the
    /// field stays empty; the ledger dedups the row by declaring
    /// file + child name).
    pub(crate) fn mid_edit(name: &str, declaring: &str, expected: &str) -> MissingDep {
        MissingDep {
            name: name.to_string(),
            url: String::new(),
            why: MissWhy::MidEdit {
                name: name.to_string(),
                declaring: declaring.to_string(),
                expected: expected.to_string(),
            },
        }
    }

    /// the dep's manifest row name
    pub fn name(&self) -> &str {
        &self.name
    }

    /// the url the row declared — empty on a [`MissWhy::MidEdit`]
    /// row (a child miss, not a dep)
    pub fn url(&self) -> &str {
        &self.url
    }

    /// why the mount missed
    pub fn why(&self) -> &MissWhy {
        &self.why
    }
}

/// Why a url dep or a child mod did not mount.
#[derive(Debug, Clone)]
pub enum MissWhy {
    /// the lock has no row for the url
    NoPin,
    /// the dep depot does not hold the pinned entry
    NoStore,
    /// the held entry's metadata does not vouch the pin. UNREACHABLE
    /// through the flat [`crate::Depot::entry`] seam today — a vouch
    /// failure answers `None` (the depot's miss law), so it records as
    /// [`MissWhy::NoStore`]; the arm stays the contract's vocabulary
    /// for a depot that reports the distinction.
    NoVerify,
    /// a declared-but-unresolvable child mod — the mid-edit row the
    /// mount door records: `mod NAME;` probed and nothing resolvable
    /// was there. The source lane carries the row on
    /// [`crate::Packed::missing`]; the editor maps it to a hint.
    MidEdit {
        /// the child the declaration names (`util`)
        name: String,
        /// the declaring file's display record (`src/mod.rut`)
        declaring: String,
        /// the expectation, in the refusal's own spelling (`no
        /// `util/mod.rut` beside it`)
        expected: String,
    },
}

impl Bundle {
    /// Parse a packed SOURCE ZIP once: the entry manifest, the
    /// declaration-driven `mod` tree, and every embedded
    /// `deps/<identity>/` group — identity-verified against the
    /// archive's own spelling — stage as SOURCE pkgs, nothing compiled.
    /// The one wire door.
    pub fn parse(bytes: &[u8]) -> Result<Bundle, RunError> {
        let entries =
            crate::bundle::read_srczip(bytes).map_err(|e| RunError::law(format!("srczip: {e}")))?;
        let mut mounted = Vec::new();
        crate::session::stage_srczip(&entries, "", None, None, &mut mounted)
            .map_err(RunError::law)?;
        let pkg_name = mounted
            .first()
            .map(|p| crate::bundle::identity::mount_name(&p.spec).to_string())
            .unwrap_or_default();
        let manifest = mounted
            .first()
            .map(|p| p.manifest.clone())
            .unwrap_or_default();
        let pkgs = mounted.into_iter().map(Pkg::from_mounted).collect();
        Ok(Bundle {
            manifest,
            pkg_name,
            pkgs,
        })
    }

    /// The compose lane's entry — the standard builder door: start
    /// here, set the root module, add pkgs, freeze.
    pub fn builder() -> BundleBuilder {
        BundleBuilder {
            pkg_name: None,
            pkgs: Vec::new(),
        }
    }

    /// The program's pkgs in mount order (the root first) — the read
    /// face of a loaded program and the rows an embedder consumes
    /// (the editor's World builder, the run chain's mounts).
    pub fn pkgs(&self) -> &[Pkg] {
        &self.pkgs
    }

    /// The program's root package name — the root pkg's mount spelling.
    /// It claims the run's entrypoint (`Session::builder().bundle(..)`).
    pub fn pkg_name(&self) -> &str {
        &self.pkg_name
    }

    /// The ROOT package's parsed `rut.jsonc` — the bundle's kind and
    /// dep tables. A bundle without a designated root carries the empty
    /// manifest and an empty `pkg_name`; a run refuses to compile it.
    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    /// The binding contract's DEMAND side — the host fns this
    /// program DECLARES it needs (VM-shaped; computed from the
    /// mounted rows). The embedder reads this, provides them via
    /// `SessionBuilder::host`, and `compile()` verifies the match.
    pub fn expected_host_fns(&self) -> rut_vm::interp::ExpectedHostFns {
        self.host_pkg_ctx().flatten()
    }

    /// The demand side's UN-FLATTENED form — the mounted host pkgs'
    /// declared rows, partitioned by registration scope (the snapshot
    /// `HostRegistry::install_host_pkg` checks against). The read a
    /// host that installs per scope (a blanket-install lane building a
    /// fresh registry per run) answers to; [`Bundle::expected_host_fns`]
    /// is its flat twin.
    pub fn host_pkg_ctx(&self) -> rut_vm::interp::HostPkgContext {
        let inners: Vec<Mounted> = self.pkgs.iter().map(|p| p.inner.clone()).collect();
        crate::run::host_pkg_ctx(&inners)
    }

    /// The staged yield behind the compose door — `Session::builder()
    /// .bundle(..)` folds it; crate-internal machinery.
    pub(crate) fn walk(&self) -> Walk {
        Walk {
            pkgs: self.pkgs.iter().map(|p| p.inner.clone()).collect(),
            pkg_name: self.pkg_name.clone(),
        }
    }

    /// `true` for a host program — its root is a declaration surface
    /// the embedding Rust binds, never a program (the run lane's door
    /// refuses it; an embedder may still mount the rows).
    pub fn is_host(&self) -> bool {
        self.manifest.pkg_type == PkgType::Host
    }
}

/// The compose lane — reached ONLY through [`Bundle::builder()`].
/// `Pkg` rows are open data, the builder is the capsule that
/// aggregates them (first-add wins); `.build()` freezes into a
/// [`Bundle`].
pub struct BundleBuilder {
    pkg_name: Option<String>,
    pkgs: Vec<Pkg>,
}

impl BundleBuilder {
    /// The ROOT module — `name` is the root. A source body in `mode`
    /// (`Mode::Impl` for a lib body, `Mode::Decl` for a `.d.rut`
    /// surface); its manifest starts empty
    /// ([`BundleBuilder::manifest`] stamps the dep tables). The
    /// builder's head: the chain starts here.
    pub fn module(name: &str, src: &str, mode: Mode) -> BundleBuilder {
        let pkg = PkgBuilder::new(name, src, mode).build();
        BundleBuilder {
            pkg_name: Some(name.to_string()),
            pkgs: vec![pkg],
        }
    }

    /// Designate the ROOT pkg by name — its mount name becomes the
    /// bundle's entrypoint and its parsed manifest rides the bundle
    /// ([`Bundle::manifest`]). The pkg itself is added through
    /// [`BundleBuilder::pkg`]/[`BundleBuilder::module`] (before or after
    /// this call); `.build()` enforces the name.
    pub fn root(mut self, name: &str) -> BundleBuilder {
        self.pkg_name = Some(name.to_string());
        self
    }

    /// The ROOT pkg's manifest — the program's own dep tables
    /// (`deps`/`dev-deps`; empty tables by default). No root module
    /// yet is the loud builder misuse (`expect` message names the
    /// door).
    pub fn manifest(self, m: crate::bundle::Manifest) -> BundleBuilder {
        let mut pkgs = self.pkgs;
        if let Some(pkg_name) = self.pkg_name.as_deref() {
            if let Some(slot) = pkgs.iter_mut().find(|p| p.inner.spec == pkg_name) {
                slot.inner.manifest = m;
                return BundleBuilder {
                    pkg_name: self.pkg_name,
                    pkgs,
                };
            }
        }
        panic!(
            "BundleBuilder::manifest(..) before module(..) — the manifest stamps the ROOT pkg; \
             call module(..) first"
        );
    }

    /// Compose: add one pkg (first-add wins on the name; the root is
    /// unchanged).
    pub fn pkg(self, pkg: Pkg) -> BundleBuilder {
        let mut pkgs = self.pkgs;
        if !pkgs.iter().any(|p| p.inner.spec == pkg.inner.spec) {
            pkgs.push(pkg);
        }
        BundleBuilder {
            pkg_name: self.pkg_name,
            pkgs,
        }
    }

    /// Freeze — the fixed program. The root pkg's manifest IS the
    /// bundle's manifest; a rootless compose yields the empty manifest
    /// (a run refuses it — only host-fn inspection reads such a bundle).
    pub fn build(self) -> Bundle {
        let BundleBuilder { pkg_name, pkgs } = self;
        let (pkg_name, manifest) = match pkg_name {
            Some(name) => {
                let root = pkgs
                    .iter()
                    .find(|p| p.inner.spec == name)
                    .unwrap_or_else(|| {
                        panic!(
                            "BundleBuilder::root(`{name}`) names no added pkg — add it with \
                             .pkg(..) or .module(..)"
                        )
                    });
                let mut manifest = root.inner.manifest.clone();
                if manifest.name.is_none() {
                    manifest.name = Some(name.clone());
                }
                (name, manifest)
            }
            None => (String::new(), Manifest::default()),
        };
        Bundle {
            manifest,
            pkg_name,
            pkgs,
        }
    }
}

/// One package — a FROZEN capsule record: private fields, GETTER
/// reads, composed ONLY through [`Pkg::builder()`]. The read face of
/// a loaded pkg and the row a hand lane hands to
/// [`BundleBuilder::pkg`] — the same record. (The open record both
/// faces share: today's `Mounted` rides inside until the staging
/// vocabulary seals.)
#[derive(Clone, Debug)]
pub struct Pkg {
    inner: Mounted,
}

impl Pkg {
    /// The compose lane's entry — the standard builder door: the pkg's
    /// name, its root module's text, the module's kind.
    pub fn builder(name: &str, src: &str, mode: Mode) -> PkgBuilder {
        PkgBuilder::new(name, src, mode)
    }

    /// A host surface pkg — the `.d.rut` compose door: `src` lowers to
    /// host rows (the embedding Rust binds the bodies at run time),
    /// `children` rides the mounted mod tree, `origin` names the
    /// declaring file in the refusals. `Err` is the lowering's loud
    /// half (the surface does not parse, a non-crossing signature, a
    /// declared child with no mounted module); `.manifest(..)` and
    /// `.build()` compose the rest of the pkg from here.
    pub fn host_surface(
        name: &str,
        src: &str,
        origin: &str,
        children: BTreeMap<String, crate::mods::ModSource>,
    ) -> Result<PkgBuilder, String> {
        let mut inner = crate::decl::lower_decl_module(src, &children, origin)?;
        inner.spec = name.to_string();
        Ok(PkgBuilder { inner })
    }

    /// The walk-facing constructor — every loaded pkg (the mount
    /// assembly's yield) crosses as this capsule.
    pub(crate) fn from_mounted(inner: Mounted) -> Pkg {
        Pkg { inner }
    }

    /// the pkg's mount name
    pub fn name(&self) -> &str {
        &self.inner.spec
    }

    /// the module's kind: `Mode::Decl` for a `.d.rut` surface (a host
    /// body or the surface-only dev state), `Mode::Impl` otherwise
    pub fn mode(&self) -> Mode {
        match &self.inner.body {
            MountedBody::Source { is_decl, .. } => {
                if *is_decl {
                    Mode::Decl
                } else {
                    Mode::Impl
                }
            }
            MountedBody::Host { .. } => Mode::Decl,
        }
    }

    /// the body's source text — a source body's `.rut`, a host body's
    /// root surface
    pub fn src(&self) -> &str {
        match &self.inner.body {
            MountedBody::Source { text, .. } => text,
            MountedBody::Host { root_surface, .. } => root_surface.as_deref().unwrap_or(""),
        }
    }

    /// the mounted mod tree's children, keyed by mod path
    pub fn children(&self) -> &BTreeMap<String, crate::mods::ModSource> {
        &self.inner.mods
    }

    /// the pkg's own parsed manifest
    pub fn manifest(&self) -> &crate::bundle::Manifest {
        &self.inner.manifest
    }
}

/// The pkg's compose lane — children, manifest, freeze. The state is
/// the pkg under construction (the `Mounted` record inside until
/// `.build()` freezes it — the staging vocabulary stays
/// crate-internal).
pub struct PkgBuilder {
    inner: Mounted,
}

impl PkgBuilder {
    fn new(name: &str, src: &str, mode: Mode) -> PkgBuilder {
        PkgBuilder {
            inner: Mounted {
                spec: name.to_string(),
                body: MountedBody::Source {
                    text: src.to_string(),
                    is_decl: mode == Mode::Decl,
                },
                manifest: crate::bundle::Manifest::lib(name, &[]),
                ..Default::default()
            },
        }
    }

    /// The `mod` children (the mounted tree).
    pub fn children(mut self, children: BTreeMap<String, crate::mods::ModSource>) -> PkgBuilder {
        self.inner.mods = children;
        self
    }

    /// The pkg's manifest (from `parse_manifest`).
    pub fn manifest(mut self, m: crate::bundle::Manifest) -> PkgBuilder {
        self.inner.manifest = m;
        self
    }

    /// Freeze — the fixed pkg, ready for [`BundleBuilder::pkg`].
    pub fn build(self) -> Pkg {
        Pkg { inner: self.inner }
    }
}

impl Pkg {
    /// The consumer's declaration, restamped — the compose door for
    /// lanes that add a structural row to a loaded pkg's manifest (a
    /// hand-registered host surface's presence row: the declaration is
    /// structural data the grammar's text cannot carry). Consumes the
    /// pkg; the restamped manifest replaces it.
    pub fn with_manifest(self, m: crate::bundle::Manifest) -> Pkg {
        let mut inner = self.inner;
        inner.manifest = m;
        Pkg { inner }
    }
    /// The same pkg under another name — the rename door for lanes
    /// that mount content-keyed groups under the bare name-half (the
    /// name the host-row scopes spell). The BODY rides untouched (a
    /// host surface stays a host surface — a rebuild would drop the
    /// lowered rows).
    pub fn named(self, name: &str) -> Pkg {
        let mut inner = self.inner;
        inner.spec = name.to_string();
        Pkg { inner }
    }
}
