//! The packer — the driver's PURE half: the directory's ONE door.
//! [`Packer::pack`] owns the dir→program conversion: the manifest
//! gates, the closure walk (the DISCOVERY engine, `walk` — over the
//! [`Fs`] and [`Depot`] seams), the dev
//! tables, compile, emission — the FS half of the reads lives in
//! `dir`, the group-source collection in `groups`, the strip arm
//! in `strip`, the decl-entry rendering in `decl_entry`. A
//! program's origins are the wire ([`crate::Bundle::parse`]) and hands
//! ([`crate::Bundle::builder`]); a DIRECTORY becomes a program by
//! packing it and parsing the bytes back. Same input directory ⇒
//! byte-identical artifact.
//!
//! TWO root kinds, ONE wire family (`format_version` is 13, always;
//! the manifest's `type` routes): a **lib** root packs **compiled**
//! (the root and every source dep ride as `.rutc` binaries (bodies +
//! surface — the linking truth); host/decl pkgs ride as their
//! declaration file sets), and a **host** root packs a **decl root**
//! (single-package: its `.d.rut` surface rides as source, nothing to
//! compile — that arm lives in `dir::pack_host_root`, no compiler
//! needed). Instantiation is owner-anchored (a generic export
//! links, its consumers request), struct methods cross on the surface's
//! inherent rows, and the pack-time scope ledger lets a loader rebase
//! every decoded program onto its own numbering.
//!
//! A `[deps]` row may pin a **url**: the pinned entry the [`Depot`]
//! serves — its groups ride along (`PkgSource::Archive` locations or
//! the staged `PkgSource::Unpacked` tree, enumerated closed — no
//! recursion); a miss is RECORDED at the mount door and the walk
//! continues (a partial but coherent program), and the doors apply
//! policy: bin refuses on any non-empty ledger (url rows speak the
//! install-first text, a recorded child-mod miss its own refusal), the
//! source lane carries the rows on [`Packed::missing`] — no fetch lane
//! exists here.
//! `.rutc` emission stays ONE path: archive-backed compiled modules
//! were rebased onto the run's numbering by the walk, so they encode
//! from `units` exactly like dir deps; only the group's FILE reads
//! (manifests, `.d.rut`, source sets) dispatch on the source. The
//! manifest rides byte-for-byte (the law) — url+sha256 rows carry into
//! the output satisfied by the rode-along groups.
//!
//! Groups emit at `deps/<name>@<fp16>/` — the package's CONTENT
//! IDENTITY, fingerprinted over its own rode source set (the four
//! canonical names among the staged entries, fixed order, absent
//! skipped). Same source ⇒ same identity: a repack of the same group
//! lands at the same dirname, and two identities of one name coexist
//! side by side. The identity order is the archive's group order.
//!
//! Refusals (never guesses): cycles and name collisions — the graph's
//! own laws, surfaced as pack errors. Source sharing stays what it
//! always was outside bundles: a directory (`rut run <dir>`).

mod decl_entry;
mod dir;
mod error;
mod groups;
pub(crate) mod staging;
mod strip;
mod walk;

pub(crate) use decl_entry::{
    check_round_trip, lower_rows_envelope, render_program_entry, rows_agree,
};

use dir::{group_file, group_manifest};
pub(crate) use error::LoadError;
pub use error::PackError;
use groups::rides_compiled;
pub(crate) use groups::{collect_source_group, generic_surface_served, has_generic_bodies};
use strip::strip_arm;
#[allow(unused_imports)] // the walk doors ride dir.rs's own imports
pub(crate) use walk::{read_lock, walk_dir, World};

use std::collections::BTreeMap;

use crate::bundle::{
    bundle_key, parse_manifest, write_bundle, Manifest, SrcZipError, MANIFEST_NAME,
};
use crate::depot::Depot;
use crate::fs::Fs;
use crate::graph::compile_units_for_pack;
use crate::mods::{rows_json, ROWS_NAME};
use crate::program::MissingDep;
use crate::run::Walk;
use crate::session::{MountedBody, Session};

/// What the packer emits (moved here from rut-native): the artifact
/// bytes, the symbol-table sidecar under `strip`, the walk's
/// url-dep miss ledger (the doors' policy input — bin refuses on it,
/// source hands the rows to the editor), and the origins the url hits
/// mounted from (the seam's answers — the editor's per-dep reads).
pub struct Packed {
    bytes: Vec<u8>,
    symtab: Option<Vec<u8>>,
    missing: Vec<MissingDep>,
    /// spec → the origin key the depot seam answered for the url hit
    /// that mounted it. IN-MEMORY ONLY — never wire data (the missing
    /// ledger's law: pre-parse, no `format_version` change, no
    /// archive bytes change).
    origins: BTreeMap<String, String>,
}

impl Packed {
    /// The artifact bytes.
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// The symbol-table sidecar — `Some` only under
    /// [`PackerBuilder::strip`] (bin mode; a source zip carries source,
    /// not symbols).
    pub fn symtab(&self) -> Option<&[u8]> {
        self.symtab.as_deref()
    }

    /// The walk's recorded misses — why a declared dep or child mod
    /// did not mount. A source-mode pack continues past them (a
    /// partial but coherent program: the unbound `use` fails at
    /// compile with the NoModule diagnostic); a bin-mode pack refuses
    /// on any non-empty ledger (url rows speak the install-first text,
    /// a recorded child-mod miss its own refusal), so a compiled
    /// artifact always answers empty here.
    pub fn missing(&self) -> &[MissingDep] {
        &self.missing
    }

    /// The origin key one url dep mounted from — the DEPOT SEAM's
    /// answer ([`crate::depot::DepEntry::origin`]: a
    /// [`crate::depot::FileDepot`] spells the home-relative
    /// `deps/<name>@<pin16>` — the same key `rut install` publishes
    /// to — the closed world its own key), recorded by the walk on
    /// the hit and carried here. The editor reads origins from this
    /// door and never re-derives the store layout. NOT wire data —
    /// the packer's in-memory yield (the missing ledger's law).
    /// `None` for a dep that mounted from no depot entry (a path dep,
    /// a recorded miss, the root itself).
    pub fn origin_of(&self, spec: &str) -> Option<&str> {
        self.origins.get(spec).map(String::as_str)
    }

    /// The one constructor — the pack lanes' yield.
    pub(crate) fn compiled(
        bytes: Vec<u8>,
        symtab: Option<Vec<u8>>,
        missing: Vec<MissingDep>,
        origins: BTreeMap<String, String>,
    ) -> Packed {
        Packed {
            bytes,
            symtab,
            missing,
            origins,
        }
    }
}

/// What the packer emits (moves here from rut-native — the mode knob).
/// `Source` is the source zip — the directory grammar over the wire
/// (`rut.jsonc` + `src/` + the closure embedded under `deps/`); `Bin`
/// is the rutbundle lane — the root compiled, the closure's groups
/// riding as `.rutc`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PackMode {
    Source,
    Bin,
}

/// The pack — FROZEN: the seams + the knobs, ready for its one act.
/// (The same capsule law: composed only through [`Packer::builder()`].)
pub struct Packer<'a> {
    fs: &'a dyn Fs,
    depot: &'a dyn Depot,
    mode: PackMode,
    strip: bool,
}

impl<'a> Packer<'a> {
    /// The compose lane's entry — the standard builder door; the
    /// seams ride the entry (the requireds, like `Pkg::builder`'s
    /// name/src/mode).
    pub fn builder(fs: &'a dyn Fs, depot: &'a dyn Depot) -> PackerBuilder<'a> {
        PackerBuilder {
            fs,
            depot,
            mode: PackMode::Source,
            strip: false,
        }
    }

    /// Pack the directory at `dir`: the manifest gates, the closure
    /// walk, the dev tables, compile, emission. Url deps ride the
    /// depot lane — a miss is RECORDED and the walk continues (a
    /// partial but coherent program), and so is a child mod the mount
    /// door cannot resolve; the doors apply policy: a bin-mode pack
    /// refuses on any non-empty ledger, the source-mode ledger rides
    /// [`Packed::missing`] (the editor's staging lane). The root's
    /// `rut.lock` pins are law at the mount door, read through the
    /// seam.
    pub fn pack(self, dir: &str) -> Result<Packed, PackError> {
        match self.mode {
            PackMode::Source => dir::pack_source(self.fs, self.depot, dir),
            PackMode::Bin => dir::pack_bin(self.fs, self.depot, dir, self.strip),
        }
    }
}

/// The pack's compose lane — the knobs, then freeze.
pub struct PackerBuilder<'a> {
    fs: &'a dyn Fs,
    depot: &'a dyn Depot,
    mode: PackMode,
    strip: bool,
}

impl<'a> PackerBuilder<'a> {
    /// `Source` (default) | `Bin`.
    pub fn mode(mut self, m: PackMode) -> PackerBuilder<'a> {
        self.mode = m;
        self
    }

    /// The symbol-strip pass (default off) — a bin-mode knob (a source
    /// zip carries source, not symbols).
    pub fn strip(mut self, on: bool) -> PackerBuilder<'a> {
        self.strip = on;
        self
    }

    /// Freeze — the fixed pack.
    pub fn build(self) -> Packer<'a> {
        Packer {
            fs: self.fs,
            depot: self.depot,
            mode: self.mode,
            strip: self.strip,
        }
    }
}

/// The bundle wire version — 13, always, ONE number for both root
/// kinds. The manifest's `type` routes the layout (a lib root packs
/// compiled, a `type = "host"` root packs its decl surface); a reader
/// refuses anything else with one re-pack recipe — never guesses.
pub(crate) const FORMAT_VERSION: u64 = 13;

/// Where a group's files ride from — the emission's read dispatch. The
/// `Dir` arm carries the DIRECTORY KEY (read through the packer's own
/// [`Fs`] seam), the `Archive` arm the walked archive's slot and the
/// group's in-archive prefix. `Unpacked` is a source-zip dep's staged
/// tree (read from the entries the depot lane mounted).
#[derive(Clone, Debug)]
pub(crate) enum PkgSource {
    Dir(String),
    Unpacked(String),
    Archive { slot: usize, prefix: String },
}

/// One fetched archive's decoded entries, kept by the walk (it records
/// only where files live: slot + prefix). `origin` is the url, for
/// error messages.
#[derive(Clone, Debug)]
pub(crate) struct Archive {
    pub(crate) origin: String,
    pub(crate) entries: Vec<(String, Vec<u8>)>,
}

/// The walked world the pack compiles over — [`Packer::pack`]
/// assembles it: the walked closure (gate run, dev tables mounted),
/// the root manifest (bytes + parse), the group-source map, the
/// archives the url deps opened, the staged trees the source-zip url
/// deps mounted, and the [`Fs`] seam the group reads dispatch through.
pub(crate) struct PackWorld<'a> {
    pub(crate) loaded: Walk,
    /// the root's `rut.jsonc`, byte-for-byte (the law)
    pub(crate) manifest_bytes: Vec<u8>,
    pub(crate) manifest: Manifest,
    /// The root's dir key — the emission spells it in the diagnostics'
    /// tree-side labels. (Reserved for the emission's group reads; the
    /// Dir reads themselves dispatch through [`PackWorld::fs`].)
    pub(crate) sources: BTreeMap<String, PkgSource>,
    pub(crate) archives: Vec<Archive>,
    /// the staged trees (the depot's `Source` bodies), keyed by mount
    /// spec — the `Unpacked` group reads
    pub(crate) staged: BTreeMap<String, Vec<(String, Vec<u8>)>>,
    /// the project tree seam — the Dir group reads
    pub(crate) fs: &'a dyn Fs,
}

/// The pkg's own source text as the rows' `""` spelling: a source
/// body's text, a host body's `.d.rut` root surface (the rows the
/// tree lowered from — the `type = "host"` flavor of the same
/// envelope). A pkg with mounted mod children always answers one of
/// the two; a compiled body's tree rows spell an empty root (the
/// binary IS the body — the `""` row is inert for it).
fn rows_root_text(pkg: &crate::session::Mounted) -> String {
    match &pkg.body {
        MountedBody::Source { text, .. } => text.clone(),
        MountedBody::Host { root_surface, .. } => root_surface.clone().unwrap_or_default(),
        _ => String::new(),
    }
}

/// Pack the walked world: compile the closure (the engine's core tree
/// rides; every other pkg is program-owned), run the strip arm under
/// `strip`, emit the entries. Answers the bundle bytes and — under `strip` — the
/// serialized symbol table. Deterministic end to end: same input dir
/// ⇒ byte-identical bundle ⇒ byte-identical symtab.
pub(crate) fn pack(
    w: &PackWorld<'_>,
    strip: bool,
) -> Result<(Vec<u8>, Option<Vec<u8>>), PackError> {
    // the name gate: the entries spell the manifest's name, so a
    // nameless manifest refuses here (the value itself rides the walk)
    if w.manifest.name.is_none() {
        return Err(PackError::law(
            "pack: the manifest has no `name`".to_string(),
        ));
    }
    let root = w.loaded.root.clone();
    // the closure's session: the walked pkgs + the engine's core tree
    // (the ONLY engine mount — `calc` and the rest are the program's
    // own closure)
    let mut session = Session::new();
    // the scope ledger: the walk namespaced each archive against its
    // own growing ledger, so the union of the stamped rows IS the
    // walked ledger — record it, then mount (compiled bodies are
    // already rebased)
    let mut ledger_rows: Vec<(rut_core::id::ScopeId, String)> = Vec::new();
    for pkg in &w.loaded.pkgs {
        for (s, spec) in &pkg.bundle_scopes {
            ledger_rows.push((*s, spec.clone()));
        }
    }
    ledger_rows.sort();
    ledger_rows.dedup();
    for (s, spec) in &ledger_rows {
        session.record_bundle_scope(*s, spec);
    }
    for pkg in w.loaded.pkgs.clone() {
        let spec = pkg.spec.clone();
        session
            .register_module(&spec, pkg)
            .map_err(|e| PackError::law(format!("pack: {e}")))?;
    }
    // the engine's core tree rides every pack world: the `core` lib and
    // the `core_host` host surface it depends on (never an archive root).
    // First mount wins, as in the run chain — a walked pkg of the same
    // name keeps its own bytes.
    if session.resolve(crate::core::CORE_HOST_PKG).is_err() {
        let _ = session.mount(crate::core::core_host_pkg());
    }
    if session.resolve(crate::core::CORE_PKG).is_err() {
        let _ = session.mount(crate::core::core_pkg());
    }
    // the rode-along closure law: every dep an archive group's manifest
    // declares must ride in this output — a group the mount skipped
    // without a source of its own would leave the output declaring a
    // dep without a group (v1: loud, named). Deps keys stay BARE
    // (source-facing grammar); group mounts key on their identity, so
    // the check matches by name half.
    for (spec, source) in &w.sources {
        if let PkgSource::Archive { .. } = source {
            let dm = group_manifest(source, &w.archives, &w.staged, w.fs)
                .map_err(|e| PackError::law(format!("pack: {e}")))?;
            for dep in dm.deps.keys() {
                let ridden = *dep == root
                    || w.sources
                        .keys()
                        .any(|k| crate::bundle::mount_name(k) == dep.as_str());
                if !ridden {
                    return Err(PackError::law(format!(
                        "pack: packed dep `{spec}` declares `{dep}`, but that group did not ride — the output would be missing its `{dep}` group; vendor this dep (unpack the url dep into your project) instead"
                    )));
                }
            }
        }
    }
    let mut units = compile_units_for_pack(&session, &root);
    if !units.diags.is_empty() || !units.ok {
        let msgs: Vec<String> = units.diags.iter().map(|d| d.msg.clone()).collect();
        return Err(PackError::law(format!("pack: {}", msgs.join("; "))));
    }
    // the pinned stability law (v22): a generic that cannot lower to an
    // instantiation-independent body refuses the pack outright — no
    // fallback lane, a published bundle carries no source
    if let Some((owner, decl, construct)) = units.template_failures.first() {
        return Err(PackError::law(format!(
            "pack: `{owner}`'s generic `{decl}` does not lower to an instantiation-independent \
             body ({construct}) — restructure the surface or share the directory; a published \
             bundle carries no source"
        )));
    }
    // a compiled group the walk never ensured cannot ride: its binary
    // still spells ITS pack's scopes, which this output's ledger does
    // not carry — refuse, never guess (v1: use it or vendor the dep)
    for (spec, source) in &w.sources {
        if let PkgSource::Archive { slot, .. } = source {
            if matches!(
                session.resolve(spec).map(|m| &m.body),
                Ok(MountedBody::Compiled(_))
            ) && !units.linked.contains_key(spec)
            {
                return Err(PackError::law(format!(
                    "pack: compiled group `{spec}` (from {}) is not part of this program's compiled closure — a bundled binary cannot ride unpackaged; use it or vendor this dep",
                    w.archives[*slot].origin
                )));
            }
        }
    }
    // the root's compiled program — produced before the strip arm (the
    // mangle mutates `units` in place); a host root cannot pack (the
    // decl arm lives in [`dir::pack_host_root`])
    let root_linked = units.linked.get(&root);
    let root_ok = matches!(
        (&session.resolve(&root).unwrap().body, root_linked),
        (MountedBody::Source { .. }, Some(&_))
    );
    if !root_ok {
        return Err(PackError::law(format!(
            "pack: {root} produced no compiled program — a host pkg (a `.d.rut` surface with no body) cannot be a bundle root; pack a source pkg instead"
        )));
    }
    let root_idx = root_linked.unwrap().0;
    // the strip arm — after the compile walk, before any encode. Two
    // laws run here, all against the packer's OWN group-kind decisions
    // (the `sources` map + `units.linked`, the same classifier the
    // encode loop applies — never a re-derivation):
    //
    // 1. the mixed-bundle refusal: a group riding as a SOURCE file set
    //    binds its compiled deps' surfaces at load, and those names
    //    would be mangled — refuse, never guess (host/decl leaf groups
    //    have no compiled deps and pass trivially);
    // 2. the mangle itself: one closure-wide string→string map over
    //    every encoded program, symbolication tables taken into the
    //    sidecar.
    // (The riding-source refusal of the pre-v22 strip arm is dead: no
    // source rides a compiled pkg anymore — the delivery law.)
    let symtab = strip_arm(
        &mut units,
        &session,
        &w.sources,
        &w.archives,
        &w.staged,
        w.fs,
        &root,
        root_idx,
        strip,
    )?;
    // the templates-must-emit law (v22): a compiled program whose
    // surface exports an OPEN generic surface must carry template
    // bodies — the delivery law's producer half. A miss here is a
    // compiler regression, never a packable shape (the consumer's
    // mount seam refuses the same shape loudly).
    for (spec, idx) in std::iter::once((root.clone(), root_idx)).chain(
        units
            .linked
            .iter()
            .filter(|(s, _)| s.as_str() != root && session.resolve(s).is_ok())
            .map(|(s, (i, _))| (s.clone(), *i)),
    ) {
        let prog = &units.programs[idx];
        if !rides_compiled(&session, &spec, &units) {
            continue;
        }
        if has_generic_bodies(prog) && !generic_surface_served(prog) {
            return Err(PackError::law(format!(
                "pack: `{spec}` owns an open generic surface but its binary serves none of it — \
                 no template bodies, no closed-union ledger rows — corrupt or doctored, re-pack \
                 the directory"
            )));
        }
        // the stability law's pack half: a template body whose
        // repr-carrying ops are not grounded would lower wrongly for
        // some instantiation — the HARD refusal, the recipe spelled
        if let Some((decl, construct)) =
            crate::compile::material::template_stability_violation(prog)
        {
            return Err(PackError::law(format!(
                "pack: `{spec}`'s generic `{decl}` does not lower to an instantiation-independent \
                 body ({construct}) — restructure the surface or share the directory; a published \
                 bundle carries no source"
            )));
        }
    }
    // ---- staging: the root's own files, then every dep group — so
    // the scope ledger's identity rows read fingerprints off the exact
    // bytes about to be emitted, and the emission order stays the law:
    // rut.jsonc, rut.scopes, the root's files, then the deps/ groups
    // in identity order.

    // the root's own file set (prefix ""): the GENERATED source entry at
    // its own `mod.entry.rut` name (wire 13 — rendered from the validated
    // surface, the `.d.ts` pattern; round-trip gated below; `--strip`
    // omits it — plaintext would leak the names the binary mangles), the
    // module rows. The manifest rides first (below) and the binary
    // (`mod.rutc`) is NOT part of the fingerprint basis — the identity
    // fingerprints the SOURCE set. (Since v22 a
    // generic-owning pkg rides NO source: its generic bodies are
    // template rows inside the binary — the delivery law.)
    let root_pkg = session
        .resolve(&root)
        .map_err(|e| PackError::law(format!("pack: {e}")))?;
    let mut root_files: Vec<(String, Vec<u8>)> = Vec::new();
    if !strip {
        let entry = render_program_entry(&units.programs[root_idx]);
        check_round_trip(&root, &units.programs[root_idx], &entry)
            .map_err(|e| PackError::law(format!("pack: {e}")))?;
        root_files.push(("mod.entry.rut".into(), entry.into_bytes()));
    }
    if !root_pkg.mods.is_empty() {
        let rows = rows_json(&rows_root_text(root_pkg), &root_pkg.mods).into_bytes();
        root_files.push((ROWS_NAME.into(), rows));
    }
    // the root's identity fingerprint: the manifest plus the staged
    // root files' canonical four, fixed order, absent skipped
    let mut root_fp_src: Vec<(String, Vec<u8>)> =
        vec![(MANIFEST_NAME.to_string(), w.manifest_bytes.clone())];
    root_fp_src.extend(root_files.iter().cloned());
    let root_fp = crate::bundle::identity::fp16_of(&root_fp_src, "");

    // ---- the dep groups, staged per source and keyed by identity
    let mut staged: BTreeMap<String, Vec<(String, Vec<u8>)>> = BTreeMap::new();
    // sources key → the identity it staged under (dir deps and url
    // roots mount under BARE keys; their groups still ride under the
    // identity, and the ledger rows spell it)
    let mut staged_by_spec: BTreeMap<String, String> = BTreeMap::new();
    for (spec, source) in &w.sources {
        if *spec == root || session.resolve(spec).is_err() {
            continue; // the root rode above; unmounted names never ride
        }
        let dm = group_manifest(source, &w.archives, &w.staged, w.fs)
            .map_err(|e| PackError::law(format!("pack: {e}")))?;
        let gname = crate::bundle::mount_name(spec);
        if dm.name.as_deref() != Some(gname) {
            return Err(PackError::law(format!(
                "pack: dep `{spec}` names itself `{}` in its manifest — expected `{gname}`",
                dm.name.as_deref().unwrap_or("<unnamed>")
            )));
        }
        let mut files: Vec<(String, Vec<u8>)> = Vec::new();
        if rides_compiled(&session, spec, &units) {
            let &(idx, _) = units.linked.get(spec).unwrap();
            // the group's manifest rides byte-for-byte: the loader reads
            // its name and mount flags from it
            let toml = group_file(source, MANIFEST_NAME, &w.archives, &w.staged, w.fs)
                .map_err(|e| PackError::law(format!("pack: {e}")))?;
            files.push((MANIFEST_NAME.into(), toml));
            files.push((
                "mod.rutc".into(),
                rut_core::binary::encode(&units.programs[idx]),
            ));
            // the GENERATED source entry (wire 13) — rendered from the
            // validated surface, round-trip gated, `--strip` omitted (the
            // strip law). ONE grammar, one rendering: whatever the
            // group's files rode from, the entry is THIS toolchain's
            // rendering of the validated surface — stale bytes re-pack.
            if !strip {
                let entry = render_program_entry(&units.programs[idx]);
                check_round_trip(spec, &units.programs[idx], &entry)
                    .map_err(|e| PackError::law(format!("pack: {e}")))?;
                files.push(("mod.entry.rut".into(), entry.into_bytes()));
            }
            // the module rows, group flavor (see the root arm above)
            if let Ok(m) = session.resolve(spec) {
                if !m.mods.is_empty() {
                    files.push((
                        ROWS_NAME.into(),
                        rows_json(&rows_root_text(m), &m.mods).into_bytes(),
                    ));
                }
            }
        } else {
            match source {
                PkgSource::Dir(gdir) | PkgSource::Unpacked(gdir) => {
                    let mods = session
                        .resolve(spec)
                        .map(|m| m.mods.clone())
                        .unwrap_or_default();
                    let is_host = matches!(
                        session.resolve(spec).map(|m| &m.body),
                        Ok(MountedBody::Host { .. })
                    );
                    if is_host {
                        // the host group's file set (wire 13): the root
                        // surface VERBATIM (file-form edges, the
                        // directory's own bytes), the tree in the rows
                        // envelope when it mounts — and the round-trip
                        // gate: the serialized envelope must mount +
                        // lower to the same rows the file-tree form did
                        // (the loader law, checked at pack). A childless
                        // host pkg keeps the flat shape (no `rut.mods`)
                        let m = session
                            .resolve(spec)
                            .map_err(|e| PackError::law(format!("pack: {e}")))?;
                        let (root_text, host_rows) = match &m.body {
                            MountedBody::Host {
                                root_surface,
                                host_funcs,
                                ..
                            } => (root_surface.clone().unwrap_or_default(), host_funcs.clone()),
                            _ => (String::new(), Vec::new()),
                        };
                        let toml = group_file(source, MANIFEST_NAME, &w.archives, &w.staged, w.fs)
                            .map_err(|e| PackError::law(format!("pack: {e}")))?;
                        files.push((MANIFEST_NAME.into(), toml));
                        files.push(("mod.d.rut".into(), root_text.clone().into_bytes()));
                        if !m.mods.is_empty() {
                            let envelope_rows = lower_rows_envelope(
                                &root_text,
                                &m.mods,
                                &format!("{gdir}/mod.d.rut"),
                            )
                            .map_err(|e| PackError::law(format!("pack: {e}")))?;
                            if !rows_agree(&host_rows, &envelope_rows) {
                                return Err(PackError::law(format!(
                                    "pack: dep `{spec}`: the rows envelope does not lower to \
                                     the tree's own rows — the generation invariant refuses \
                                     the pack"
                                )));
                            }
                            files.push((
                                ROWS_NAME.into(),
                                rows_json(&root_text, &m.mods).into_bytes(),
                            ));
                        }
                    } else {
                        collect_source_group(gdir, &dm, &mods, "", &w.staged, w.fs, &mut files)
                            .map_err(|e| PackError::law(format!("pack: {e}")))?;
                        // the module rows, group flavor (see the root arm
                        // above): the tree rides beside the file set
                        if !mods.is_empty() {
                            let text = session
                                .resolve(spec)
                                .map(rows_root_text)
                                .unwrap_or_default();
                            files.push((ROWS_NAME.into(), rows_json(&text, &mods).into_bytes()));
                        }
                    }
                }
                PkgSource::Archive { slot, prefix: old } => {
                    // copy the archive group's file set under the new
                    // prefix — the archive already decided the set
                    // (manifest, binary, surface, rows), in
                    // archive order (deterministic)
                    let archive = &w.archives[*slot];
                    for (key, bytes) in &archive.entries {
                        let Some(rest) = key.strip_prefix(old.as_str()) else {
                            continue;
                        };
                        if rest.is_empty() {
                            continue;
                        }
                        files.push((rest.to_string(), bytes.clone()));
                    }
                }
            }
        }
        // the content identity: the fingerprint over the staged file
        // set's four canonical names, fixed order
        let fp = crate::bundle::identity::fp16_of(&files, "");
        let ident = crate::bundle::identity::identity(gname, &fp);
        // a source the walk mounted under its identity must stage to
        // exactly that identity — a mismatch is a law bug, refused.
        // UNPACKED sources (a source-zip dep's tree) are exempt: their
        // identity dirs are TREE-flavored (rewritten manifest + `src/`
        // sources), a different input set from this wire fingerprint
        // by law — the staged group lands at its own wire identity and
        // the loader matches it by name half.
        let from_zip = matches!(w.sources.get(spec), Some(PkgSource::Unpacked(_)));
        if !from_zip {
            if let Some((_, key_fp)) = crate::bundle::parse_identity(spec) {
                if key_fp != fp {
                    return Err(PackError::law(format!(
                        "pack: dep `{spec}`'s mounted identity disagrees with its staged file set \
                         (`{key_fp}` vs `{fp}`) — refuse, never guess"
                    )));
                }
            }
        }
        if let Some(prev) = staged.get(&ident) {
            if prev != &files {
                return Err(PackError::law(format!(
                    "pack: two dep groups stage to the same identity `{ident}` with different file sets — \
                     refuse, never guess"
                )));
            }
            staged_by_spec.insert(spec.clone(), ident);
            continue; // the same identity rode twice — one group, exact dedup
        }
        staged.insert(ident.clone(), files);
        staged_by_spec.insert(spec.clone(), ident);
    }

    // ---- the scope ledger: one `<scope> = "<identity>"` row per
    // linked module of the packed closure (engine mounts included),
    // ascending by scope. Group rows spell their staged identity; the
    // root's row spells the root's own (the self-row — a loader maps
    // it to the bare-named root mount); a pkg with no rode file set
    // (an engine mount, a dev-table pkg) fingerprints the empty set.
    let mut ledger: Vec<(rut_core::id::ScopeId, String)> = units
        .linked
        .iter()
        .map(|(spec, &(_, scope))| {
            // a SOURCE-ZIP dep mounts under its TREE-flavored identity
            // (rewritten manifest + `src/` sources) but stages as a
            // wire group — the row spells the identity the group
            // actually stages under
            let spec = staged_by_spec
                .get(spec)
                .map(|_| spec)
                .map(|s| s.as_str())
                .unwrap_or(spec);
            let row = if let Some((n, f)) = crate::bundle::parse_identity(spec) {
                let ident = match staged_by_spec.get(spec) {
                    Some(staged) => staged.clone(),
                    None => crate::bundle::identity::identity(n, f),
                };
                if !staged.contains_key(&ident) {
                    return Err(PackError::law(format!(
                        "pack: the ledger names `{ident}`, but no group staged under that identity — \
                         the closure and the file set disagree"
                    )));
                }
                ident
            } else if let Some(ident) = staged_by_spec.get(spec) {
                // a group mounted under a bare key (a dir dep, a url
                // root riding along): its row spells the identity it
                // stages under — the load-side resolution binds the
                // identity-mounted group
                ident.clone()
            } else if spec == root {
                crate::bundle::identity::identity(&root, &root_fp)
            } else {
                // no rode file set (an engine mount, a dev-table pkg):
                // the identity of the empty set; a loader binds the
                // bare name
                crate::bundle::identity::identity(spec, &crate::bundle::identity::fp16_of(&[], ""))
            };
            Ok((scope, row))
        })
        .collect::<Result<Vec<_>, PackError>>()?;
    ledger.sort();
    let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
    // the manifest byte-for-byte, then the scope ledger
    entries.push((MANIFEST_NAME.into(), w.manifest_bytes.clone()));
    entries.push(("rut.scopes".into(), ledger_text(&ledger).into_bytes()));
    // the root's compiled binary, then its staged file set (the
    // surface, the module rows)
    entries.push((
        "mod.rutc".into(),
        rut_core::binary::encode(&units.programs[root_idx]),
    ));
    entries.extend(root_files);
    // the dep groups, identity order — the archive mirrors the
    // manifest's deps table
    for (ident, files) in &staged {
        for (rel, bytes) in files {
            entries.push((
                bundle_key(&format!("deps/{ident}/{rel}"))
                    .map_err(|e| PackError::law(format!("pack: {e}")))?,
                bytes.clone(),
            ));
        }
    }
    let bundle = write_bundle(&entries).map_err(|e| PackError::law(format!("pack: {e}")))?;
    Ok((bundle, symtab))
}

// ---- the source-zip manifest surgery -----------------------------------
// (moved home from `bundle::srczip`: ONE home per wire format — the
// publication rewrites live beside the packer that emits them)

/// Rewrite a manifest for publication inside a source zip: each
/// `dev-deps` row's descriptor becomes the one canonical path spelling
/// (`deps/<ident>/` — the group the archive carries). A manifest
/// whose dev-deps object is missing refuses when rows exist (the
/// root's dev closure IS the archive's), and rides as-is when none
/// do. The dev-deps twin of
/// [`crate::bundle::srczip::rewrite_for_zip`] — the same textual,
/// comment-aware surgery, the same re-parse gate (everything the
/// rewrite does not touch must survive).
pub(crate) fn rewrite_dev_deps_for_zip(
    text: &str,
    dev_paths: &BTreeMap<String, String>,
) -> Result<String, SrcZipError> {
    // the input parses (the ONE grammar) — the re-parse gate below
    // covers the output
    parse_manifest(text).map_err(|e| SrcZipError(format!("rut.jsonc: {e}")))?;
    let mut out = text.to_string();
    if dev_paths.is_empty() {
        return Ok(out);
    }
    let deps_span = crate::bundle::srczip::find_object_row(&out, "dev-deps").ok_or_else(|| {
        SrcZipError(format!(
            "rut.jsonc has no `dev-deps` object but the dev closure carries {} dep(s)",
            dev_paths.len()
        ))
    })?;
    let deps_text = &out[deps_span.clone()];
    let mut edits: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    for (spec, rel) in dev_paths {
        let desc = crate::bundle::srczip::find_object_row(deps_text, spec).ok_or_else(|| {
            SrcZipError(format!(
                "rut.jsonc lost its `{spec}` dev-dep row — the manifest and the closure disagree"
            ))
        })?;
        let abs = deps_span.start + desc.start..deps_span.start + desc.end;
        edits.push((abs, format!("{{ \"path\": \"{rel}\" }}")));
    }
    edits.sort_by_key(|(span, _)| std::cmp::Reverse(span.start));
    for (span, replacement) in edits {
        out.replace_range(span, &replacement);
    }
    // the re-parse gate: everything the rewrite does not touch must
    // survive
    parse_manifest(&out).map_err(|e| SrcZipError(format!("rut.jsonc: {e}")))?;
    Ok(out)
}

/// The `rut.scopes` ledger: one `<scope> = "<identity>"` row per linked
/// module of the packed closure (engine mounts included), ascending by
/// scope. A loader rebases every decoded program's foreign ids through
/// it — a reference with no row is refused, never guessed.
fn ledger_text(rows: &[(rut_core::id::ScopeId, String)]) -> String {
    let mut out = String::new();
    for (scope, spec) in rows {
        out.push_str(&format!("{scope} = \"{spec}\"\n"));
    }
    out
}
