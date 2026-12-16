//! The map hash checksum constants, pinned bit-for-bit through the
//! public map vocabulary. The map's observable laws live at the public
//! language door in `crates/rut-driver/tests/map.rs`.

use rut_vm::heap::map::{hash_bytes, hash_payload, KeyVal};

#[test]
fn hash_pins_match_the_ported_constants() {
    // The checksum law, pinned bit-for-bit (the retired nmap/src
    // mapset literals): a one-word drift breaks the bench gate.
    assert_eq!(hash_payload(&KeyVal::Bits(0)), 12638153115695167455);
    assert_eq!(hash_payload(&KeyVal::Bits(1)), 12638152016183539244);
    assert_eq!(hash_payload(&KeyVal::Bits(11)), 12638163011299821354);
    assert_eq!(hash_payload(&KeyVal::Bits(255)), 12638352127299873646);
    assert_eq!(hash_payload(&KeyVal::Bits(u64::MAX)), 5808589858502755950);
    assert_eq!(
        hash_payload(&KeyVal::Str("alpha".into())),
        9999721509958787115
    );
    assert_eq!(
        hash_payload(&KeyVal::Str("beta".into())),
        8513880941419438247
    );
    assert_eq!(
        hash_payload(&KeyVal::Bytes(vec![1, 2, 3])),
        15035938162879559083
    );
    assert_eq!(hash_bytes(b"alpha"), 9999721509958787115);
}

#[test]
fn mix64_and_fnv_parity() {
    // the integer lane IS the mix64 spelling (offset ^ bits) * prime
    fn mix64(bits: u64) -> u64 {
        (14695981039346656037u64 ^ bits).wrapping_mul(1099511628211u64)
    }
    for bits in [0u64, 1, 255, u64::MAX] {
        assert_eq!(hash_payload(&KeyVal::Bits(bits)), mix64(bits));
    }
    // FNV-1a 64 over the octets = the str/bytes payload word
    assert_eq!(hash_bytes(b"rut"), hash_payload(&KeyVal::Str("rut".into())));
    assert_eq!(
        hash_bytes(&[0, 255, 7]),
        hash_payload(&KeyVal::Bytes(vec![0, 255, 7]))
    );
    assert_eq!(
        hash_payload(&KeyVal::Bits(0)),
        hash_payload(&KeyVal::Bits(0))
    );
    assert_ne!(
        hash_payload(&KeyVal::Bits(0)),
        hash_payload(&KeyVal::Bits(1))
    );
}
