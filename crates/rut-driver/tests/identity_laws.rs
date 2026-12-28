//! The identity laws — moved from `src/bundle/identity.rs`'s
//! `#[cfg(test)]` module and the tree-flavor sweep: the fingerprint over
//! the empty set, the fixed (sorted-path, length-framed) input order —
//! input order never moves the hash — the every-carried-file-enters law,
//! and the `<name>@<16 hex>` identity shape law plus the typed `Spec`
//! doors. The wire flavor (`fp16_of`) died with the compiled lane; the
//! tree flavor is the one fingerprint.

use rut_driver::bundle::{fp16_of_tree, parse_identity, valid_pkg_name, Spec};

#[test]
fn empty_set_is_the_empty_hash() {
    // a pkg with no rode files (an engine mount's ledger row)
    // fingerprints the empty byte string — deterministic
    assert_eq!(fp16_of_tree(&[]), "e3b0c44298fc1c14");
}

#[test]
fn fixed_order_and_every_file_enters() {
    let entries = vec![
        ("index.rut".to_string(), b"body".to_vec()),
        ("rut.jsonc".to_string(), b"manifest".to_vec()),
    ];
    let a = fp16_of_tree(&entries);
    // reordering the INPUT list must not move the hash — the order is
    // the sorted path order, never the archive's
    let entries2 = vec![
        ("rut.jsonc".to_string(), b"manifest".to_vec()),
        ("index.rut".to_string(), b"body".to_vec()),
    ];
    assert_eq!(a, fp16_of_tree(&entries2));
    // a changed byte changes the hash
    let changed = vec![
        ("index.rut".to_string(), b"body2".to_vec()),
        ("rut.jsonc".to_string(), b"manifest".to_vec()),
    ];
    assert_ne!(a, fp16_of_tree(&changed));
    // the tree flavor hashes exactly the carried files: a foreign entry
    // is part of the tree and moves the hash
    let noisy = vec![
        ("rut.jsonc".to_string(), b"manifest".to_vec()),
        ("index.rut".to_string(), b"body".to_vec()),
        ("extra.rut".to_string(), b"noise".to_vec()),
    ];
    assert_ne!(a, fp16_of_tree(&noisy));
    // the framing kills boundary ambiguity: the same concatenated bytes
    // under different path splits are different trees
    let one = vec![("ab".to_string(), b"c".to_vec())];
    let two = vec![
        ("a".to_string(), b"b".to_vec()),
        ("".to_string(), b"c".to_vec()),
    ];
    assert_ne!(fp16_of_tree(&one), fp16_of_tree(&two));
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
    assert!(!valid_pkg_name("util@0123456789abcdef"));
    // the typed key doors: parse round-trips the identity text, a bare
    // name is not a key, and `of` validates the name
    let key = Spec::parse("util@0123456789abcdef").expect("a mount key");
    assert_eq!(key.pkg(), "util");
    assert_eq!(key.to_string(), "util@0123456789abcdef");
    assert_eq!(
        Spec::of("util", 0x0123456789abcdef).expect("a package name"),
        key
    );
    assert!(Spec::parse("util").is_err());
    assert!(Spec::parse("ut-il@0123456789abcdef").is_err());
    assert!(Spec::parse("util@0123456789ABCDEF").is_err());
    assert!(Spec::of("ut-il", 1).is_err());
    assert!(Spec::of("util", 0).is_ok());
}

#[test]
fn provider_artifact_path_and_bytes_enter_the_package_fingerprint() {
    use rut_driver::bundle::pkg_fp_with_providers;
    let manifest = br#"{"name":"pkg"}"#;
    let src = [(
        "src/index.rut".to_string(),
        b"export host function f();\n".to_vec(),
    )];
    let base = pkg_fp_with_providers(manifest, &src, &[]);
    let with_one = pkg_fp_with_providers(
        manifest,
        &src,
        &[("host/web-wasm/p.web.wasm".to_string(), b"one".to_vec())],
    );
    assert_ne!(
        with_one, base,
        "a declared provider artifact enters the hash"
    );
    let other_bytes = pkg_fp_with_providers(
        manifest,
        &src,
        &[("host/web-wasm/p.web.wasm".to_string(), b"two".to_vec())],
    );
    assert_ne!(other_bytes, with_one, "provider bytes enter the hash");
    let other_path = pkg_fp_with_providers(
        manifest,
        &src,
        &[("host/web-wasm/q.web.wasm".to_string(), b"one".to_vec())],
    );
    assert_ne!(other_path, with_one, "provider path enters the hash");
    let reordered = pkg_fp_with_providers(
        manifest,
        &src,
        &[
            (
                "host/native/x86_64-unknown-linux-gnu/a.so".to_string(),
                b"a".to_vec(),
            ),
            ("host/web-wasm/p.web.wasm".to_string(), b"one".to_vec()),
        ],
    );
    let reordered_other = pkg_fp_with_providers(
        manifest,
        &src,
        &[
            ("host/web-wasm/p.web.wasm".to_string(), b"one".to_vec()),
            (
                "host/native/x86_64-unknown-linux-gnu/a.so".to_string(),
                b"a".to_vec(),
            ),
        ],
    );
    assert_eq!(reordered, reordered_other, "provider order is normalized");
}
