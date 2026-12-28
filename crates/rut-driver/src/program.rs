//! THE PROGRAM VALUE — a program closure as a FROZEN value: the two
//! origins are the WIRE ([`Bundle::parse`], a packed SOURCE ZIP) and
//! HANDS ([`Bundle::builder`] — the compose lane, [`Pkg`] rows its open
//! record). Reads only: `pkgs()`/`root_spec()`/`manifest()`/
//! [`Bundle::expected_host_fns`]. The run consumes it through
//! `Session::builder()` (the run module's compose door).
//!
//! (The zip reader behind `parse` lives in `bundle/`; the staged yield
//! — `Walk`, `StagedPkg` — is the crate-internal machinery the compose
//! door folds.)

use super::RunError;
use crate::bundle::{
    manifest::validate_provider_files, pkg_fp_with_providers, render_manifest, valid_pkg_name,
    BadSpec, Manifest,
};
use crate::provider::ProviderFileRecord;
use crate::run::Walk;
use rut_compiler::{Spec, StagedPkg};
use std::collections::BTreeMap;
use std::fmt;

/// A program closure as a FROZEN value — the capsule law, taken to
/// the type level: the fields are private and there are NO compose
/// doors. A program has TWO origins — the WIRE ([`Bundle::parse`],
/// a packed source zip) and HANDS ([`Bundle::builder()`]). From nothing
/// else. Reads only.
#[derive(Debug, Clone)]
pub struct Bundle {
    /// the ROOT package's parsed `rut.jsonc` — its dep tables live
    /// here
    manifest: Manifest,
    /// the ROOT pkg's mount key — the run's entrypoint (`None` = an
    /// unrooted compose)
    root: Option<Spec>,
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
        /// the declaring file's module path (`src/index.rut`)
        declaring: String,
        /// the expectation, in the refusal's own spelling (`no
        /// `util/index.rut` beside it`)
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
        let mut staged = Vec::new();
        let (root, providers) = crate::run::stage_srczip(&entries, "", None, None, &mut staged)
            .map_err(RunError::law)?;
        let manifest = staged
            .first()
            .map(|p| p.manifest.clone())
            .unwrap_or_default();
        let pkgs = staged
            .into_iter()
            .map(|p| {
                let files = providers.get(&p.spec).cloned().unwrap_or_default();
                Pkg::from_staged(p, files)
            })
            .collect();
        Ok(Bundle {
            manifest,
            root: Some(root),
            pkgs,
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
    /// (the editor's World builder, the run chain's mounts).
    pub fn pkgs(&self) -> &[Pkg] {
        &self.pkgs
    }

    /// The program's root package key — `None` for an unrooted compose.
    /// It claims the run's entrypoint (`Session::builder().bundle(..)`).
    pub fn root_spec(&self) -> Option<&Spec> {
        self.root.as_ref()
    }

    /// The program's ROOT package's parsed `rut.jsonc` — its dep
    /// tables. A bundle without a designated root carries the empty
    /// manifest and no root key; a run refuses to compile it.
    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    /// The staged yield behind the compose door, the program CONSUMED —
    /// `Session::builder().bundle(..)` folds it: every pkg's staged row
    /// moves into the walk (a bundle is offered by value; nothing copies
    /// a package's text). Crate-internal machinery.
    pub(crate) fn into_walk(self) -> Walk {
        let Bundle { root, pkgs, .. } = self;
        let mut providers = BTreeMap::new();
        let mut staged = Vec::with_capacity(pkgs.len());
        for p in pkgs {
            if !p.providers.is_empty() {
                providers.insert(p.inner.spec.clone(), p.providers.clone());
            }
            staged.push(p.inner);
        }
        Walk {
            pkgs: staged,
            root,
            providers,
        }
    }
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
    /// The ROOT module — `name` is the root, `src` its module text
    /// (any `host fn` rows it declares ride beside ordinary source);
    /// its manifest starts empty ([`BundleBuilder::manifest`] stamps
    /// the dep tables). The builder's head: the chain starts here.
    pub fn module(name: &str, src: &str) -> BundleBuilder {
        let pkg = PkgBuilder::new("BundleBuilder::module", name, src).build();
        BundleBuilder {
            root: Some(name.to_string()),
            pkgs: vec![pkg],
        }
    }

    /// Designate the ROOT pkg by name or by its mount key's spelling —
    /// the key becomes the bundle's entrypoint and its parsed manifest
    /// rides the bundle ([`Bundle::manifest`]). The pkg itself is added
    /// through [`BundleBuilder::pkg`]/[`BundleBuilder::module`] (before
    /// or after this call); `.build()` enforces the spelling. The root
    /// text matches an added pkg by its exact identity spelling first,
    /// then by its bare name: a key spelling names exactly that key; a
    /// package restamped through [`Pkg::with_manifest`] has a NEW key —
    /// root it by NAME.
    pub fn root(mut self, spec: impl fmt::Display) -> BundleBuilder {
        let text = spec.to_string();
        if !valid_pkg_name(&text) && Spec::parse(&text).is_err() {
            panic!(
                "BundleBuilder::root(`{text}`): `{text}` is neither a package name nor a mount key — \
                 expected `[a-zA-Z0-9_]+` or `name@<16 hex>`"
            );
        }
        self.root = Some(text);
        self
    }

    /// The ROOT pkg's manifest — the program's own dep tables
    /// (`deps`/`dev-deps`; empty tables by default). No root module
    /// yet is the loud builder misuse (`expect` message names the
    /// door).
    pub fn manifest(self, m: crate::bundle::Manifest) -> BundleBuilder {
        let mut pkgs = self.pkgs;
        if let Some(root) = self.root.as_deref() {
            if let Some(idx) = root_match_index(&pkgs, root) {
                pkgs[idx].restamp(m);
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

    /// Supply the explicit provider file records for one package's
    /// manifest-declared `host.providers` rows. Bound to the matching
    /// package (by bare name or mount key); the records are validated
    /// against the manifest and included in the package's `Spec`.
    pub fn provider_files(
        mut self,
        package_name: &str,
        files: Vec<ProviderFileRecord>,
    ) -> BundleBuilder {
        let mut found = None;
        for (i, p) in self.pkgs.iter().enumerate() {
            if p.name() == package_name || p.spec().to_string() == package_name {
                found = Some(i);
                break;
            }
        }
        let Some(idx) = found else {
            panic!("BundleBuilder::provider_files: package `{package_name}` is not an added pkg");
        };
        let mut pkg = self.pkgs.remove(idx);
        pkg.set_provider_files(files);
        self.pkgs.insert(idx, pkg);
        self
    }

    /// Compose: add one pkg (first-add wins on the name; the root is
    /// unchanged).
    pub fn pkg(self, pkg: Pkg) -> BundleBuilder {
        let mut pkgs = self.pkgs;
        if !pkgs.iter().any(|p| p.name() == pkg.name()) {
            pkgs.push(pkg);
        }
        BundleBuilder {
            root: self.root,
            pkgs,
        }
    }

    /// Freeze — the fixed program. The root pkg's manifest IS the
    /// bundle's manifest; a rootless compose yields the empty manifest
    /// (a run refuses it — only host-fn inspection reads such a bundle).
    pub fn build(self) -> Bundle {
        let BundleBuilder { root, pkgs } = self;
        let (root_spec, manifest) = match root {
            Some(text) => {
                let matches = root_matches(&pkgs, &text);
                match matches.len() {
                    1 => {
                        let root_pkg = matches[0];
                        let mut manifest = root_pkg.manifest().clone();
                        if manifest.name.is_none() {
                            manifest.name = Some(root_pkg.name().to_string());
                        }
                        (Some(root_pkg.spec().clone()), manifest)
                    }
                    0 => panic!(
                        "BundleBuilder::root(`{text}`) names no added pkg — add it with \
                         .pkg(..) or .module(..)"
                    ),
                    n => panic!(
                        "BundleBuilder::root(`{text}`) names {n} added packages — spell the mount \
                         key or use a unique name"
                    ),
                }
            }
            None => (None, Manifest::default()),
        };
        Bundle {
            manifest,
            root: root_spec,
            pkgs,
        }
    }
}

/// The root-text match: the exact identity spelling first, then the
/// bare name — nothing else (a key spelling with another hash names no
/// package).
fn root_matches<'a>(pkgs: &'a [Pkg], text: &str) -> Vec<&'a Pkg> {
    let by_id: Vec<&Pkg> = pkgs
        .iter()
        .filter(|p| p.spec().to_string() == text)
        .collect();
    if !by_id.is_empty() {
        return by_id;
    }
    pkgs.iter().filter(|p| p.name() == text).collect()
}

/// The unique matching pkg's index (the manifest-stamp door), using the
/// same two-step match as [`root_matches`].
fn root_match_index(pkgs: &[Pkg], text: &str) -> Option<usize> {
    let by_id = pkgs.iter().position(|p| p.spec().to_string() == text);
    by_id.or_else(|| pkgs.iter().position(|p| p.name() == text))
}

/// One package — a FROZEN capsule record: private fields, GETTER
/// reads, composed ONLY through [`Pkg::builder()`]. The read face of
/// a loaded pkg and the row a hand lane hands to
/// [`BundleBuilder::pkg`] — the same record. (The open record both
/// faces share: [`StagedPkg`] rides inside.)
#[derive(Clone, Debug)]
pub struct Pkg {
    inner: StagedPkg,
    providers: Vec<ProviderFileRecord>,
}

impl Pkg {
    /// The compose lane's entry — the standard builder door: the pkg's
    /// name and its root module's text.
    pub fn builder(name: &str, src: &str) -> PkgBuilder {
        PkgBuilder::new("Pkg::builder", name, src)
    }

    /// The walk-facing constructor — every loaded pkg (the staging
    /// assembly's yield) crosses as this capsule.
    pub(crate) fn from_staged(inner: StagedPkg, providers: Vec<ProviderFileRecord>) -> Pkg {
        Pkg { inner, providers }
    }

    /// The package's declared provider artifact files (path + bytes),
    /// keyed by the owning exact package `Spec` at the session layer.
    pub fn providers(&self) -> &[ProviderFileRecord] {
        &self.providers
    }

    /// the pkg's package key
    pub fn spec(&self) -> &Spec {
        &self.inner.spec
    }

    /// the pkg's bare name
    pub fn name(&self) -> &str {
        self.inner.spec.pkg()
    }

    /// the root module's source text (its declared `host function`
    /// rows ride beside ordinary source) — the one list's first row
    pub fn src(&self) -> &str {
        &self.inner.files[0].text
    }

    /// the staged tree's files after the root, keyed by module path —
    /// the one list's rows after the root, each carrying its own module
    /// path
    pub fn children(&self) -> BTreeMap<String, rut_compiler::ModuleSource> {
        let mut it = self.inner.files.iter();
        it.next(); // the root row
        it.map(|m| (m.module_path.clone(), m.clone())).collect()
    }

    /// the pkg's own parsed manifest
    pub fn manifest(&self) -> &crate::bundle::Manifest {
        &self.inner.manifest
    }

    /// Recompute the package key after a structural manifest restamp —
    /// the manifest is content and rides the fingerprint.
    fn restamp(&mut self, m: crate::bundle::Manifest) {
        let name = self.inner.spec.pkg().to_string();
        validate_provider_files(&name, &m.host.providers, &provider_rows(&self.providers))
            .unwrap_or_else(|e| panic!("Pkg::with_manifest: {e}"));
        let fp = hand_fp(&m, &self.inner.files, &self.providers);
        self.inner.spec = Spec::of(&name, fp).expect("a staged package names a valid package");
        self.inner.manifest = m;
    }

    fn set_provider_files(&mut self, files: Vec<ProviderFileRecord>) {
        let name = self.inner.spec.pkg().to_string();
        let manifest = self.inner.manifest.clone();
        validate_provider_files(&name, &manifest.host.providers, &provider_rows(&files))
            .unwrap_or_else(|e| panic!("provider_files(`{name}`): {e}"));
        self.providers = files;
        let fp = hand_fp(&manifest, &self.inner.files, &self.providers);
        self.inner.spec = Spec::of(&name, fp).expect("a staged package names a valid package");
    }
}

/// A hand-built package's fingerprint: its rendered manifest plus its
/// root body (`src/index.rut`) and every reached file
/// (`src/<module_path>`). The files arrive root first, then the children
/// in module-path order — the same sequence the staged list always
/// carried.
fn provider_rows(files: &[ProviderFileRecord]) -> Vec<(String, Vec<u8>)> {
    files
        .iter()
        .map(|f| (f.path.clone(), f.bytes.clone()))
        .collect()
}

fn hand_fp(
    manifest: &Manifest,
    files: &[rut_compiler::ModuleSource],
    providers: &[ProviderFileRecord],
) -> u64 {
    // The canonical riding set (amendment A1): a path descriptor's
    // spelling is build metadata — the archive lane rewrites it to
    // `deps/<identity>`, a source manifest spells `../x`. Normalize
    // every path row to its (semantic) dep key so a RESTAMPED walked
    // package (its archive manifest carries rewritten paths and
    // `Pkg::with_manifest` re-hashes through here) fingerprints the
    // same as its hand-built twin (source-tree paths) — both through
    // `hand_fp`. An un-restamped archive-borne package hashes its raw
    // bytes and is not equated by this; the dep key and every other
    // descriptor still enter the hash.
    let mut normalized = manifest.clone();
    for table in [&mut normalized.deps, &mut normalized.dev_deps] {
        for (key, desc) in table.iter_mut() {
            if desc.contains_key("path") {
                desc.insert("path".to_string(), key.clone());
            }
        }
    }
    let rendered = render_manifest(&normalized);
    let mut rows: Vec<(String, Vec<u8>)> = Vec::new();
    for m in files {
        // the row's module path IS its `src/`-relative file — the root
        // module path `index.rut` hashes as `src/index.rut`, every
        // child as `src/<module_path>` (the same module paths the
        // archive and directory lanes carry)
        rows.push((format!("src/{}", m.module_path), m.text.as_bytes().to_vec()));
    }
    let provider_rows: Vec<(String, Vec<u8>)> = providers
        .iter()
        .map(|f| (f.path.clone(), f.bytes.clone()))
        .collect();
    pkg_fp_with_providers(rendered.as_bytes(), &rows, &provider_rows)
}

/// The pkg's compose lane — children, manifest, freeze. The state is
/// the pkg under construction; `.build()` computes its package key from
/// the riding bytes.
pub struct PkgBuilder {
    name: Box<str>,
    body: String,
    mods: BTreeMap<String, rut_compiler::ModuleSource>,
    manifest: Manifest,
    providers: Vec<ProviderFileRecord>,
}

impl PkgBuilder {
    fn new(door: &str, name: &str, src: &str) -> PkgBuilder {
        if !valid_pkg_name(name) {
            panic!("{door}(`{name}`): {}", BadSpec::name(name));
        }
        PkgBuilder {
            name: name.into(),
            body: src.to_string(),
            mods: BTreeMap::new(),
            manifest: Manifest::lib(name, &[]),
            providers: Vec::new(),
        }
    }

    /// The staged tree's child files, keyed by module path.
    pub fn children(
        mut self,
        children: BTreeMap<String, rut_compiler::ModuleSource>,
    ) -> PkgBuilder {
        self.mods = children;
        self
    }

    /// The pkg's manifest (from `parse_manifest`).
    pub fn manifest(mut self, m: crate::bundle::Manifest) -> PkgBuilder {
        self.manifest = m;
        self
    }

    /// The pkg's explicit provider artifact file records; validated
    /// against the manifest's `host.providers` rows and included in the
    /// package `Spec`.
    pub fn provider_files(mut self, files: Vec<ProviderFileRecord>) -> PkgBuilder {
        self.providers = files;
        self
    }

    /// Freeze — the fixed pkg, ready for [`BundleBuilder::pkg`]. The
    /// staged list is laid here: the root row first
    /// ([`rut_compiler::ModuleSource::root`]), then the children in key order.
    pub fn build(self) -> Pkg {
        let PkgBuilder {
            name,
            body,
            mods,
            manifest,
            providers,
        } = self;
        validate_provider_files(&name, &manifest.host.providers, &provider_rows(&providers))
            .unwrap_or_else(|e| panic!("PkgBuilder::build(`{name}`): {e}"));
        let mut files = Vec::with_capacity(1 + mods.len());
        files.push(rut_compiler::ModuleSource::root(body));
        files.extend(mods.into_values());
        let fp = hand_fp(&manifest, &files, &providers);
        let spec = Spec::of(&name, fp).expect("the builder door validated the package name");
        Pkg {
            inner: StagedPkg {
                spec,
                files,
                manifest,
                declared_by: None,
                engine_builtin: false,
            },
            providers,
        }
    }
}

impl Pkg {
    /// The consumer's declaration, restamped — the compose door for
    /// lanes that add a structural row to a loaded pkg's manifest (a
    /// hand-registered host surface's presence row: the declaration is
    /// structural data the grammar's text cannot carry). Consumes the
    /// pkg; the restamped manifest replaces it and re-derives the key.
    pub fn with_manifest(mut self, m: crate::bundle::Manifest) -> Pkg {
        self.restamp(m);
        self
    }
}
