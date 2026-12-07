//! Content identity — the `deps/<name>@<fp16>/` law. A package's
//! identity is `name@<16 hex>` where fp16 is the first 16 hex chars of
//! sha256 over its own source tree in fixed order: `rut.jsonc` bytes
//! first, then every `.rut` file under the tree's `src/` shell, each
//! length-framed (path, then bytes — the framing kills boundary
//! ambiguity), sorted by path. Same source ⇒ same identity (the
//! determinism law); `@` is not in the spec alphabet, so an identity
//! can never collide with a bare package name. Two identities of one
//! name mount side by side — first-mount-wins becomes per-identity
//! exact dedup.
//!
//! There is ONE fingerprint flavor: the source tree. A dep rides as its
//! source, so the identity hashes what rides — the manifest is the
//! REWRITTEN one when the caller stages a publication.
//!
//! The readers enforce the shape: source-zip dep dir names
//! (`deps/<identity>/`) and the mount table's keys (a mount key is a
//! bare name OR an identity). The packer computes the fingerprint from
//! the staged tree it is about to emit.

use crate::bundle::manifest::valid_spec;

/// The `deps/` directory groups ride under — ONE level, every group.
pub const DEPS_DIR: &str = "deps";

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

/// The fingerprint over a TREE package's source set — the source-zip
/// flavor's identity input: `rut.jsonc` bytes first, then every `.rut`
/// file under the tree's `src/` shell, each length-framed (path, then
/// bytes — the framing kills boundary ambiguity), the sort the paths'
/// own. Same width and shape as an identity (`name@<16 hex>`), through
/// the same `identity`/`parse_identity` machinery. The manifest is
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
