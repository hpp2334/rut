//! THE PROGRAM VALUE — a program closure as a FROZEN value: the two
//! origins are the WIRE ([`Bundle::parse`], and a DIRECTORY becomes
//! wire via the Packer: pack it, parse the bytes back) and HANDS
//! ([`Bundle::builder`] — the compose lane, [`Pkg`] rows its open
//! record). Reads only: `pkgs()`/`root()`/`missing()`/
//! [`Bundle::expected_host_fns`]. The run consumes it through
//! `Session::builder()` (the run module's compose door).
//!
//! (The decode engine behind `parse` lives in `bundle/`; the mount
//! assembly runs once at parse. The staged yield — `Walk`, `Mounted`
//! — is the crate-internal machinery the compose door folds.)

use super::RunError;
use crate::bundle::{container, GroupKind, Layout};
use crate::run::Walk;
use crate::session::{Mounted, MountedBody};
use crate::Mode;
use std::collections::BTreeMap;

/// A program closure as a FROZEN value — the capsule law, taken to
/// the type level: the fields are private and there are NO compose
/// doors. A program has TWO origins — the WIRE ([`Bundle::parse`],
/// and a DIRECTORY becomes wire via the Packer: the packer owns the
/// dir→program walk; pack it, parse the bytes back) and HANDS
/// ([`Bundle::builder()`]). From nothing else. Reads only.
/// (Today's `run::Bundle` archive handle unified here.)
#[derive(Debug, Clone)]
pub struct Bundle {
    inner: Inner,
    /// the per-world mount assembly — the decoded archive relocates
    /// (scope-ledger namespacing, identity rebind) into the program's
    /// pkgs. Computed at parse and RE-RUN after a symbol restore; a
    /// refusal STORES here (the decode gate passed — the handle
    /// builds) and surfaces through the run chain at `.compile()`
    /// (the deferred-offer law: the fluent chain's first fallible
    /// step). The reads answer what mounted.
    mount: Result<(Vec<Pkg>, String), RunError>,
    missing: Vec<MissingDep>,
}

#[allow(clippy::large_enum_variant)]
// the payloads ARE the enum: decoded bundles move as values
// through the graph — boxing would churn every construction/match
// for a size win the graph never sees
#[derive(Debug, Clone)]
enum Inner {
    /// a decoded archive: the entry table (CRC-verified at parse) and
    /// the parsed layout (the manifest/version gate and every group's
    /// binary decode + verification, also at parse)
    Archive {
        entries: Vec<(String, Vec<u8>)>,
        layout: Layout,
    },
    /// an assembled one-member source bundle
    /// ([`BundleBuilder::build`]): identity + the name. No
    /// container bytes, no CRC, never compiled here — a run compiles
    /// the member when it is offered.
    Source { name: String },
}

/// One recorded miss — why a declared dep or child mod did not
/// mount. The walk RECORDS the miss and continues (a partial but
/// coherent program: an unbound `use` of the missing pkg fails at
/// compile with the NoModule diagnostic); the DOORS apply policy —
/// a bin-mode pack and the run lane refuse on any non-empty ledger
/// (url rows speak the install-first text, a [`MissWhy::MidEdit`]
/// child row speaks its own refusal), the source lane (the editor's
/// staging) carries the rows on [`crate::Packed::missing`].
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
    /// was there. The doors apply the policy: the CLI's run/bin doors
    /// refuse on the row (the strict pack-time Err's content,
    /// reshaped as a ledger refusal), the editor maps it to a hint.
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
    /// Parse + verify a `.rutbundle` once: the container's entry CRCs,
    /// the manifest/`format_version` gate, and every group's binary
    /// decode + verification. The DECODE gate only — a per-world mount
    /// refusal (a scope-ledger mismatch, an ambiguous identity rebind)
    /// does NOT fail the parse: it stores on the handle and surfaces
    /// through the run chain at `.compile()` (the deferred-offer law),
    /// never at the offer. The one decode per process — the handle is
    /// reusable across runs, every offer re-mounts per world.
    pub fn parse(bytes: &[u8]) -> Result<Bundle, RunError> {
        let origin = "bundle";
        let container = crate::bundle::Bundle::parse(bytes)
            .map_err(|e| RunError::law(format!("{origin}: {e}")))?;
        let layout =
            Layout::parse(&container).map_err(|e| RunError::law(format!("{origin}: {e}")))?;
        let entries = container.entries().to_vec();
        let mount = assemble(&entries, &layout);
        Ok(Bundle {
            inner: Inner::Archive { entries, layout },
            mount,
            missing: Vec::new(),
        })
    }

    /// The source-zip wire door — a packed source zip's bytes → the
    /// program value (the twin of [`Bundle::parse`], the `.rutbundle`
    /// wire): the entry manifest, the declaration-driven `mod` tree,
    /// and every embedded `deps/<identity>/` group — identity-verified
    /// against the archive's own spelling — stage as SOURCE pkgs,
    /// nothing compiled. The toolchain-tree lane's face (rut-native's
    /// tree_dir/tree_pkg ride Source-mode pack → this door), and the
    /// mirror lanes' door onto the same bytes a primed depot serves.
    pub fn parse_srczip(bytes: &[u8]) -> Result<Bundle, RunError> {
        let entries =
            crate::bundle::read_srczip(bytes).map_err(|e| RunError::law(format!("srczip: {e}")))?;
        let mut mounted = Vec::new();
        crate::session::stage_srczip(&entries, "", None, None, &mut mounted)
            .map_err(RunError::law)?;
        let root = mounted
            .first()
            .map(|p| crate::bundle::identity::mount_name(&p.spec).to_string())
            .unwrap_or_default();
        let pkgs = mounted.into_iter().map(Pkg::from_mounted).collect();
        Ok(Bundle {
            inner: Inner::Source { name: root.clone() },
            mount: Ok((pkgs, root)),
            missing: Vec::new(),
        })
    }

    /// The compose lane's entry — the standard builder door: start
    /// here, set the root module, add pkgs, freeze.
    pub fn builder() -> BundleBuilder {
        BundleBuilder {
            root: None,
            pkgs: Vec::new(),
        }
    }

    /// The program's pkgs in mount order (the root first) — the read
    /// face of a loaded program and the rows an embedder consumes
    /// (the editor's World builder, the run chain's mounts). A
    /// doctored archive whose per-world mount refused reads EMPTY
    /// (the refusal surfaces through the run chain).
    pub fn pkgs(&self) -> &[Pkg] {
        self.mount
            .as_ref()
            .map(|(pkgs, _)| pkgs.as_slice())
            .unwrap_or(&[])
    }

    /// The root pkg's name — a parsed bundle's manifest name, a built
    /// bundle's `module(..)` spelling. It claims the run's default
    /// entrypoint (`Session::builder().bundle(..)`). A doctored
    /// archive whose mount refused reads empty.
    pub fn root(&self) -> &str {
        self.mount.as_ref().map(|(_, r)| r.as_str()).unwrap_or("")
    }

    /// The decoded archive's entry table — the wire-fingerprint
    /// checks' input (the identity law hashes these bytes). A built
    /// source member carries no archive (empty).
    pub fn entries(&self) -> &[(String, Vec<u8>)] {
        match &self.inner {
            Inner::Archive { entries, .. } => entries,
            Inner::Source { .. } => &[],
        }
    }

    /// The recorded url-dep misses — always empty on this door: the
    /// wire is frozen (a parsed archive cannot carry the pack-time
    /// ledger). The ledger's carrier is the pack's own yield,
    /// [`crate::Packed::missing`] — the source lane hands the rows to the
    /// editor, the bin lane refuses on them.
    pub fn missing(&self) -> &[MissingDep] {
        &self.missing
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
        let inners: Vec<Mounted> = self.pkgs().iter().map(|p| p.inner.clone()).collect();
        crate::run::host_pkg_ctx(&inners)
    }

    /// Restore a symbol table's names and positions into the decoded
    /// programs — the load half of compile-time symbol stripping,
    /// applied ONCE, before any offer; every subsequent offer carries
    /// the restored names. Names restore closure-wide (the mangle was
    /// one map over every compiled group); the span/pos sections match
    /// by mount spec — the root answers its manifest name, a compiled
    /// group its identity key — and a section whose pkg the archive
    /// does not carry (or a map from a different build, a fn-count
    /// mismatch) matches nothing, tolerated, not an error. A source
    /// member carries nothing compiled — a no-op.
    pub fn restore_symbols(&mut self, map: &rut_core::strip::SymbolMap) {
        let Inner::Archive { layout, .. } = &mut self.inner else {
            return;
        };
        let Layout::Compiled {
            manifest,
            root,
            groups,
            ..
        } = layout
        else {
            return; // a decl root carries no programs
        };
        // names first: linking and the VM both see the real thing
        let restore: std::collections::HashMap<&str, &str> = map
            .names
            .iter()
            .map(|(m, o)| (m.as_str(), o.as_str()))
            .collect();
        let remap = |prog: &mut rut_core::binary::Program| {
            prog.interner
                .remap_tail(|s| restore.get(s).copied().unwrap_or(s).to_string());
        };
        remap(root);
        for (_, group) in groups.iter_mut() {
            if let GroupKind::Compiled(prog) = group {
                remap(prog);
            }
        }
        // then the span/pos sections, spec-resolved like the names: the
        // root's mount spec is its manifest name, a compiled group's is
        // its identity key. A fn-count mismatch means the section was
        // taken from a different build — matches nothing, tolerated
        // silently (the same law as the name rows).
        for section in &map.sections {
            let target: Option<&mut rut_core::binary::Program> =
                if manifest.name.as_deref() == Some(section.spec.as_str()) {
                    Some(root)
                } else {
                    groups.iter_mut().find_map(|(prefix, group)| {
                        let key = prefix.strip_prefix(&format!("{}/", crate::bundle::DEPS_DIR))?;
                        if key != section.spec {
                            return None;
                        }
                        match group {
                            GroupKind::Compiled(prog) => Some(prog),
                            _ => None,
                        }
                    })
                };
            if let Some(prog) = target {
                if prog.funcs.len() == section.fns.len() {
                    for (f, sy) in prog.funcs.iter_mut().zip(&section.fns) {
                        f.spans = sy.spans.clone();
                        f.pos = sy.pos.clone();
                    }
                }
            }
        }
        // the mounted pkgs re-assemble from the restored programs (the
        // assembly is deterministic per bundle — the restore is the
        // same names, re-read)
        if let Inner::Archive { entries, layout } = &self.inner {
            self.mount = assemble(entries, layout);
        }
    }

    /// The staged yield behind the compose door — `Session::builder()
    /// .bundle(..)` folds it; crate-internal machinery.
    pub(crate) fn walk(&self) -> Result<Walk, RunError> {
        let (pkgs, root) = self.mount.as_ref().map_err(|e| e.clone())?;
        Ok(Walk {
            pkgs: pkgs.iter().map(|p| p.inner.clone()).collect(),
            root: root.clone(),
        })
    }

    /// `true` for a host archive — its root is a declaration surface
    /// the embedding Rust binds, never a program (the run lane's door
    /// refuses it; an embedder may still mount the rows).
    pub fn is_host(&self) -> bool {
        matches!(
            &self.inner,
            Inner::Archive {
                layout: Layout::Decl { .. },
                ..
            }
        )
    }

    /// The mount specs the archive carries: the root's manifest name
    /// and, for a compiled root, every group's identity key — the
    /// spellings a symbol table's sections answer to. A source member
    /// carries its own name.
    pub fn carried_specs(&self) -> Vec<String> {
        match &self.inner {
            Inner::Archive { layout, .. } => match layout {
                Layout::Compiled {
                    manifest, groups, ..
                } => {
                    let mut out = Vec::new();
                    if let Some(name) = &manifest.name {
                        out.push(name.clone());
                    }
                    for (prefix, _) in groups {
                        if let Some(key) =
                            prefix.strip_prefix(&format!("{}/", crate::bundle::DEPS_DIR))
                        {
                            out.push(key.to_string());
                        }
                    }
                    out
                }
                Layout::Decl { manifest, .. } => manifest.name.clone().into_iter().collect(),
            },
            Inner::Source { name, .. } => vec![name.clone()],
        }
    }
}

/// The mount assembly, run once at parse (and again after a symbol
/// restore): the decoded archive relocates (scope-ledger namespacing,
/// identity rebind) and mounts as the program's pkgs — the same yield
/// a url dep rides. Deterministic per bundle (each assembly rebases
/// from an empty ledger against the archive's own rows).
fn assemble(
    entries: &[(String, Vec<u8>)],
    layout: &Layout,
) -> Result<(Vec<Pkg>, String), RunError> {
    let walked = container::walk_decoded(entries, layout.clone())?;
    let pkgs = walked.pkgs.into_iter().map(Pkg::from_mounted).collect();
    Ok((pkgs, walked.root))
}

/// The compose lane — reached ONLY through [`Bundle::builder()`].
/// `Pkg` rows are open data, the builder is the capsule that
/// aggregates them (first-add wins); `.build()` freezes into a
/// [`Bundle`].
pub struct BundleBuilder {
    root: Option<String>,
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
            root: Some(name.to_string()),
            pkgs: vec![pkg],
        }
    }

    /// The ROOT pkg's manifest — the program's own dep tables
    /// (`deps`/`dev-deps`; empty tables by default). No root module
    /// yet is the loud builder misuse (`expect` message names the
    /// door).
    pub fn manifest(self, m: crate::bundle::Manifest) -> BundleBuilder {
        let mut pkgs = self.pkgs;
        if let Some(root) = self.root.as_deref() {
            if let Some(slot) = pkgs.iter_mut().find(|p| p.inner.spec == root) {
                slot.inner.manifest = m;
                return BundleBuilder {
                    root: self.root,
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
            root: self.root,
            pkgs,
        }
    }

    /// Freeze — the fixed program.
    pub fn build(self) -> Bundle {
        let root = self.root.unwrap_or_default();
        Bundle {
            inner: Inner::Source { name: root.clone() },
            mount: Ok((self.pkgs, root)),
            missing: Vec::new(),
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
            MountedBody::Compiled(_) => Mode::Impl,
        }
    }

    /// the body's source text — a source body's `.rut`, a host body's
    /// root surface; a COMPILED body has none (the binary IS the body
    /// — the tree rides `children()`)
    pub fn src(&self) -> &str {
        match &self.inner.body {
            MountedBody::Source { text, .. } => text,
            MountedBody::Host { root_surface, .. } => root_surface.as_deref().unwrap_or(""),
            MountedBody::Compiled(_) => "",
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

    /// The `mod` children (from `parse_rows`).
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
