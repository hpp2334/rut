//! The minimal package-key law — a package key is a validated package
//! name and the fingerprint of its files; parsing/validation lives in the
//! package model (`rut-driver`).

use rut_compiler::Spec;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

fn spec(name: &str, hash: u64) -> Spec {
    Spec::new(name, hash)
}

#[test]
fn display_spells_name_at_sixteen_hex() {
    assert_eq!(
        spec("flow", 0x0f1e2d3c4b5a6978).to_string(),
        "flow@0f1e2d3c4b5a6978"
    );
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
