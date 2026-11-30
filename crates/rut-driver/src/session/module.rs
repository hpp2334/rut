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
    /// functions the embedder binds at run time, exported constants,
    /// and the builtin rows (`core`'s prelude). The graph synthesizes
    /// a placeholder program from these rows.
    Host {
        /// the declared rows — [`HostRow`] carries the mod path each
        /// row lives under (`""` = the pkg root's own surface),
        /// `is_async` marks a `host async fn` (the row family expands
        /// at the mount)
        host_funcs: Vec<HostRow>,
        /// exported constants: `(name, type, raw bits)` — the surface
        /// `pub let` rows folded in (`calc_host::PI`)
        consts: Vec<(String, rut_core::types::TypeId, u64)>,
        /// Builtin containers published by name (`core` only), each
        /// with its ambient bit — `true` (`prelude builtin`) binds in
        /// every unit with no `use`, `false` (`pub builtin`) resolves
        /// only through `use`
        native_types: Vec<(String, rut_core::binary::NativeTy, bool)>,
        /// Builtin traits published by name (`core` only), same
        /// ambient-bit law as [`MountedBody::Host`]'s `native_types`
        /// Compiler-lowered builtin function names (`core` only) — no
        /// bodies; rut-lir lowers them. Each row carries its ambient
        /// bit (same law)
        native_fns: Vec<(String, bool)>,
        /// Builtin-impl methods (`core` only): the
        /// integer primitives' numeric methods — `(receiver prim, name,
        /// lowering id)`. Bodyless and hostless — rut-lir expands the
        /// method call inline, ambient on the primitive.
        native_impls: Vec<(rut_core::types::TypeId, String, rut_core::ops::Intrinsic)>,
        /// the `.d.rut` root surface the rows lowered from — `Some`
        /// for a loaded `type = "host"` pkg (the rows' only carrier;
        /// the dep-side decl tables of phase 2 read the tree off it),
        /// `None` for hand-built row sets (`core`, `Mounted::host`)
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
}

impl HostRow {
    /// A root-surface row (`path = ""`) — the flat spelling every
    /// pre-`mod` surface carries.
    pub fn root(
        name: &str,
        params: Vec<rut_core::types::TypeId>,
        ret: rut_core::types::TypeId,
        is_async: bool,
    ) -> HostRow {
        HostRow {
            path: String::new(),
            name: name.to_string(),
            params,
            ret,
            is_async,
        }
    }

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
    /// in-archive manifest, a host's in-memory build
    /// ([`Mounted::manifest`]). Json text is only a loader input; this is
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
}

impl Mounted {
    /// The same pkg under another name — `lower_decl_module`'s surface
    /// with the registration scope spelled at the offer.
    pub fn named(mut self, spec: &str) -> Mounted {
        self.spec = spec.to_string();
        self
    }

    /// Attach the parsed structural manifest — the builder-style door
    /// for hosts building worlds in memory
    /// (`Mounted::source("app", src).manifest(Manifest::lib("app", &["ink"]))`).
    /// The walk's producers stamp the same field; a hand offer without
    /// one carries `Manifest::default()`. Parsing json text is never
    /// this method's business — the host calls
    /// [`crate::bundle::parse_manifest`] itself.
    pub fn manifest(mut self, m: Manifest) -> Mounted {
        self.manifest = m;
        self
    }

    /// A source pkg — the ordinary `.rut` body. `Mounted::source("app", src)`.
    pub fn source(name: &str, text: impl Into<String>) -> Mounted {
        Mounted {
            spec: name.to_string(),
            body: MountedBody::Source {
                text: text.into(),
                is_decl: false,
            },
            ..Default::default()
        }
    }

    /// A declaration-mode pkg — a `.d.rut` surface parsed as its own
    /// unit (the surface-only dev state).
    pub fn decl(name: &str, text: impl Into<String>) -> Mounted {
        Mounted {
            spec: name.to_string(),
            body: MountedBody::Source {
                text: text.into(),
                is_decl: true,
            },
            ..Default::default()
        }
    }

    /// A host-ABI pkg: declared rows, no rut body — the embedding Rust
    /// binds them at run time. Async rows carry `is_async = true` and
    /// expand into their five-row family at the mount.
    pub fn host(name: &str, rows: Vec<HostRow>) -> Mounted {
        Mounted {
            spec: name.to_string(),
            body: MountedBody::Host {
                host_funcs: rows,
                consts: vec![],
                native_types: vec![],
                native_fns: vec![],
                native_impls: vec![],
                root_surface: None,
            },
            ..Default::default()
        }
    }

    /// A decoded `.rutc` program as a pkg's body (a compiled bundle's
    /// payload, already gated).
    pub fn compiled(name: &str, program: rut_core::binary::Program) -> Mounted {
        Mounted {
            spec: name.to_string(),
            body: MountedBody::Compiled(program),
            ..Default::default()
        }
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
    crate::mods::mount_mod_children(
        root_text,
        &format!("{prefix}{root_rel}"),
        mode,
        child_file,
        &mut read,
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
    // surface `pub let` rows fold into the const rows inside the
    // lowering; a LIB pkg's body is `src/mod.rut` (a spelled decl
    // surface on a lib is the dir lane's law — refused here, named)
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
        let computed = if files.len() == 1 && files[0].0.ends_with(".rutbundle") {
            // the COMPILED staging: the group carries the dep's
            // artifact verbatim — the identity is the bundle's WIRE
            // fingerprint (the packer hashed the archive's ride files)
            let bundle_entries = crate::bundle::parse_bundle(&files[0].1).map_err(|e| {
                format!("{prefix}: dep `{key}` names {path} — the artifact does not parse: {e}")
            })?;
            crate::bundle::identity::fp16_of(&bundle_entries, "")
        } else {
            // the SOURCE staging: the group's own files, tree-flavored
            let own: Vec<(String, Vec<u8>)> = files
                .iter()
                .filter(|(rel, _)| !rel.starts_with("deps/"))
                .cloned()
                .collect();
            crate::bundle::identity::fp16_of_tree(&own)
        };
        if computed != fp {
            return Err(format!(
                "{prefix}: dep `{key}` — the identity {dname}@{fp} does not match the group's bytes (@{computed})"
            ));
        }
        if files.len() == 1 && files[0].0.ends_with(".rutbundle") {
            // the COMPILED group: the artifact IS the dep — decode it
            // once (its own decode gate + scope rebasing ride the
            // program value) and mount its walked yield (root + its
            // groups) into this archive's world. FIRST MOUNT WINS per
            // spec: two routes carrying the same identity mount once
            let inner = crate::program::Bundle::parse(&files[0].1)
                .map_err(|e| format!("{prefix}: dep `{key}` — the artifact refuses: {e}"))?;
            let walked = inner.walk().map_err(|e| e.to_string())?;
            for p in walked.pkgs {
                if pkgs.iter().any(|m| m.spec == p.spec) {
                    continue;
                }
                pkgs.push(p);
            }
            continue;
        }
        stage_srczip(
            entries,
            &group_prefix,
            Some(crate::bundle::identity::identity(dname, fp)),
            Some(my_spec.clone()),
            pkgs,
        )?;
    }
    Ok(())
}
