//! The driver's pure walk remainder: the pin arithmetic
//! ([`sha256_hex`]) and the decoded-archive mount assembly
//! (`walk_decoded` — the per-world half of
//! [`crate::Bundle::parse`](crate::Bundle) + offer). The identity/
//! wire-row staging lives in `pack/staging` (the walk's home); the
//! directory walk itself is `pack/walk` (the packer's discovery
//! engine). Every read here is an in-memory entry.

use std::collections::BTreeMap;

use rut_core::id::ScopeId;

use crate::bundle::{Layout, DEPS_DIR};
use crate::pack::staging::{
    bundle_entry_pkg, identity_rebind_map, rebind_identity_owners, resolve_ledger_row, rows_mods,
};
use crate::run::{RunError, Walk};
use crate::session::{Mounted, MountedBody};

/// The hex sha256 of `bytes` — the pin law's arithmetic. Public while
/// the flat cache lives in rut-native (its entries name themselves by
/// it) and the tests pin fixtures by it; the depot's hashing door is
/// [`EntryMeta::of`](crate::EntryMeta::of) — a depot consumer never
/// hashes.
pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(digest.len() * 2);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

/// Namespace one archive's scope ledger into `recorded`'s numbering and
/// answer the map that rebases the archive's programs with it — the
/// CDN law: per-package bundles are packed INDEPENDENTLY, so their
/// pack-time numberings argue; each archive's rows shift above
/// everything already recorded (boot passes through) and its binaries
/// rebase BEFORE mounting, so every id resolves through its OWN
/// archive's rows. Fails only when the numbering space itself is
/// exhausted (4096 scopes; boot owns 0).
fn namescope_ledger(
    recorded: &BTreeMap<ScopeId, String>,
    scopes: &[(ScopeId, String)],
) -> Result<impl Fn(ScopeId) -> ScopeId, String> {
    let max = recorded
        .keys()
        .copied()
        .max()
        .unwrap_or(rut_core::id::BOOT_SCOPE);
    let base = max
        .checked_add(1)
        .filter(|next| *next as u32 <= rut_core::id::MAX_SCOPE)
        .ok_or_else(|| "the bundle scope numbering space is exhausted".to_string())?;
    for &(s, _) in scopes {
        if s != rut_core::id::BOOT_SCOPE && base as u32 + s as u32 > rut_core::id::MAX_SCOPE {
            return Err(format!(
                "the bundle's scope ledger reaches scope {s}, which does not fit above this program's {base} — the numbering space is exhausted"
            ));
        }
    }
    Ok(move |s: ScopeId| {
        if s == rut_core::id::BOOT_SCOPE {
            s
        } else {
            base + s
        }
    })
}

/// The decoded archive's mount assembly, per world: entries + layout
/// (already CRC-verified and decode-verified at
/// [`crate::Bundle::parse`]) → the walked yield ([`Walk`]) — the
/// scope-ledger namespacing, the identity rebind, the group mounts.
/// No filesystem, no network: the same contract a url dep rides.
/// This is the per-offer half; the decode half ran once at parse.
pub(crate) fn walk_decoded(
    entries: &[(String, Vec<u8>)],
    layout: Layout,
) -> Result<Walk, RunError> {
    let origin = "bundle";
    let err = |msg: String| RunError::law(format!("{origin}: {msg}"));
    let mut pkgs: BTreeMap<String, Mounted> = BTreeMap::new();
    let (manifest, root, scopes, groups) = match layout {
        Layout::Compiled {
            manifest,
            root,
            scopes,
            groups,
        } => (manifest, root, scopes, groups),
        Layout::Decl { manifest, .. } => {
            // the decl root: a host pkg — the surface mounts as the
            // pkg's host rows through `bundle_entry_pkg` (the lane a
            // host group rides inside a bundle). Single-package: no
            // groups, no ledger, no closure — a LEAF, done.
            let root_spec = manifest
                .name
                .clone()
                .ok_or_else(|| err("rut.jsonc has no `name`".into()))?;
            let pkg = bundle_entry_pkg(entries, "", &manifest)
                .map_err(|e| RunError::law(format!("{origin}: {e}")))?
                .named(&root_spec);
            pkgs.insert(root_spec.clone(), pkg);
            return Ok(Walk {
                pkgs: pkgs.into_values().collect(),
                root: root_spec,
            });
        }
    };
    let root_spec = manifest
        .name
        .clone()
        .ok_or_else(|| err("rut.jsonc has no `name`".into()))?;
    // the identity rebind map: the group identities this archive
    // carries, by bare name — the owner-name law's inputs
    let group_idents: Vec<String> = groups
        .iter()
        .filter_map(|(p, _)| p.strip_prefix(&format!("{DEPS_DIR}/")).map(str::to_string))
        .collect();
    let (rebind, ambiguous) = identity_rebind_map(&group_idents);
    // the root's own content identity — the self-row's binding reads
    // it (the rode source set at the archive root)
    let root_fp = crate::bundle::fp16_of(entries, "");
    // the scope ledger first, namespaced: the rows shift into a fresh
    // range (the container walk starts from an empty ledger — boot
    // passes through) and the root's program rebases with the same map
    // BEFORE mounting — the graph later resolves every decoded foreign
    // id through these rows. Each row's spelling resolves to its mount
    // key (the group identity, the bare root, or the bare name).
    let recorded: BTreeMap<ScopeId, String> = BTreeMap::new();
    let remap = namescope_ledger(&recorded, &scopes).map_err(err)?;
    let scopes: Vec<(ScopeId, String)> = scopes
        .into_iter()
        .map(|(s, spec)| {
            let key = resolve_ledger_row(entries, &root_spec, &root_fp, &spec);
            (remap(s), key)
        })
        .collect();
    let root = rut_core::link::rebase(root, &remap);
    // the identity rebind, root flavor: the root's mirrors name their
    // pack-time owners bare — rebind to the identities (the root's own
    // module name stays bare: that IS its mount key)
    let mut root = root;
    rebind_identity_owners(&mut root, &rebind, false, &ambiguous, origin).map_err(err)?;
    // the root: a compiled module (the packer refuses any other root).
    // The mount seam's anti-doctoring law (v22): a generic-owning unit
    // must carry its template bodies INSIDE the binary — a generic
    // surface with an empty template section is a torn or doctored
    // bundle (the pack could not have produced it). Non-generic units
    // pass trivially.
    if crate::pack::has_generic_bodies(&root) && !crate::pack::generic_surface_served(&root) {
        return Err(err(format!(
            "`{root_spec}` owns an open generic surface but its binary serves none of it — no \
             template bodies, no closed-union ledger rows — corrupt or doctored, re-pack the \
             directory"
        )));
    }
    let mods = rows_mods(entries, "").map_err(err)?;
    pkgs.insert(
        root_spec.clone(),
        Mounted {
            spec: root_spec.clone(),
            body: MountedBody::Compiled(root),
            entry: manifest.entry.clone(),
            mods,
            bundle_scopes: scopes.clone(),
            manifest: manifest.clone(),
            ..Default::default()
        },
    );
    // the archive's group prefixes (root "" first) — the identity map
    // for the rows' stamping below
    let mut prefixes: BTreeMap<String, String> = BTreeMap::new();
    prefixes.insert(root_spec.clone(), String::new());
    for (prefix, kind) in &groups {
        let dep_toml = crate::bundle::read_entry(entries, &format!("{prefix}/rut.jsonc"))
            .map_err(|e| RunError::law(format!("{origin}: {e}")))?;
        // the group manifest parses on the ONE grammar (a repacked
        // archive's group manifests carry at most the wire pair —
        // legal-optional)
        let dm = crate::bundle::parse_manifest(&dep_toml)
            .map_err(|e| RunError::law(format!("{origin}: {prefix}/rut.jsonc: {e}")))?;
        let name = dm
            .name
            .clone()
            .ok_or_else(|| err(format!("{prefix}/rut.jsonc has no `name`")))?;
        // the mount key IS the content identity — the reader validated
        // the dirname's shape, name-vs-manifest, and fingerprint-over-
        // content, so two identities of one name mount side by side
        // and the same identity mounts once (exact dedup)
        let key = prefix
            .strip_prefix(&format!("{DEPS_DIR}/"))
            .map(str::to_string)
            .unwrap_or_else(|| name.clone());
        if pkgs.contains_key(&key) {
            continue; // first mount wins — per-identity exact dedup
        }
        let pkg = match kind {
            crate::bundle::GroupKind::Compiled(program) => {
                // rebase first, THEN check own-vs-ledger — both sides
                // of the comparison shift by the same map, so the law
                // (the row must be the scope the binary itself
                // carries) is unchanged, and the stored binary is the
                // namespaced one
                let mut program = rut_core::link::rebase(program.clone(), &remap);
                // the module rides under its MOUNT KEY and its owner
                // rows rebind to the identities (the linker merges by
                // module name and anchors instantiations on owner
                // names — two identities of one name coexist)
                rebind_identity_owners(&mut program, &rebind, true, &ambiguous, origin)
                    .map_err(err)?;
                // the ledger must name the group's identity, and the
                // row must be the scope the binary itself carries
                // (refuse, never guess — a mismatch is a corrupt or
                // doctored bundle)
                let Some(own) = rut_core::link::own_scope(&program) else {
                    return Err(err(format!(
                        "{prefix}/{}: the program carries no scope blocks",
                        name
                    )));
                };
                match scopes.iter().find(|(_, s)| s == &key) {
                    Some(&(row, _)) if row == own => {}
                    Some(&(row, _)) => {
                        return Err(err(format!(
                            "`{key}`'s ledger row says scope {row}, but its binary carries {own}"
                        )));
                    }
                    None => {
                        return Err(err(format!(
                            "the scope ledger does not name `{key}` — the bundle is incomplete"
                        )));
                    }
                }
                if crate::pack::has_generic_bodies(&program)
                    && !crate::pack::generic_surface_served(&program)
                {
                    return Err(err(format!(
                        "`{key}` owns an open generic surface but its binary serves none of it \
                         — no template bodies, no closed-union ledger rows — corrupt or \
                         doctored, re-pack the directory"
                    )));
                }
                Mounted {
                    spec: key.clone(),
                    body: MountedBody::Compiled(program),
                    entry: dm.entry.clone(),
                    mods: rows_mods(entries, &format!("{prefix}/")).map_err(err)?,
                    manifest: dm.clone(),
                    // the first-mount edge: the archive root pulled its groups
                    mounted_by: Some(root_spec.clone()),
                    ..Default::default()
                }
            }
            crate::bundle::GroupKind::Source => {
                let p = bundle_entry_pkg(entries, &format!("{prefix}/"), &dm)
                    .map_err(|e| RunError::law(format!("{origin}: {e}")))?;
                // the first-mount edge: the archive root pulled its
                // groups (the `named` door re-keys, the struct-update
                // stamps the edge — one expression, no mutation)
                Mounted {
                    mounted_by: Some(root_spec.clone()),
                    ..p.named(&key)
                }
            }
        };
        pkgs.insert(key.clone(), pkg);
        prefixes.insert(key.clone(), format!("{prefix}/"));
    }
    // every declared dep must be satisfied by a group — by the dep's
    // BARE name: a group mounts under its identity, and the manifest's
    // deps keys stay bare (source-facing grammar)
    for spec in manifest.deps.keys() {
        if !pkgs
            .keys()
            .any(|k| crate::bundle::mount_name(k) == spec.as_str())
        {
            return Err(err(format!(
                "the bundle is missing its `{spec}` dependency group"
            )));
        }
    }
    Ok(Walk {
        pkgs: pkgs.into_values().collect(),
        root: root_spec,
    })
}
