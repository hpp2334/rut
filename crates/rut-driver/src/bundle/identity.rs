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

/// The `deps/` directory groups ride under — ONE level, every group.
pub use rut_compiler::DEPS_DIR;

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
///
/// The identity STRINGS (`identity`, `parse_identity`, `is_identity`,
/// `valid_mount_key`, `mount_name`) are one home lower — the pure
/// compiler's root identity functions (`rut_compiler::{identity,
/// parse_identity, is_identity, valid_mount_key, mount_name}`, the
/// mount table's resolve laws enforce them there); this module keeps
/// only the hashing half, and re-exports the strings so the crate's
/// `bundle::identity::…` spellings hold.
pub fn fp16_of_tree(files: &[(String, Vec<u8>)]) -> String {
    tree_fp(
        files
            .iter()
            .map(|(rel, bytes)| (rel.as_str(), bytes.as_slice())),
    )
}

/// The fingerprint's arithmetic over BORROWED rows — the one body
/// [`fp16_of_tree`] delegates to. The lanes that hash a text they only
/// READ (a staged pkg's identity check against the embedded tree)
/// never copy it into `Vec<u8>` rows just to hash.
pub(crate) fn tree_fp<P: AsRef<str>, B: AsRef<[u8]>>(
    files: impl IntoIterator<Item = (P, B)>,
) -> String {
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
    let mut s = String::with_capacity(16);
    for b in out.iter().take(8) {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

pub use rut_compiler::{identity, is_identity, mount_name, parse_identity, valid_mount_key};
