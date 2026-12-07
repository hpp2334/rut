//! The package value: its body kinds.
//!
//! A `Mounted` is pure data — a named package. The walk (the pack
//! flow's own discovery engine, `pack::walk`) yields them;
//! [`crate::run::RutRun::mount`] mounts them; the
//! compile-time mount table (the crate-internal `Session`) holds
//! them. Walker-found
//! metadata (the pkg's own manifest — dep tables included) is pub data
//! on it; the walk's own bookkeeping (where the pkg's files live) never
//! rides — it died with the walk's move to rut-native.

use std::collections::BTreeMap;

use crate::bundle::{Entry, Manifest};
use crate::mods::ModSource;

/// What a mounted pkg's body IS. The graph dispatches on this:
/// a source body compiles (and may splice), a compiled body pushes as
/// decoded, a host body synthesizes its placeholder program.
#[derive(Clone, Debug)]
#[allow(clippy::large_enum_variant)]
// the payloads ARE the enum: decoded bundles move as values
// through the graph — boxing would churn every construction/match
// for a size win the graph never sees
pub enum MountedBody {
    /// a `.rut` body — compile it. `is_decl` marks a declaration-mode
    /// pkg (a `.d.rut` surface parsed as its own unit):
    /// nothing to compile or run, but `rut dump` shows the AST.
    Source { text: String, is_decl: bool },
    /// a decoded `.rutc` program (a compiled bundle's payload): the
    /// body already exists — the graph assigns it a fresh scope,
    /// rebases its packed ids, and pushes it. The loader's decode gate
    /// (version + surface verification) has passed.
    Compiled(rut_core::binary::Program),
    /// a native/host module: no rut body — bodyless
    /// functions the embedder binds at run time, and the host rows a
    /// built-in host package binds (`core_host`).
    /// The graph synthesizes a placeholder program from these rows.
    Host {
        /// the declared rows — [`HostRow`] carries the mod path each
        /// row lives under (`""` = the pkg root's own surface),
        /// `is_async` marks a `host async fn` (the row family expands
        /// at the mount)
        host_funcs: Vec<HostRow>,
        /// the `.d.rut` root surface the rows lowered from — `Some`
        /// for a loaded `type = "host"` pkg (the rows' only carrier;
        /// the dep-side decl tables of phase 2 read the tree off it),
        /// `None` for hand-built row sets (`core`, a `.host(..)` mount)
        root_surface: Option<String>,
    },
}

/// One declared host row: the mod path it lives under (`""` = the
/// pkg root's own surface, `"net"`, `"net/tls"`), its own name, the
/// signature, and the async flag (`is_async` marks a `host async fn`
/// — the row family expands at the mount).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostRow {
    /// the module path relative to the pkg root — `""` for a row on
    /// the root surface (flat pkgs), `"net"` / `"net/tls"` under a
    /// `mod` tree
    pub path: String,
    /// the row's own name (`connect`) — never path-qualified
    pub name: String,
    pub params: Vec<rut_core::types::TypeId>,
    pub ret: rut_core::types::TypeId,
    pub is_async: bool,
    /// the row's declared TYPE parameters (`pub host fn f<T>()`) —
    /// the compiler's own lane. The wire `params` lead with one `u32`
    /// per type parameter (the linked type id crosses prepended), so
    /// the engine binding's Rust shape is unchanged; this count tells
    /// the surface builder how many of `params` those are.
    pub type_params: usize,
}

impl HostRow {
    /// The scope-relative registration spelling: `name` at the root,
    /// `path::name` under a module (each mod path segment a `::`
    /// component — `net/tls` + `handshake` spells `net::tls::handshake`)
    /// — what [`rut_vm::HostPkg`]'s builder accepts and the mount
    /// table's per-scope keys carry (the pkg scope prefixes at the
    /// install).
    pub fn rel_name(&self) -> String {
        let mut out = String::new();
        for seg in self.path.split('/') {
            if !out.is_empty() {
                out.push_str("::");
            }
            out.push_str(seg);
        }
        if !out.is_empty() {
            out.push_str("::");
        }
        out.push_str(&self.name);
        out
    }

    /// The FULL registration name — `pkg::path::name` (`myhost::net::connect`).
    /// The one source for the registration string: the synthesized
    /// surface's host ids and the expected-fns table both spell it
    /// through here; flat rows are the `path = ""` case — they spell
    /// `pkg::name` (`myhost::name`).
    pub fn full_name(&self, pkg: &str) -> String {
        format!("{pkg}::{}", self.rel_name())
    }
}

impl Default for MountedBody {
    /// An empty source body — the manifest-only pkg (a pkg whose
    /// entries ride on other fields) parses to an empty unit.
    fn default() -> MountedBody {
        MountedBody::Source {
            text: String::new(),
            is_decl: false,
        }
    }
}

/// One package: the bare name it answers to, its entry files, its body
/// ([`MountedBody`]), and the walker-found metadata. Pure data — mount it
/// to a run with [`crate::run::RutRun::mount`].
#[derive(Clone, Debug, Default)]
pub struct Mounted {
    /// the exact package name — bare `[a-zA-Z0-9_]+`
    pub spec: String,
    pub entry: Entry,
    /// the body: `.rut` source, a decoded `.rutc`, or the native rows
    pub body: MountedBody,
    /// The mounted bundle's own scope ledger — the pack-time module set
    /// (this root plus its groups), already namespaced into this
    /// session's numbering. The compiled walk's dep list: v21's
    /// split-pack root carries no foreign references (its bodies ride as
    /// source), so the binary's foreign scan sees none of these. Empty
    /// for source, host, and decl-root mounts.
    pub bundle_scopes: Vec<(rut_core::id::ScopeId, String)>,
    /// The pkg's mounted file modules (the `mod` tree's children),
    /// keyed by mod path (`"layout"`, `"layout/grid"`) — the loader
    /// mounts them by DECLARATION (`mod NAME;` resolves against
    /// `NAME/mod.rut` beside the declaring file), never a directory
    /// listing. The root file itself is the body's text, never a row
    /// here. Empty for flat packages: every manifest-spelled source
    /// set stays byte-stable, and a flat pkg's compile is untouched.
    pub mods: BTreeMap<String, ModSource>,
    /// The pkg's own parsed manifest — the STRUCTURAL form every
    /// producer stamps: the walk's `rut.jsonc` read, a bundle group's
    /// in-archive manifest, a hand pkg's builder stamp
    /// ([`PkgBuilder::manifest`](crate::PkgBuilder::manifest)). Json
    /// text is only a loader input; this is
    /// the one mechanism — the dep tables (`deps`, `dev-deps`) are read
    /// off it, never off pkg fields (the old flat `deps` field folded
    /// in here). For a walked pkg the WHOLE
    /// manifest rides, dev rows included, so a program root's
    /// self-build allowlist reads its own `dev-deps` back later.
    pub manifest: Manifest,
    /// The first-mount edge: WHO pulled this pkg into the world — the
    /// parent spec whose dep row declared it (a dir walk), the archive
    /// root whose group it rides (a bundle), or `None` (a hand offer,
    /// or the walk's own root). Pure diagnostic data: the uses
    /// diagnostic's later "pulled by `a`" clause reads it.
    pub mounted_by: Option<String>,
    /// This pkg IS the engine-mounted core tree — set by the embedded
    /// constructors alone ([`crate::core::core_pkg`] /
    /// [`crate::core::core_host_pkg`]). The core-only exemptions'
    /// identity key: a pkg merely NAMED `core`/`core_host` carries no
    /// marker, the mount law refuses the claim, and the gates read the
    /// marker — never the user-controlled spec string.
    pub engine_core: bool,
}

impl Mounted {
    /// The pkg's source-tree fingerprint — the mount law's identity
    /// key: for a lib, the root body (`src/mod.rut`) plus every
    /// declared child's file; for a host pkg, its root surface. Files
    /// are length-framed and sorted by [`crate::bundle::identity::
    /// fp16_of_tree`]. The manifest is not part of the identity (its
    /// parsed form is what rides; the gate's own flag reads it).
    /// `None` when the body carries no source (a compiled group mounts
    /// under its identity, never a reserved bare name).
    pub(crate) fn source_fingerprint(&self, root: &str) -> Option<String> {
        let mut files: Vec<(String, Vec<u8>)> = Vec::new();
        match &self.body {
            MountedBody::Source {
                text,
                is_decl: false,
            } => {
                files.push((root.to_string(), text.clone().into_bytes()));
            }
            MountedBody::Host { root_surface, .. } => {
                files.push((root.to_string(), root_surface.clone()?.into_bytes()));
            }
            _ => return None,
        }
        for m in self.mods.values() {
            files.push((format!("src/{}", m.file), m.text.clone().into_bytes()));
        }
        Some(crate::bundle::identity::fp16_of_tree(&files))
    }

    /// Is this pkg byte-identical to the engine's embedded tree of its
    /// own name? (the mount law's adoption key — a walk/pack/store
    /// door carrying the REAL bytes gains the marker; a forged
    /// variant's fingerprint diverges)
    pub(crate) fn is_engine_tree(&self) -> bool {
        let (files, root): (&[(&str, &str)], &str) = match self.spec.as_str() {
            s if s == crate::core::CORE_PKG => (&crate::core::CORE_FILES[1..], "src/mod.rut"),
            s if s == crate::core::CORE_HOST_PKG => {
                (&crate::core::CORE_HOST_FILES[1..], "src/core.d.rut")
            }
            _ => return false,
        };
        let Some(fp) = self.source_fingerprint(root) else {
            return false;
        };
        fp == crate::core::source_fp(files)
    }

    pub fn named(mut self, spec: &str) -> Mounted {
        self.spec = spec.to_string();
        self
    }
}

/// one zip entry's text, decoded — `None` when the name is absent
/// (a missing module is the caller's loud error to name)
fn zip_text(entries: &[(String, Vec<u8>)], rel: &str) -> Option<String> {
    entries
        .iter()
        .find(|(n, _)| n == rel)
        .map(|(_, b)| String::from_utf8_lossy(b).into_owned())
}

/// The declaration-driven mod tree over the archive: every
/// `mod NAME;` in `root_text` resolves against the zip's two child
/// spellings BESIDE THE DECLARING FILE — `<parent dir>/NAME/<child_file>`
/// and `<parent dir>/NAME.rut` — both present is the loader's loud
/// ambiguity, either alone mounts, neither the loud miss. The parent
/// file's directory has one home, [`crate::mods::child_dir`] (the
/// parent's root-relative record), so a single-file parent
/// `src/m/a.rut` probes `src/m/b/…`, never `src/m/a/b/…`. The read
/// closure remembers each mounted child's record by mod path (the root
/// seeded with its own `src/`-relative name) — the record is also what
/// it lays down for the display law. [`crate::mods::mount_mod_children`]
/// with the archive lookup; `root_rel` (prefix-joined) is the root's
/// file identity for the cycle guard.
fn srczip_mods(
    entries: &[(String, Vec<u8>)],
    prefix: &str,
    root_rel: &str,
    root_text: &str,
    mode: crate::Mode,
    child_file: &str,
) -> Result<BTreeMap<String, crate::mods::ModSource>, String> {
    let base = format!("{prefix}src/");
    // the parents' records by mod path — the root's `src/`-relative
    // name, each child's entry key stripped of `{prefix}src/`. This
    // map is the PROBE chain (a parent's file, as `child_probes` reads
    // it), so it stays `src/`-relative; the DISPLAY record handed back
    // to the mount is this key minus the root's own directory.
    let root_record = root_rel
        .strip_prefix("src/")
        .unwrap_or(root_rel)
        .to_string();
    // THE ROOT'S OWN DIRECTORY — the display law's prefix (the FS
    // lane's record is the found file relative to the ROOT FILE's
    // directory: `tool/mod.d.rut` under a root at `src/app/mod.d.rut`,
    // `mod.rut`'s own directory empty for the default root)
    let root_dir = crate::mods::child_dir(&root_record).to_string();
    let display = |rel: &str| -> String {
        // the subtraction is a no-op for the default root (the prefix
        // is empty), so the flat-root records stay byte-identical
        match rel.strip_prefix(&format!("{root_dir}/")) {
            Some(rest) => rest.to_string(),
            None => rel.to_string(),
        }
    };
    let mut records: BTreeMap<String, String> =
        BTreeMap::from([(String::new(), root_record.clone())]);
    let mut read = |parent: &str, child: &str| -> Result<crate::mods::ChildLookup, String> {
        let parent_file = records
            .get(parent)
            .map_or(root_record.as_str(), String::as_str);
        let (dir_rel, file_rel) = crate::mods::child_probes(parent_file, child, child_file);
        let dir_form = format!("{base}{dir_rel}");
        let file_form = format!("{base}{file_rel}");
        let child_path = if parent.is_empty() {
            child.to_string()
        } else {
            format!("{parent}/{child}")
        };
        match (zip_text(entries, &dir_form), zip_text(entries, &file_form)) {
            (Some(_), Some(_)) => Ok(crate::mods::ChildLookup::Ambiguous),
            (Some(text), None) => {
                records.insert(child_path, dir_rel.clone());
                Ok(crate::mods::ChildLookup::Found {
                    text,
                    canon: dir_form,
                    file: display(&dir_rel),
                })
            }
            (None, Some(text)) => {
                records.insert(child_path, file_rel.clone());
                Ok(crate::mods::ChildLookup::Found {
                    text,
                    canon: file_form,
                    file: display(&file_rel),
                })
            }
            (None, None) => Ok(crate::mods::ChildLookup::Missing),
        }
    };
    // the source-zip wire lane: no ledger rides it (a parsed srczip
    // cannot carry the pack-time ledger) — a declared-but-missing child
    // mounts childless, the compile's use-site miss is the loud half
    crate::mods::mount_mod_children(
        root_text,
        &format!("{prefix}{root_rel}"),
        mode,
        child_file,
        &mut read,
        &mut |_| {},
    )
}

/// Mount one package under `prefix` — the archive root (`""`), or an
/// embedded `deps/<name>@<fp16>/` group (`spec` then carries the
/// identity spelling, `mounted_by` the declaring pkg). The tree
/// mounts by DECLARATION over the entries
/// ([`crate::mods::mount_mod_children`] with a lookup resolving the
/// two child spellings against the archive), and the embedded groups
/// recurse with their identity VERIFIED — `fp16_of_tree` over the
/// group's own files must equal the directory's spelling (the
/// packer's half of the law).
pub(crate) fn stage_srczip(
    entries: &[(String, Vec<u8>)],
    prefix: &str,
    spec: Option<String>,
    mounted_by: Option<String>,
    pkgs: &mut Vec<Mounted>,
) -> Result<(), String> {
    let manifest_text = zip_text(entries, &format!("{prefix}rut.jsonc"))
        .ok_or_else(|| format!("{prefix}: the archive carries no rut.jsonc"))?;
    // the zip boundary parses on the ONE grammar (the stamped wire
    // pair is legal-optional)
    let manifest = crate::bundle::parse_manifest(&manifest_text)
        .map_err(|e| format!("{prefix}rut.jsonc: {e}"))?;
    let name = manifest
        .name
        .clone()
        .ok_or_else(|| format!("{prefix}rut.jsonc: no `name`"))?;
    // the entry mount, by pkg type — the dir lane's own dispatch: a
    // HOST pkg's surface is a `.d.rut` (a spelled `entry.type` wins,
    // `src/mod.d.rut` the default root), LOWERED to host rows — the
    // rows are `pub host fn` only (a surface `pub const` refuses at
    // the lowering; the host-surface const lane is gone); a LIB
    // pkg's body is `src/mod.rut` (a spelled decl surface on a lib
    // is the dir lane's law — refused here, named)
    let pkg = match manifest.pkg_type {
        crate::bundle::PkgType::Host => {
            let rel = match &manifest.entry.type_path {
                Some(tp) => tp.trim_start_matches("./").to_string(),
                None => "mod.d.rut".to_string(),
            };
            let root_rel = format!("src/{rel}");
            let root_text = zip_text(entries, &format!("{prefix}{root_rel}")).ok_or_else(|| {
                format!("{prefix}: no {root_rel} — the entry surface the manifest names")
            })?;
            let mods = srczip_mods(
                entries,
                prefix,
                &root_rel,
                &root_text,
                crate::Mode::Decl,
                "mod.d.rut",
            )?;
            let mut m =
                crate::decl::lower_decl_module(&root_text, &mods, &format!("{prefix}{root_rel}"))
                    .map_err(|e| format!("{prefix}{root_rel}: {e}"))?;
            m.entry = manifest.entry.clone();
            m
        }
        crate::bundle::PkgType::Lib => {
            // the dir lane's own mount law: `src/mod.rut` is the root
            // body when it exists (a spelled `entry.type` beside it is
            // the surface, never the root); no `mod.rut` with a
            // spelled `entry.type` is the surface-only dev state; a
            // lib with neither refuses
            let body_rel = "src/mod.rut";
            let body_text = zip_text(entries, &format!("{prefix}{body_rel}"));
            let (root_rel, root_text, is_decl) = if let Some(text) = body_text {
                ("src/mod.rut".to_string(), text, false)
            } else if let Some(tp) = &manifest.entry.type_path {
                let rel = format!("src/{}", tp.trim_start_matches("./"));
                let text = zip_text(entries, &format!("{prefix}{rel}")).ok_or_else(|| {
                    format!("{prefix}: no {rel} — the entry surface the manifest names")
                })?;
                (rel, text, true)
            } else {
                return Err(format!(
                    "{prefix}: no {body_rel} — the entry module the manifest names"
                ));
            };
            let mods = if is_decl {
                // the surface-only dev state mounts no children (the
                // compile refuses a decl-mode pkg carrying mods — the
                // dir lane's law)
                Default::default()
            } else {
                srczip_mods(
                    entries,
                    prefix,
                    &root_rel,
                    &root_text,
                    crate::Mode::Impl,
                    "mod.rut",
                )?
            };
            Mounted {
                spec: String::new(),
                entry: manifest.entry.clone(),
                body: MountedBody::Source {
                    text: root_text,
                    is_decl,
                },
                bundle_scopes: Vec::new(),
                mods,
                manifest: crate::bundle::Manifest::default(),
                mounted_by: None,
                engine_core: false,
            }
        }
    };
    // the embedded groups the manifest's rewritten rows name — the
    // `deps` closure, PLUS the root's own `dev-deps` (a dev-dep's rows
    // only ever ride the archive's ROOT manifest — a packed dep's
    // dev-deps refuse at the pack — so mounting them here is the
    // self-build law: the dev table mounts for the root only)
    let groups: Vec<(String, String)> = manifest
        .deps
        .iter()
        .chain(manifest.dev_deps.iter())
        .filter_map(|(key, desc)| {
            desc.get("path")
                .filter(|p| p.starts_with("deps/"))
                .map(|p| (key.clone(), p.clone()))
        })
        .collect();
    let my_spec = spec.clone().unwrap_or_else(|| name.clone());
    let pkg = Mounted {
        manifest,
        mounted_by,
        ..pkg.named(&my_spec)
    };
    pkgs.push(pkg);
    for (key, path) in groups {
        // identity is the directory's own spelling — read, never
        // hand-typed — and the group's bytes must vouch for it. THE
        // IDENTITY INPUT is flavor-matched to the packer's staging:
        // a SOURCE group's own files (the rewritten manifest + `src/`
        // — the group's embedded `deps/` subtree rides the archive but
        // is not part of the fingerprint) hash tree-flavored; a
        // COMPILED group stages as ONE `.rutbundle` artifact whose
        // wire fingerprint hashes the ARCHIVE's ride files (the
        // packer hashed the bundle's own entries)
        let id = path.rsplit('/').next().unwrap_or_default();
        let Some((dname, fp)) = crate::bundle::identity::parse_identity(id) else {
            return Err(format!(
                "{prefix}: dep `{key}` names {path} — not an identity spelling"
            ));
        };
        let group_prefix = format!("{prefix}{path}/");
        let files: Vec<(String, Vec<u8>)> = entries
            .iter()
            .filter(|(n, _)| n.starts_with(&group_prefix))
            .map(|(n, b)| (n[group_prefix.len()..].to_string(), b.clone()))
            .collect();
        if files.is_empty() {
            return Err(format!(
                "{prefix}: dep `{key}` names {path} — the archive carries no such group"
            ));
        }
        // ONE decode per artifact: a COMPILED group's `.rutbundle`
        // parses ONCE through the program value — the wire-fingerprint
        // check reads the handle's entries, the mount rides its walked
        // yield. A SOURCE group hashes its own files tree-flavored.
        let compiled = if files.len() == 1 && files[0].0.ends_with(".rutbundle") {
            Some(crate::program::Bundle::parse(&files[0].1).map_err(|e| {
                format!("{prefix}: dep `{key}` names {path} — the artifact does not parse: {e}")
            })?)
        } else {
            None
        };
        let computed = match &compiled {
            // the COMPILED staging: the group carries the dep's
            // artifact verbatim — the identity is the bundle's WIRE
            // fingerprint (the packer hashed the archive's ride files)
            Some(program) => crate::bundle::identity::fp16_of(program.entries(), ""),
            // the SOURCE staging: the group's own files, tree-flavored
            None => {
                let own: Vec<(String, Vec<u8>)> = files
                    .iter()
                    .filter(|(rel, _)| !rel.starts_with("deps/"))
                    .cloned()
                    .collect();
                crate::bundle::identity::fp16_of_tree(&own)
            }
        };
        if computed != fp {
            return Err(format!(
                "{prefix}: dep `{key}` — the identity {dname}@{fp} does not match the group's bytes (@{computed})"
            ));
        }
        if let Some(program) = compiled {
            // the COMPILED group: the artifact IS the dep — the decode
            // above carried its own gate (the container CRC, the
            // version gate, every group's decode) and the scope
            // rebasing rides the program value; mount its walked yield
            // (root + its groups) under the group's CONTENT IDENTITY.
            // The two spellings coexist by law: a bare `use` head
            // resolves the bare mount its own row staged (the per-row
            // binding law), the identity ride dedups per identity
            // (first mount wins) so the same artifact routed twice
            // mounts once
            let walked = program.walk().map_err(|e| e.to_string())?;
            for p in walked.pkgs {
                if pkgs.iter().any(|m| m.spec == p.spec) {
                    continue;
                }
                pkgs.push(p);
            }
            continue;
        }
        // the SOURCE group's root mounts under the ROW's key — the
        // bare, source-facing spelling (a bare `use` head resolves its
        // own row's mount first). The identity stays in the directory
        // layout; the fp verification above keeps the anti-tamper law
        stage_srczip(
            entries,
            &group_prefix,
            Some(key),
            Some(my_spec.clone()),
            pkgs,
        )?;
    }
    Ok(())
}
