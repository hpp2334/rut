//! Content identity — the `deps/<name>@<fp16>/` law. A
//! package's identity is `name@<16 hex>` where fp16 is the first 16
//! hex chars of sha256 over its own rode source set in fixed order
//! (`rut.jsonc` + `mod.rut` + `mod.d.rut` + `rut.mods`, raw bytes,
//! absent files skipped). Same source ⇒ same identity (the
//! determinism law); `@` is not in the spec alphabet, so an identity
//! can never collide with a bare package name. Two identities of one
//! name mount side by side — first-mount-wins becomes per-identity
//! exact dedup.
//!
//! Three readers enforce the shape: bundle group dir names
//! (`deps/<identity>/`), scope-ledger rows, and the mount table's
//! keys (a mount key is a bare name OR an identity). The packer
//! computes the fingerprint from the staged entries it is about to
//! emit; the read side recomputes it and REFUSES a mismatch (a
//! doctored dirname) at its two gates — the bundle reader's group
//! check (the layout walk's fingerprint-over-content law) and the
//! session mount's staging check (the archive's dep groups,
//! flavor-matched to the packer's staging).

use crate::bundle::manifest::valid_spec;

/// The rode source set's fixed order — the fingerprint's input, by
/// exact entry name under the group's prefix. Absent files skip.
pub const RIDE_FILES: [&str; 4] = ["rut.jsonc", "mod.rut", "mod.d.rut", "rut.mods"];

/// The `deps/` directory groups ride under — ONE level, every group.
pub const DEPS_DIR: &str = "deps";

/// sha256 over `parts`, concatenated in order; the first 16 hex chars,
/// lowercase.
fn fp16_of_parts(parts: [&[u8]; 4]) -> String {
    use sha2::{Digest, Sha256};
    let mut digest = Sha256::new();
    for p in parts {
        digest.update(p);
    }
    let out = digest.finalize();
    let mut s = String::with_capacity(16);
    for b in out.iter().take(8) {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

/// The hex sha256 of `bytes` — the pin law's arithmetic, the crate's
/// one hasher (`pub(crate)`: only the crate composes it). The public
/// face is [`EntryMeta::of`](crate::EntryMeta::of) and its reads — a
/// depot consumer never hashes.
pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(digest.len() * 2);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

/// The fingerprint over an archive's entries at `prefix` — the four
/// canonical names under it, raw bytes, fixed order, absent skipped.
/// The reader's half of the identity law (and the packer's, over the
/// staged rels at prefix `""`).
pub fn fp16_of(entries: &[(String, Vec<u8>)], prefix: &str) -> String {
    let pick = |name: &str| -> &[u8] {
        let key = format!("{prefix}{name}");
        entries
            .iter()
            .find(|(n, _)| *n == key)
            .map(|(_, b)| b.as_slice())
            .unwrap_or(b"")
    };
    let [a, b, c, d] = RIDE_FILES;
    fp16_of_parts([pick(a), pick(b), pick(c), pick(d)])
}

/// The fingerprint over a TREE package's source set — the source-zip
/// flavor's identity input: `rut.jsonc` bytes first, then every `.rut`
/// file under the tree's `src/` shell, each length-framed (path, then
/// bytes — the framing kills boundary ambiguity), the sort the paths'
/// own. Same width and shape as the wire flavor (`name@<16 hex>`), the
/// same `identity`/`parse_identity` machinery — only the input set
/// differs, so the two flavors never cross-compare. The manifest is
/// the REWRITTEN one when the caller stages a publication (the fp
/// fingerprints what rides).
pub fn fp16_of_tree(files: &[(String, Vec<u8>)]) -> String {
    use sha2::{Digest, Sha256};
    let mut sorted: Vec<&(String, Vec<u8>)> = files.iter().collect();
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    let mut digest = Sha256::new();
    for (rel, bytes) in sorted {
        digest.update((rel.len() as u64).to_le_bytes());
        digest.update(rel.as_bytes());
        digest.update((bytes.len() as u64).to_le_bytes());
        digest.update(bytes);
    }
    let out = digest.finalize();
    let mut s = String::with_capacity(16);
    for b in out.iter().take(8) {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

/// The identity string: `name@fp16`.
pub fn identity(name: &str, fp16: &str) -> String {
    format!("{name}@{fp16}")
}

/// The identity-shape law: `<name>@<16 lowercase hex>` with `name` a
/// bare package name — answers the two halves. `valid_spec` alone no
/// longer suffices for anything that may carry an identity.
pub fn parse_identity(s: &str) -> Option<(&str, &str)> {
    let (name, fp) = s.split_once('@')?;
    if !valid_spec(name) || fp.len() != 16 || !fp.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    if fp.bytes().any(|b| b.is_ascii_uppercase()) {
        return None;
    }
    Some((name, fp))
}

/// Is `s` identity-shaped?
pub fn is_identity(s: &str) -> bool {
    parse_identity(s).is_some()
}

/// A mount table key: a bare package name or a content identity.
pub fn valid_mount_key(s: &str) -> bool {
    valid_spec(s) || is_identity(s)
}

/// The bare name a mount key spells — the name-part of an identity,
/// else the key itself (diagnostics, host-row registration scopes,
/// name-vs-key gates all spell the bare name).
pub fn mount_name(key: &str) -> &str {
    parse_identity(key).map(|(n, _)| n).unwrap_or(key)
}
