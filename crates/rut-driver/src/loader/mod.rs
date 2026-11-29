//! The driver's pure walk remainder: the pin arithmetic
//! ([`sha256_hex`]). The decoded-archive mount assembly (the decode
//! engine behind [`crate::Bundle::parse`]) lives in
//! `bundle/container` (the Phase 3 fold); the identity/wire-row
//! staging lives in `pack/staging` (the walk's home); the directory
//! walk itself is `pack/walk` (the packer's discovery engine). Every
//! read here is an in-memory entry.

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
