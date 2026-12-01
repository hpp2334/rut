//! The identity laws — moved verbatim from `src/bundle/identity.rs`'s
//! `#[cfg(test)]` module (Phase 5, the movers): the fingerprint over
//! the empty set, the fixed file-name order (input order never moves
//! the hash; a prefixed read picks the group's own files; a foreign
//! entry never enters), and the `<name>@<16 hex>` identity shape law.

use rut_driver::bundle::{fp16_of, mount_name, parse_identity, valid_mount_key, valid_spec};

#[test]
fn empty_set_is_the_empty_hash() {
    // a pkg with no rode files (an engine mount's ledger row)
    // fingerprints the empty byte string — deterministic
    assert_eq!(fp16_of(&[], ""), "e3b0c44298fc1c14");
}

#[test]
fn fixed_order_absent_skipped() {
    let entries = vec![
        ("mod.rut".to_string(), b"body".to_vec()),
        ("rut.jsonc".to_string(), b"manifest".to_vec()),
    ];
    let a = fp16_of(&entries, "");
    // reordering the INPUT list must not move the hash — the order
    // is the file-name law's, never the archive's
    let entries2 = vec![
        ("rut.jsonc".to_string(), b"manifest".to_vec()),
        ("mod.rut".to_string(), b"body".to_vec()),
    ];
    assert_eq!(a, fp16_of(&entries2, ""));
    // a prefixed read picks the group's own files
    let grouped = vec![
        ("deps/u@abc/rut.jsonc".to_string(), b"manifest".to_vec()),
        ("rut.jsonc".to_string(), b"OTHER".to_vec()),
    ];
    assert_ne!(a, fp16_of(&grouped, "deps/u@abc/"));
    // a foreign entry never enters the hash
    let noisy = vec![
        ("rut.jsonc".to_string(), b"manifest".to_vec()),
        ("mod.rut".to_string(), b"body".to_vec()),
        ("extra.rut".to_string(), b"noise".to_vec()),
    ];
    assert_eq!(a, fp16_of(&noisy, ""));
}

#[test]
fn identity_shape_law() {
    assert!(parse_identity("util@0123456789abcdef").is_some());
    assert!(parse_identity("util@e3b0c44298fc1c14").is_some());
    // 15 hex, 17 hex, uppercase, bad name, no @
    assert!(parse_identity("util@0123456789abcde").is_none());
    assert!(parse_identity("util@0123456789abcdef0").is_none());
    assert!(parse_identity("util@0123456789ABCDEF").is_none());
    assert!(parse_identity("ut-il@0123456789abcdef").is_none());
    assert!(parse_identity("util").is_none());
    // the separator cannot collide with a real name
    assert!(!valid_spec("util@0123456789abcdef"));
    assert!(valid_mount_key("util"));
    assert!(valid_mount_key("util@0123456789abcdef"));
    assert!(!valid_mount_key("ut-il"));
    assert_eq!(mount_name("util@0123456789abcdef"), "util");
    assert_eq!(mount_name("util"), "util");
}
