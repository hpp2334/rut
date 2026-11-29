//! The `.rutbundle` container — a deterministic zip archive
//! carrying a module's `rut.jsonc` and its rut sources (the packaging
//! reference lives at `docs/src/reference/bundles.md`). The archive
//! mechanics live in `super::zip` (the community `zip` crate behind
//! a thin layer); this module is the format's POLICY: which entries
//! may ride, which methods the format accepts, and where the zip64
//! refusal sits — the crate reads zip64 transparently, the bundle
//! lane refuses it.
//!
//! **Write** is deterministic: fixed entry order as given, STORE
//! entries, the 1980-01-01 (DOS epoch) timestamp, no extra fields,
//! no zip64 — same input ⇒ byte-identical output, so bundles are
//! content-cacheable. The subset acceptance rules (what a bundle
//! reader owes: the zip essentials, nothing richer) are the other
//! half of the contract.
//!
//! **Read** accepts what we write plus the zip essentials: the central
//! directory is the index, each entry's CRC-32 is verified, and anything
//! outside the subset (compression, zip64, overlapping entries) is a
//! load error naming the problem — a bad bundle never reaches the
//! compiler.

use super::zip::{self, ZipLayerError};
use thiserror::Error;

/// A malformed or unsupported bundle — a load error, never a runtime trap.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("{0}")]
pub struct BundleError(pub String);

/// CRC-32 (IEEE 802.3), the zip entry checksum — table-driven.
pub fn crc32(data: &[u8]) -> u32 {
    let mut table = [0u32; 256];
    for (i, t) in table.iter_mut().enumerate() {
        let mut c = i as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
        *t = c;
    }
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc = table[((crc ^ b as u32) & 0xFF) as usize] ^ (crc >> 8);
    }
    crc ^ 0xFFFF_FFFF
}

/// Pack `(name, bytes)` entries into a `.rutbundle`. Names must be
/// ASCII-ish short paths (`rut.jsonc`, `plugin.rut`) — v1 has no
/// directories inside the archive.
pub fn write_bundle(entries: &[(String, Vec<u8>)]) -> Result<Vec<u8>, BundleError> {
    for (name, _) in entries {
        if name.is_empty() || name.len() > 0xFFFF || name.starts_with('/') || name.contains('\\') {
            return Err(BundleError(format!("bad bundle entry name `{name}`")));
        }
    }
    zip::write_archive(entries).map_err(policy)
}

/// Unpack a `.rutbundle`: all entries in archive order, each CRC-verified.
/// Unknown extra entries are returned too — the loader picks what it
/// knows (forward compatibility).
pub fn parse_bundle(data: &[u8]) -> Result<Vec<(String, Vec<u8>)>, BundleError> {
    // the zip64 gate is OURS — the sentinel scan over the end-of-
    // central-directory record: the crate reads zip64 archives
    // transparently, v1 refuses them
    let mut eocd = None;
    let min = 22usize;
    if data.len() >= min {
        let start = data.len().saturating_sub(min + 0xFFFF);
        for i in (start..=data.len() - min).rev() {
            if data[i..i + 4] == [0x50, 0x4b, 0x05, 0x06] {
                eocd = Some(i);
                break;
            }
        }
    }
    let Some(eocd) = eocd else {
        return Err(BundleError(
            "not a zip archive (no end-of-central-directory)".into(),
        ));
    };
    let n = get16(data, eocd + 10).unwrap_or(0) as usize;
    let cd_size = get32(data, eocd + 12).unwrap_or(0);
    let cd_offset = get32(data, eocd + 16).unwrap_or(0);
    if n == 0xFFFF || cd_size == u32::MAX || cd_offset == u32::MAX {
        return Err(BundleError("zip64 bundles are not supported".into()));
    }
    // the STORE-only law is POLICY here, not codec absence: the crate
    // may carry the deflate codec (the source-zip reader needs it for
    // user-made zips), so the bundle lane checks the method itself —
    // BEFORE any payload decodes, so a refused method names its entry
    // instead of masquerading as corruption
    for (name, method) in zip::entry_methods(data).map_err(policy)? {
        if method != 0 {
            return Err(BundleError(format!(
                "bundle entry `{name}` uses compression method {method} — bundles are STORE-only"
            )));
        }
    }
    let entries = zip::read_archive(data).map_err(policy)?;
    Ok(entries.into_iter().map(|e| (e.name, e.bytes)).collect())
}

/// The mechanical layer's failures become the format's diagnostics.
fn policy(e: ZipLayerError) -> BundleError {
    match e {
        ZipLayerError::NotAZip => {
            BundleError("not a zip archive (no end-of-central-directory)".into())
        }
        ZipLayerError::Checksum { name } => BundleError(format!(
            "corrupt bundle: entry `{name}` fails its CRC-32 check"
        )),
        ZipLayerError::UnsupportedMethod { name, method } => BundleError(format!(
            "bundle entry `{name}` uses compression method {method} — bundles are STORE-only"
        )),
        ZipLayerError::Corrupt(what) => BundleError(format!("corrupt bundle: {what}")),
    }
}

fn get16(d: &[u8], at: usize) -> Option<u16> {
    d.get(at..at + 2).map(|b| u16::from_le_bytes([b[0], b[1]]))
}
fn get32(d: &[u8], at: usize) -> Option<u32> {
    d.get(at..at + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

// ── the decode engine behind [`crate::Bundle::parse`] ────────────────
// (← loader/decoded, Phase 3: entries + layout — already CRC-verified
// and decode-verified at parse — mount as the program's pkgs: the
// scope-ledger namespacing, the identity rebind, the group mounts.
// No filesystem, no network: the same contract a url dep rides. This
// is the per-offer half; the decode half ran once at parse.)

use rut_core::id::ScopeId;

use crate::pack::staging::{
    bundle_entry_pkg, identity_rebind_map, rebind_identity_owners, resolve_ledger_row, rows_mods,
};
use crate::run::Walk;

pub(crate) fn walk_decoded(
    entries: &[(String, Vec<u8>)],
    layout: super::read::Layout,
) -> Result<Walk, crate::run::RunError> {
    let origin = "bundle";
    let err = |msg: String| crate::run::RunError::law(format!("{origin}: {msg}"));
    let mut pkgs: std::collections::BTreeMap<String, crate::session::Mounted> =
        std::collections::BTreeMap::new();
    let (manifest, root, scopes, groups) = match layout {
        super::read::Layout::Compiled {
            manifest,
            root,
            scopes,
            groups,
        } => (manifest, root, scopes, groups),
        super::read::Layout::Decl { manifest, .. } => {
            // the decl root: a host pkg — the surface mounts as the
            // pkg's host rows through `bundle_entry_pkg` (the lane a
            // host group rides inside a bundle). Single-package: no
            // groups, no ledger, no closure — a LEAF, done.
            let root_spec = manifest
                .name
                .clone()
                .ok_or_else(|| err("rut.jsonc has no `name`".into()))?;
            let pkg = bundle_entry_pkg(entries, "", &manifest)
                .map_err(|e| crate::run::RunError::law(format!("{origin}: {e}")))?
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
        .filter_map(|(p, _)| {
            p.strip_prefix(&format!("{}/", crate::bundle::DEPS_DIR))
                .map(str::to_string)
        })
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
    let recorded: std::collections::BTreeMap<ScopeId, String> = std::collections::BTreeMap::new();
    let remap = namescope_ledger(&recorded, &scopes).map_err(err)?;
    let scopes: Vec<(ScopeId, String)> = scopes
        .into_iter()
        .map(|(s, spec)| {
            let key = resolve_ledger_row(entries, &root_spec, &root_fp, &spec);
            (remap(s), key)
        })
        .collect();
    let mut root = rut_core::link::rebase(root, &remap);
    // the identity rebind, root flavor: the root's mirrors name their
    // pack-time owners bare — rebind to the identities (the root's own
    // module name stays bare: that IS its mount key)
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
        crate::session::Mounted {
            spec: root_spec.clone(),
            body: crate::session::MountedBody::Compiled(root),
            entry: manifest.entry.clone(),
            mods,
            bundle_scopes: scopes.clone(),
            manifest: manifest.clone(),
            ..Default::default()
        },
    );
    // the archive's group prefixes (root "" first) — the identity map
    // for the rows' stamping below
    let mut prefixes: std::collections::BTreeMap<String, String> =
        std::collections::BTreeMap::new();
    prefixes.insert(root_spec.clone(), String::new());
    for (prefix, kind) in &groups {
        let dep_toml = crate::bundle::read_entry(entries, &format!("{prefix}/rut.jsonc"))
            .map_err(|e| crate::run::RunError::law(format!("{origin}: {e}")))?;
        // the group manifest parses on the ONE grammar (a repacked
        // archive's group manifests carry at most the wire pair —
        // legal-optional)
        let dm = crate::bundle::parse_manifest(&dep_toml)
            .map_err(|e| crate::run::RunError::law(format!("{origin}: {prefix}/rut.jsonc: {e}")))?;
        let name = dm
            .name
            .clone()
            .ok_or_else(|| err(format!("{prefix}/rut.jsonc has no `name`")))?;
        // the mount key IS the content identity — the reader validated
        // the dirname's shape, name-vs-manifest, and fingerprint-over-
        // content, so two identities of one name mount side by side
        // and the same identity mounts once (exact dedup)
        let key = prefix
            .strip_prefix(&format!("{}/", crate::bundle::DEPS_DIR))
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
                crate::session::Mounted {
                    spec: key.clone(),
                    body: crate::session::MountedBody::Compiled(program),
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
                    .map_err(|e| crate::run::RunError::law(format!("{origin}: {e}")))?;
                // the first-mount edge: the archive root pulled its
                // groups (the `named` door re-keys, the struct-update
                // stamps the edge — one expression, no mutation)
                crate::session::Mounted {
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

/// Namespace one archive's scope ledger into `recorded`'s numbering and
/// answer the map that rebases the archive's programs with it — the
/// CDN law: per-package bundles are packed INDEPENDENTLY, so their
/// pack-time numberings argue; each archive's rows shift above
/// everything already recorded (boot passes through) and its binaries
/// rebase BEFORE mounting, so every id resolves through its OWN
/// archive's rows. Fails only when the numbering space itself is
/// exhausted (4096 scopes; boot owns 0).
fn namescope_ledger(
    recorded: &std::collections::BTreeMap<ScopeId, String>,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_determinism() {
        let entries = vec![
            ("rut.jsonc".to_string(), b"name = \"app:x\"\n".to_vec()),
            (
                "x.rut".to_string(),
                b"fn main() -> i32 { return 7; }\n".to_vec(),
            ),
        ];
        let a = write_bundle(&entries).unwrap();
        let b = write_bundle(&entries).unwrap();
        assert_eq!(a, b, "same input => byte-identical bundle");
        let parsed = parse_bundle(&a).unwrap();
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].0, "rut.jsonc");
        assert_eq!(parsed[1].1, entries[1].1);
    }

    #[test]
    fn crc_corruption_is_caught() {
        let mut bytes = write_bundle(&[("x.rut".to_string(), b"hello".to_vec())]).unwrap();
        // flip a byte inside the stored payload: the local header is
        // 30 bytes + the entry name, the payload follows
        let at = bytes
            .windows(5)
            .position(|w| w == b"x.rut")
            .expect("the local header's name is present")
            + 5;
        assert_ne!(bytes[at], bytes[at] ^ 0x01);
        bytes[at] ^= 0x01;
        let err = parse_bundle(&bytes).unwrap_err();
        assert!(err.0.contains("CRC"), "{err}");
    }

    #[test]
    fn not_a_zip_and_deflate_refused() {
        assert!(parse_bundle(b"definitely not a zip").is_err());
        // a real deflate entry: method 8 in the central directory must refuse
        let mut bytes = write_bundle(&[("x.rut".to_string(), b"hi".to_vec())]).unwrap();
        // central dir: find the CDH signature and patch its method field
        let cd = bytes
            .windows(4)
            .position(|w| w == [0x50, 0x4b, 0x01, 0x02])
            .expect("cdh present");
        bytes[cd + 10] = 8;
        let err = parse_bundle(&bytes).unwrap_err();
        assert!(err.0.contains("STORE"), "{err}");
    }

    #[test]
    fn zip64_sentinels_are_refused() {
        // a bundle whose EOCD carries the zip64 sentinel fields is
        // refused even though the zip crate would read it fine
        let mut bytes = write_bundle(&[("x.rut".to_string(), b"hi".to_vec())]).unwrap();
        let eocd = bytes
            .windows(4)
            .rposition(|w| w == [0x50, 0x4b, 0x05, 0x06])
            .expect("eocd present");
        let cd_offset_at = eocd + 16;
        bytes[cd_offset_at..cd_offset_at + 4].copy_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
        let err = parse_bundle(&bytes).unwrap_err();
        assert_eq!(err.0, "zip64 bundles are not supported");
    }

    #[test]
    fn golden_bytes_the_writer_is_stable() {
        // the determinism contract, pinned at the byte level: any
        // upgrade that shifts the writer's output fails here loudly.
        // (The one-time shift off the hand-rolled writer was accepted;
        // stability starts at that hash.)
        //
        // WIRE 13 RE-PIN (the plan's ONE deliberate bump — the inline
        // `mod` form drops, host trees ride the rows envelope): the
        // fixture's `format_version` moved 12 -> 13 with the wire,
        // which moves the manifest bytes, which moves the archive
        // bytes. The shift is INTENDED: the failure message this test
        // refused with was
        // "the .rutbundle byte layout moved — is the shift intended?
        //  re-pin consciously: <hash>" — and the hash below is the
        // conscious re-pin of exactly that message.
        let entries = vec![
            (
                "rut.jsonc".to_string(),
                br#"{"format": "rutbundle", "format_version": 13, "name": "golden"}"#.to_vec(),
            ),
            (
                "golden.rut".to_string(),
                b"fn main() -> i32 { return 7; }\n".to_vec(),
            ),
        ];
        let bytes = write_bundle(&entries).unwrap();
        use sha2::{Digest, Sha256};
        let hex: String = Sha256::digest(&bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        assert_eq!(
            hex, "8b2137952a4c83a5f1ff4145ec12ecb31b881b0de3cc249dd611aa536b919726",
            "the .rutbundle byte layout moved — is the shift intended? re-pin consciously: {hex}"
        );
    }
}
