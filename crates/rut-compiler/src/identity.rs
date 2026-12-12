//! Content identity — the `deps/<name>@<fp16>/` law, the STRING half.
//! A package's identity is `name@<16 hex>` where fp16 is the first 16
//! hex chars of sha256 over its source tree; `@` is not in the spec
//! alphabet, so an identity can never collide with a bare package
//! name. Two identities of one name mount side by side —
//! first-mount-wins becomes per-identity exact dedup.
//!
//! This module is the pure string half of that law: the identity
//! shape, the mount-key law, the bare-name projection. It lives in the
//! compiler because the mount table's resolve laws
//! ([`crate::session::Session`]) enforce it on every mount. The
//! HASHING half — `fp16_of_tree` over a tree's bytes — needs sha256
//! and stays in rut-driver's `bundle::identity` (same law, one
//! grammar, two crates: strings here, bytes there).
//!
//! The readers enforce the shape: source-zip dep dir names
//! (`deps/<identity>/`) and the mount table's keys (a mount key is a
//! bare name OR an identity). The packer computes the fingerprint from
//! the staged tree it is about to emit.

use crate::manifest::valid_spec;

/// The `deps/` directory groups ride under — ONE level, every group.
pub const DEPS_DIR: &str = "deps";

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
