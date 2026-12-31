//! The identity laws — moved from `src/bundle/identity.rs`'s
//! `#[cfg(test)]` module and the tree-flavor sweep: the fingerprint over
//! the empty set, the fixed (sorted-path, length-framed) input order —
//! input order never moves the hash — the every-carried-file-enters law,
//! and the `<name>@<16 hex>` identity shape law plus the typed `Spec`
//! doors. The wire flavor (`fp16_of`) died with the compiled lane; the
//! tree flavor is the one fingerprint.

use rut_driver::{fp16_of_tree, parse_identity, parse_spec, valid_pkg_name, Spec};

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
    // the typed key doors: parse round-trips the identity text and a bare
    // name is not a key; name validation lives in `valid_pkg_name`
    let key = parse_spec("util@0123456789abcdef").expect("a mount key");
    assert_eq!(key.pkg(), "util");
    assert_eq!(key.to_string(), "util@0123456789abcdef");
    assert_eq!(Spec::new("util", 0x0123456789abcdef), key);
    assert!(parse_spec("util").is_err());
    assert!(parse_spec("ut-il@0123456789abcdef").is_err());
    assert!(parse_spec("util@0123456789ABCDEF").is_err());
    let err = parse_spec("util").expect_err("not a package key");
    assert_eq!(
        err.to_string(),
        "`util` is not a package key — expected `name@<16 hex>`"
    );
    for bad in [
        "",
        "ut-il",
        "flow@0f1e2d3c4b5a697",
        "flow@0f1e2d3c4b5a69781",
        "flow@0F1E2D3C4B5A6978",
        "ink:host",
    ] {
        let err = parse_spec(bad).expect_err("not a package key");
        assert_eq!(
            err.to_string(),
            format!("`{bad}` is not a package key — expected `name@<16 hex>`")
        );
    }
    for s in [
        "flow@0f1e2d3c4b5a6978",
        "x@0000000000000000",
        "x@ffffffffffffffff",
    ] {
        let parsed = parse_spec(s).expect("a valid package key");
        assert_eq!(parsed.to_string(), s);
    }
    assert!(!valid_pkg_name("ut-il"));
    assert_eq!(
        rut_driver::BadSpec::name("ut-il").to_string(),
        "`ut-il` is not a package name — expected `[a-zA-Z0-9_]+`"
    );
}

#[test]
fn provider_artifact_path_and_bytes_enter_the_package_fingerprint() {
    use rut_driver::pkg_fp_with_providers;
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

#[test]
fn rust_provider_declaration_enters_the_spec_by_manifest_bytes_only() {
    use rut_driver::{pkg_fp, pkg_fp_with_providers};
    let src = [(
        "src/index.rut".to_string(),
        b"export host function f() -> i32;\n".to_vec(),
    )];
    let plain = br#"{"name":"pkg"}"#;
    let rust = br#"{"name":"pkg","host":{"providers":[{"kind":"rust","abi":1}]}}"#;
    let other_rust_bytes = br#"{"name":"pkg", "host":{"providers":[{"kind":"rust","abi":1}]}}"#;
    let mixed = br#"{"name":"pkg","host":{"providers":[{"kind":"rust","abi":1},{"kind":"web-wasm","target":"wasm32-unknown-unknown","artifact":"host/web-wasm/p.web.wasm","abi":1}]}}"#;

    let plain_fp = pkg_fp(plain, &src);
    let rust_fp = pkg_fp_with_providers(rust, &src, &[]);
    assert_eq!(
        rust_fp,
        pkg_fp(rust, &src),
        "a rust declaration adds no provider file set to the fingerprint"
    );
    assert_ne!(
        plain_fp, rust_fp,
        "the manifest rust row bytes move the package Spec"
    );
    assert_ne!(
        rust_fp,
        pkg_fp_with_providers(other_rust_bytes, &src, &[]),
        "changing the rust declaration bytes moves the Spec"
    );
    assert_ne!(
        rust_fp,
        pkg_fp_with_providers(mixed, &src, &[]),
        "coexisting web-wasm rows change the fingerprint further"
    );
    // pure-rut packages keep the exact original identity formula
    assert_eq!(plain_fp, pkg_fp_with_providers(plain, &src, &[]));
}

#[test]
fn wasi_p3_provider_artifact_path_and_manifest_enter_the_spec() {
    use rut_driver::{parse_manifest, pkg_fp_with_providers, render_manifest};
    let manifest = r#"{"name":"pkg","host":{"providers":[{"kind":"wasi","target":"wasm32-wasip3","artifact":"host/wasi/wasm32-wasip3/p.wasi.wasm","abi":1,"imports":["wasi:cli"]}]}}"#;
    let parsed = parse_manifest(manifest).expect("wasi p3 manifest parses");
    assert_eq!(render_manifest(&parsed), manifest);
    let src = [(
        "src/index.rut".to_string(),
        b"export host function f();\n".to_vec(),
    )];
    let path = "host/wasi/wasm32-wasip3/p.wasi.wasm".to_string();
    let fp = pkg_fp_with_providers(
        manifest.as_bytes(),
        &src,
        &[(path.clone(), b"one".to_vec())],
    );
    let other_bytes = pkg_fp_with_providers(
        manifest.as_bytes(),
        &src,
        &[(path.clone(), b"two".to_vec())],
    );
    assert_ne!(fp, other_bytes, "component provider bytes enter the hash");
    let other_path = pkg_fp_with_providers(
        manifest.as_bytes(),
        &src,
        &[(
            "host/wasi/wasm32-wasip3/q.wasi.wasm".to_string(),
            b"one".to_vec(),
        )],
    );
    assert_ne!(fp, other_path, "component provider path enters the hash");
    // a preview1 target/import manifest is refused, never fingerprinted
    let old = r#"{"name":"pkg","host":{"providers":[{"kind":"wasi","target":"wasm32-wasip1","artifact":"host/wasi/wasm32-wasip1/p.wasi.wasm","abi":1,"imports":["wasi:proc"]}]}}"#;
    assert!(parse_manifest(old).is_err());
}
