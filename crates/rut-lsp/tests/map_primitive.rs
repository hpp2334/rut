//! The builtin `map` primitive's editor surface — the type/name lane's
//! knowledge that `map<K, V>` is a core generic head: the primitive's
//! hover and definition, its seven-member completion/signature help,
//! the record literal's map-vs-data reading (aliases included), the
//! table index's `?V`, and the two loop binder shapes.

mod common;

use common::*;
use std::rc::Rc;

const URI: &str = "file:///t/map.rut";

/// the store mirror `put_core_tree` lays — the vouch definition needs
/// before a core primitive's jump answers
fn mirrored() -> S {
    let mut io = MemIo::default();
    put_core_tree(&mut io);
    S::with_io(&Rc::new(io))
}

#[test]
fn map_hovers_as_the_core_primitive() {
    let mut s = S::boot();
    let src =
        "offer function main() -> nil {\n    let t: map<string, int32> = map::<string, int32>::new();\n}\n";
    let md = markdown(s.hover_at(URI, src, "map<string, int32>", 1));
    assert!(md.contains("primitive map<K, V> {"), "{md}");
    for member in [
        "function new() -> Self",
        "function with_capacity(n: int32) -> Self",
        "function put(self, k: K, v: V) -> boolean",
        "function get(self, k: K) -> ?V",
        "function has(self, k: K) -> boolean",
        "function remove(self, k: K) -> boolean",
        "function length(self) -> int32",
    ] {
        assert!(md.contains(member), "the contract row `{member}`: {md}");
    }
    assert!(md.contains(".rut/builtin/src/primitives.rut"), "{md}");
}

#[test]
fn a_map_receiver_completes_the_seven_members() {
    let mut s = S::boot();
    let src =
        "offer function main() -> nil {\n    let t = map::<string, int32>::new();\n    t.\n}\n";
    let items = s.complete_at(URI, src, "t.", 1);
    let ls = labels(&items);
    for want in [
        "new",
        "with_capacity",
        "put",
        "get",
        "has",
        "remove",
        "length",
    ] {
        assert!(ls.contains(&want), "`{want}` completes: {ls:?}");
    }
}

#[test]
fn a_map_member_signature_renders_the_primitive_row() {
    let mut s = S::boot();
    let src = "\
type Ages = map<string, int32>;
offer function main() -> nil {
    let t = Ages{ \"a\": 1 };
    t.put(\"b\", 2);
}
";
    let sig = s.sig_in(URI, src, "t.put(", 1, 0);
    let signature = &sig["signatures"][0];
    assert_eq!(
        signature["label"], "function put(self, k: K, v: V) -> boolean",
        "{sig}"
    );
    assert_eq!(signature["parameters"][0]["label"], "k: K", "{sig}");
    assert_eq!(signature["parameters"][1]["label"], "v: V", "{sig}");
    assert_eq!(sig["activeParameter"], 0, "{sig}");
}

#[test]
fn map_and_its_members_jump_to_the_core_primitive() {
    let mut s = mirrored();
    let src = "\
type Ages = map<string, int32>;
offer function main() -> nil {
    let t = Ages{ \"a\": 1 };
    t.put(\"b\", 2);
}
";
    // the head spelling
    let hits = s.def_in(URI, src, "type Ages = map<string, int32>", 1, 12);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(
        hits[0]["uri"], ".rut/builtin/src/primitives.rut",
        "{hits:?}"
    );
    // the member row through the alias receiver
    let hits = s.def_in(URI, src, "t.put", 1, 2);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(
        hits[0]["uri"], ".rut/builtin/src/primitives.rut",
        "{hits:?}"
    );
}

#[test]
fn a_map_literal_key_is_a_value_use_and_the_head_types_the_binding() {
    let mut s = S::boot();
    let src = "\
offer function main() -> nil {
    let k = \"a\";
    let t = map::<string, int32>{ k: 1 };
    let x = t[k];
}
";
    // the key is a use of the local, not a field label
    let key = markdown(s.hover_in(URI, src, "{ k:", 1, 2));
    assert!(key.contains("let k: string"), "the key use hovers: {key}");
    assert!(key.contains("let binding"), "{key}");
    // the literal's head type prices the binding
    let t = markdown(s.hover_in(URI, src, "let t", 1, 4));
    assert!(t.contains("let t: map<string, int32>"), "{t}");
    // the index read is `?V`, never the key type
    let x = markdown(s.hover_in(URI, src, "let x", 1, 4));
    assert!(x.contains("let x: ?int32"), "{x}");
}

#[test]
fn an_alias_map_literal_and_its_reads_type_as_the_table() {
    let mut s = S::boot();
    let src = "\
type Ages = map<string, int32>;
offer function main() -> nil {
    let t = Ages{ \"a\": 1 };
    let x = t[\"a\"];
    let y = t.get(\"b\");
    let n = t.length();
}
";
    // the alias head still renders its alias declaration
    let alias = markdown(s.hover_at(URI, src, "Ages", 2));
    assert!(alias.contains("type Ages = map<string, int32>;"), "{alias}");
    // the literal infers the table, and the reads price through it
    let t = markdown(s.hover_in(URI, src, "let t", 1, 4));
    assert!(t.contains("let t: map<string, int32>"), "{t}");
    let x = markdown(s.hover_in(URI, src, "let x", 1, 4));
    assert!(x.contains("let x: ?int32"), "{x}");
    let y = markdown(s.hover_in(URI, src, "let y", 1, 4));
    assert!(y.contains("let y: ?int32"), "{y}");
    let n = markdown(s.hover_in(URI, src, "let n", 1, 4));
    assert!(n.contains("let n: int32"), "{n}");
}

#[test]
fn a_map_compound_assignment_checks_clean() {
    let mut s = S::boot();
    let src = "\
type Ages = map<string, int32>;
offer function main() -> nil {
    let t = Ages{ \"a\": 1 };
    t[\"a\"] += 1;
    t[\"b\"] = 2;
}
";
    let a = s.analyze(URI, src);
    assert_eq!(a["diags"].as_array().unwrap().len(), 0, "{a}");
}

#[test]
fn the_loop_binders_type_the_entry_pair_and_its_names() {
    let mut s = S::boot();
    let src = "\
type Ages = map<string, int32>;
offer function main() -> nil {
    let t = Ages{ \"a\": 1 };
    for (const p of t) {
        let q = p;
    }
    for (const (k, v) of t) {
        let a = k;
        let b = v;
    }
}
";
    // the plain binder is the pair
    let q = markdown(s.hover_in(URI, src, "let q", 1, 4));
    assert!(q.contains("let q: (string, int32)"), "{q}");
    // the destructured binder names the pair's halves
    let a = markdown(s.hover_in(URI, src, "let a", 1, 4));
    assert!(a.contains("let a: string"), "{a}");
    let b = markdown(s.hover_in(URI, src, "let b", 1, 4));
    assert!(b.contains("let b: int32"), "{b}");
}
