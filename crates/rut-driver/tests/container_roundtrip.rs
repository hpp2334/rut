//! The `.rutbundle` container's round-trip laws — moved verbatim from
//! `src/bundle/container.rs`'s `#[cfg(test)]` module (Phase 5, the
//! movers): byte-determinism, the CRC gate, the STORE-only and zip64
//! refusals, and the golden byte pin on the writer.

use rut_driver::bundle::{parse_bundle, write_bundle};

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
