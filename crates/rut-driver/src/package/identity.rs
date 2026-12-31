//! Content identity — the `deps/<name>@<fp16>/` law. A package's
//! identity is `name@<16 hex>` where fp16 is the first 16 hex chars of
//! sha256 over its own source tree in fixed order: `rut.jsonc` bytes
//! first, then every file under the tree's `src/` shell, each
//! length-framed (path, then bytes — the framing kills boundary
//! ambiguity), sorted by path. Same source ⇒ same identity (the
//! determinism law); `@` is not in the spec alphabet, so an identity
//! can never collide with a bare package name. Two identities of one
//! name mount side by side — first-mount-wins becomes per-identity
//! exact dedup.
//!
//! There is ONE fingerprint flavor: the source tree. A dep rides as its
//! source, so the identity hashes what rides — the manifest is the
//! REWRITTEN one when the caller stages a publication. [`pkg_fp`] is the
//! riding set's one definition: `rut.jsonc` plus every file under `src/`.
//!
//! The readers enforce the shape: source-zip dep dir names
//! (`deps/<identity>/`) and the typed mount key (`Spec` — a name and
//! its fingerprint). The packer computes the fingerprint from the
//! staged tree it is about to emit.
//!
//! The identity STRINGS (`identity`, `parse_identity`, `is_identity`,
//! `DEPS_DIR`, `valid_pkg_name`, `BadSpec`, `parse_spec`) are the pure
//! string half owned here by the package model; the compiler keeps only
//! the minimal `Spec` key value.

use rut_compiler::Spec;

/// The `deps/` directory groups ride under — ONE level, every group.
pub const DEPS_DIR: &str = "deps";

/// A bare package name: `[a-zA-Z0-9_]+`, non-empty. The same charset
/// governs manifest `name` values and dep-table keys.
pub fn valid_pkg_name(spec: &str) -> bool {
    !spec.is_empty() && spec.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// The identity string: `name@fp16`.
pub fn identity(name: &str, fp16: &str) -> String {
    format!("{name}@{fp16}")
}

/// The identity-shape law: `<name>@<16 lowercase hex>` with `name` a
/// bare package name — answers the two halves. `valid_pkg_name` alone no
/// longer suffices for anything that may carry an identity.
pub fn parse_identity(s: &str) -> Option<(&str, &str)> {
    let (name, fp) = s.split_once('@')?;
    if !valid_pkg_name(name) || fp.len() != 16 || !fp.bytes().all(|b| b.is_ascii_hexdigit()) {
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

/// The identity-text door (`name@<16 hex>`) into the minimal package key:
/// a carried export row's owner, a directory's name.
pub fn parse_spec(text: &str) -> Result<Spec, BadSpec> {
    let bad = || {
        BadSpec(format!(
            "`{text}` is not a package key — expected `name@<16 hex>`"
        ))
    };
    let (name, fp) = parse_identity(text).ok_or_else(bad)?;
    let hash = u64::from_str_radix(fp, 16).map_err(|_| bad())?;
    Ok(Spec::new(name, hash))
}

/// A text that names no package and no key. ONE home for its sentences.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BadSpec(String);

impl BadSpec {
    /// "`{text}` is not a package name — expected `[a-zA-Z0-9_]+`" (a name door: builders, row keys).
    pub fn name(text: &str) -> BadSpec {
        BadSpec(format!(
            "`{text}` is not a package name — expected `[a-zA-Z0-9_]+`"
        ))
    }
}

impl std::fmt::Display for BadSpec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for BadSpec {}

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

/// A package's fingerprint — its RIDING SET through `tree_fp`:
/// `rut.jsonc` plus every file under `src/`. The one definition every
/// lane hashes (the mount key, the packer's publication identity, the
/// archive verifier).
pub fn pkg_fp(manifest: &[u8], src: &[(String, Vec<u8>)]) -> u64 {
    pkg_fp_with_providers(manifest, src, &[])
}

/// The package fingerprint over its FULL riding set: manifest bytes, every
/// `src/**` file, and every declared provider artifact path+bytes. Pure-rut
/// packages carry no provider files, so their hash is unchanged. A
/// declaration-only `kind: "rust"` provider row contributes through the
/// manifest bytes alone — it adds no provider file set.
pub fn pkg_fp_with_providers(
    manifest: &[u8],
    src: &[(String, Vec<u8>)],
    providers: &[(String, Vec<u8>)],
) -> u64 {
    tree_fp(
        std::iter::once(("rut.jsonc", manifest))
            .chain(
                src.iter()
                    .map(|(rel, bytes)| (rel.as_str(), bytes.as_slice())),
            )
            .chain(
                providers
                    .iter()
                    .map(|(rel, bytes)| (rel.as_str(), bytes.as_slice())),
            ),
    )
}

/// The fingerprint over a TREE package's source set — the source-zip
/// flavor's identity input: `rut.jsonc` bytes first, then every file
/// under the tree's `src/` shell, each length-framed (path, then
/// bytes — the framing kills boundary ambiguity), the sort the paths'
/// own. Same width and shape as an identity (`name@<16 hex>`), through
/// the same `identity`/`parse_identity` machinery. The manifest is
/// the REWRITTEN one when the caller stages a publication (the fp
/// fingerprints what rides).
///
/// The identity STRINGS live in this module beside the hashing half;
/// the crate root re-exports them.
pub fn fp16_of_tree(files: &[(String, Vec<u8>)]) -> String {
    format!(
        "{:016x}",
        tree_fp(
            files
                .iter()
                .map(|(rel, bytes)| (rel.as_str(), bytes.as_slice())),
        )
    )
}

/// The fingerprint's arithmetic over BORROWED rows — the one body
/// [`fp16_of_tree`] and [`pkg_fp`] delegate to. The lanes that hash a
/// text they only READ (a staged pkg's identity check against the
/// embedded tree) never copy it into `Vec<u8>` rows just to hash.
pub(crate) fn tree_fp<P: AsRef<str>, B: AsRef<[u8]>>(
    files: impl IntoIterator<Item = (P, B)>,
) -> u64 {
    use sha2::{Digest, Sha256};
    let mut sorted: Vec<(P, B)> = files.into_iter().collect();
    sorted.sort_by(|a, b| a.0.as_ref().cmp(b.0.as_ref()));
    let mut digest = Sha256::new();
    for (rel, bytes) in sorted {
        let (rel, bytes) = (rel.as_ref(), bytes.as_ref());
        digest.update((rel.len() as u64).to_le_bytes());
        digest.update(rel.as_bytes());
        digest.update((bytes.len() as u64).to_le_bytes());
        digest.update(bytes);
    }
    let out = digest.finalize();
    let mut first = [0u8; 8];
    first.copy_from_slice(&out[..8]);
    u64::from_be_bytes(first)
}
