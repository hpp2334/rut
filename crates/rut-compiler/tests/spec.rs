//! The `Spec` / `BadSpec` vocabulary law — a package key is a package's
//! name and the fingerprint of its files, valid by construction.

use rut_compiler::{BadSpec, Spec};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

fn spec(name: &str, hash: u64) -> Spec {
    Spec::of(name, hash).expect("a package name")
}

#[test]
fn display_spells_name_at_sixteen_hex() {
    assert_eq!(
        spec("flow", 0x0f1e2d3c4b5a6978).to_string(),
        "flow@0f1e2d3c4b5a6978"
    );
}

#[test]
fn parse_round_trips_display() {
    for s in [
        "flow@0f1e2d3c4b5a6978",
        "x@0000000000000000",
        "x@ffffffffffffffff",
    ] {
        let parsed = Spec::parse(s).expect("a valid package key");
        assert_eq!(parsed.to_string(), s);
    }
    let flow = Spec::parse("flow@0f1e2d3c4b5a6978").expect("a valid package key");
    assert_eq!(flow.pkg(), "flow");
    assert_eq!(flow, spec("flow", 0x0f1e2d3c4b5a6978));
}

#[test]
fn parse_refuses_non_keys_with_the_key_sentence() {
    for bad in [
        "flow",
        "",
        "ut-il",
        "flow@0f1e2d3c4b5a697",
        "flow@0f1e2d3c4b5a69781",
        "flow@0F1E2D3C4B5A6978",
        "ink:host",
    ] {
        let err = Spec::parse(bad).expect_err("not a package key");
        assert_eq!(
            err.to_string(),
            format!("`{bad}` is not a package key — expected `name@<16 hex>`")
        );
    }
}

#[test]
fn of_refuses_a_bad_name_with_the_name_sentence() {
    let err = Spec::of("ut-il", 1).expect_err("not a package name");
    assert_eq!(
        err.to_string(),
        "`ut-il` is not a package name — expected `[a-zA-Z0-9_]+`"
    );
    assert_eq!(err, BadSpec::name("ut-il"));
}

#[test]
fn pkg_answers_the_bare_half() {
    assert_eq!(spec("flow", 7).pkg(), "flow");
}

#[test]
fn order_is_by_name_then_fingerprint() {
    assert!(spec("flow", 9) < spec("flow1", 0));
    assert!(spec("flow1", 0) < spec("flow_", 0));
    assert!(spec("flow_", 0) < spec("flown", 0));
    assert!(spec("flow", 1) < spec("flow", 2));
}

#[test]
fn equal_keys_hash_equal() {
    fn hash_of(s: &Spec) -> u64 {
        let mut h = DefaultHasher::new();
        Hash::hash(s, &mut h);
        h.finish()
    }
    assert_eq!(hash_of(&spec("flow", 42)), hash_of(&spec("flow", 42)));
    assert_eq!(spec("flow", 42), spec("flow", 42));
    assert_eq!(spec("flow", 0x0f1e2d3c4b5a6978).hash(), 0x0f1e2d3c4b5a6978);
}
