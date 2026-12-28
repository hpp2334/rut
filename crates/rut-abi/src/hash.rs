//! Dependency-free deterministic hash helpers (FNV-1a 64).
//!
//! Every cross-boundary hash (RowHash, HostBindingId, descriptor/packet
//! integrity helpers) uses these one functions; no platform hasher leaks
//! into the ABI.

pub const FNV_OFFSET_BASIS: u64 = 0xcbf29ce484222325;
pub const FNV_PRIME: u64 = 0x100000001b3;

#[inline]
pub const fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut h = FNV_OFFSET_BASIS;
    let mut i = 0;
    while i < bytes.len() {
        h ^= bytes[i] as u64;
        h = h.wrapping_mul(FNV_PRIME);
        i += 1;
    }
    h
}

#[inline]
pub const fn fnv1a64_extend(hash: u64, bytes: &[u8]) -> u64 {
    let mut h = hash;
    let mut i = 0;
    while i < bytes.len() {
        h ^= bytes[i] as u64;
        h = h.wrapping_mul(FNV_PRIME);
        i += 1;
    }
    h
}

#[inline]
pub const fn fnv1a64_str(hash: u64, text: &str) -> u64 {
    fnv1a64_extend(hash, text.as_bytes())
}

#[inline]
pub const fn fnv1a64_u32(hash: u64, v: u32) -> u64 {
    fnv1a64_extend(hash, &v.to_le_bytes())
}

#[inline]
pub const fn fnv1a64_u64(hash: u64, v: u64) -> u64 {
    fnv1a64_extend(hash, &v.to_le_bytes())
}

/// Length-prefixed string feed (prevents concatenation ambiguities).
#[inline]
pub const fn hash_str(hash: u64, text: &str) -> u64 {
    let h = fnv1a64_u32(hash, text.len() as u32);
    fnv1a64_str(h, text)
}

#[inline]
pub const fn hash_bytes(hash: u64, bytes: &[u8]) -> u64 {
    let h = fnv1a64_u32(hash, bytes.len() as u32);
    fnv1a64_extend(h, bytes)
}

/// Final mixing step for combining two 64-bit hashes.
#[inline]
pub const fn mix_pair(a: u64, b: u64) -> u64 {
    let h = fnv1a64_u64(FNV_OFFSET_BASIS ^ a, b);
    h ^ (h >> 32)
}
