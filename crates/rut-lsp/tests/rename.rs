//! Rename's gate — the walk's own edit set, or a refusal. Every pin
//! drives the two envelopes (`prepare_rename` → the caret's range +
//! placeholder; `rename` → the edit rows beside the declaration's
//! spelling, or a rejection) through the public `Lsp` door.

mod common;

use common::*;
use serde_json::Value;

/// the byte starts of a rename answer's edit rows that point into
/// `uri`, order-insensitive
fn edit_offsets(src: &str, uri: &str, edits: &[Value]) -> Vec<u32> {
    let mut out: Vec<u32> = edits
        .iter()
        .filter(|e| e["uri"] == uri)
        .map(|e| span_of(src, e).0 as u32)
        .collect();
    out.sort();
    out.dedup();
    out
}

/// the edits an accepted rename answered (panics on a refusal)
fn edits(a: &Value) -> Vec<Value> {
    assert!(a["reject"].is_null(), "the rename was refused: {a:?}");
    a["edits"]
        .as_array()
        .expect("the answer carries the edit array")
        .clone()
}

/// a refusal carries no edit row
fn edits_empty(a: &Value) -> bool {
    a["edits"].as_array().is_some_and(|edits| edits.is_empty())
}

fn rejection(a: &Value) -> String {
    a["reject"]
        .as_str()
        .unwrap_or_else(|| panic!("the answer is no refusal: {a:?}"))
        .to_string()
}

// ---- locals ----

#[test]
fn a_local_rename_edits_decl_and_every_use() {
    let mut s = S::boot();
    let src = "fn go() -> i32 {\n    let v = 1;\n    if (v > 0) {\n        let v = 2;\n        return v;\n    }\n    return v;\n}\n";
    let uri = "file:///t/main.rut";
    let a = s.rename_in(uri, src, "let v", 1, 4, "w");
    let hits = edits(&a);
    assert_eq!(a["old_name"], "v");
    assert_eq!(
        edit_offsets(src, uri, &hits),
        vec![
            byte_of(src, "let v", 1) + 4,
            byte_of(src, "v > 0", 1),
            byte_of(src, "return v;", 2) + 7,
        ],
        "the outer binding only: {hits:?}"
    );
}

#[test]
fn a_param_rename_edits_the_param_and_body() {
    let mut s = S::boot();
    let src = "fn go(k: i32) -> i32 {\n    return k + 1;\n}\n";
    let uri = "file:///t/main.rut";
    let hits = edits(&s.rename_at(uri, src, "k: i32", 1, "n"));
    assert_eq!(
        edit_offsets(src, uri, &hits),
        vec![
            byte_of(src, "k: i32", 1),
            byte_of(src, "return k + 1;", 1) + 7
        ],
        "{hits:?}"
    );
}

#[test]
fn a_destructured_name_renames_its_uses() {
    let mut s = S::boot();
    let src = "fn go(t: (i32, i32)) -> i32 {\n    let (a, b) = t;\n    return a + b;\n}\n";
    let uri = "file:///t/main.rut";
    let hits = edits(&s.rename_at(uri, src, "a, b", 1, "first"));
    assert_eq!(
        edit_offsets(src, uri, &hits),
        vec![
            byte_of(src, "a, b", 1),
            byte_of(src, "return a + b;", 1) + 7
        ],
        "{hits:?}"
    );
}

#[test]
fn a_scratch_document_renames_within_itself() {
    let mut s = S::boot();
    let uri = "file:///scratch/only.rut";
    let src = "fn go() -> i32 {\n    let v = 1;\n    return v;\n}\n";
    let hits = edits(&s.rename_in(uri, src, "let v", 1, 4, "w"));
    assert_eq!(
        edit_offsets(src, uri, &hits),
        vec![
            byte_of(src, "let v", 1) + 4,
            byte_of(src, "return v;", 1) + 7
        ],
        "{hits:?}"
    );
}

// ---- the decl layer ----

#[test]
fn a_free_fn_rename_edits_decl_use_leaf_and_qualified_calls() {
    let mut s = S::boot();
    let root = "file:///ws/pkg/src/mod.rut";
    let m = "file:///ws/pkg/src/m/mod.rut";
    let m_src = "pub fn f() -> i32 { return 1; }\n";
    s.index_mod_at(m, "pkg", "m", m_src);
    let src = "mod m;\nuse m::{ f };\nentry fn main() -> i32 { return m::f() + f(); }\n";
    s.index_mod_at(root, "pkg", "", src);
    let a = s.rename_in(root, src, "m::f()", 1, 3, "g");
    let hits = edits(&a);
    assert_eq!(a["old_name"], "f");
    assert_eq!(
        edit_offsets(src, root, &hits),
        vec![
            byte_of(src, "{ f }", 1) + 2,
            byte_of(src, "m::f()", 1) + 3,
            byte_of(src, "+ f();", 1) + 2,
        ],
        "the root's spellings: {hits:?}"
    );
    assert_eq!(
        edit_offsets(m_src, m, &hits),
        vec![byte_of(m_src, "fn f(", 1) + 3],
        "the declaring ident: {hits:?}"
    );
}

#[test]
fn a_type_rename_edits_every_type_position() {
    let mut s = S::boot();
    let root = "file:///ws/pkg/src/mod.rut";
    let m = "file:///ws/pkg/src/m/mod.rut";
    let m_src = "pub struct Box2<T> {\n    v: T,\n}\nimpl<T> Box2<T> {\n    pub fn get(self) -> T { return self.v; }\n}\npub fn mk_box<T>(v: T) -> Box2<T> { return Box2 { v: v }; }\n";
    s.index_mod_at(m, "pkg", "m", m_src);
    let src =
        "mod m;\nuse m::{ Box2 };\nentry fn main() -> nil {\n    let b: Box2<i32> = m::mk_box(1);\n}\n";
    s.index_mod_at(root, "pkg", "", src);
    let hits = edits(&s.rename_at(root, src, "Box2<i32>", 1, "Pair"));
    assert_eq!(
        edit_offsets(src, root, &hits),
        vec![
            byte_of(src, "{ Box2 }", 1) + 2,
            byte_of(src, "Box2<i32>", 1),
        ],
        "the use leaf + the annotation: {hits:?}"
    );
    assert_eq!(
        edit_offsets(m_src, m, &hits),
        vec![
            byte_of(m_src, "struct Box2", 1) + 7,
            byte_of(m_src, "impl<T> Box2", 1) + 8,
            byte_of(m_src, "-> Box2<T> { return", 1) + 3,
            byte_of(m_src, "return Box2 {", 1) + 7,
        ],
        "every type position: {hits:?}"
    );
}

#[test]
fn a_fn_bound_rename_edits_the_requires_spelling() {
    let mut s = S::boot();
    let src = "class Circle {\n    r: i32;\n}\nfn kind<T requires Circle>(x: T) -> i32 {\n    return 0;\n}\n";
    let uri = "file:///t/main.rut";
    let hits = edits(&s.rename_in(uri, src, "class Circle", 1, 6, "Ring"));
    assert_eq!(
        edit_offsets(src, uri, &hits),
        vec![
            byte_of(src, "class Circle", 1) + 6,
            byte_of(src, "requires Circle", 1) + 9,
        ],
        "the fn's requires bound is a spelling the walk owns: {hits:?}"
    );
}

#[test]
fn a_module_const_rename_edits_decl_and_reads() {
    let mut s = S::boot();
    let src = "const TOTAL = 41;\nfn bump() -> i32 {\n    return TOTAL + 1;\n}\nfn shadow() -> i32 {\n    let TOTAL = 5;\n    return TOTAL;\n}\n";
    let uri = "file:///t/main.rut";
    let hits = edits(&s.rename_in(uri, src, "const TOTAL = 41;", 1, 6, "SUM"));
    assert_eq!(
        edit_offsets(src, uri, &hits),
        vec![
            byte_of(src, "const TOTAL = 41;", 1) + 6,
            byte_of(src, "return TOTAL + 1;", 1) + 7,
        ],
        "the local shadow stays out: {hits:?}"
    );
}

#[test]
fn a_field_rename_edits_decl_access_and_label() {
    let mut s = S::boot();
    let src = "struct Point {\n    x: f64;\n    y: f64;\n}\nfn f() -> f64 {\n    let p = Point { x: 1, y: 2 };\n    return p.x;\n}\n";
    let uri = "file:///t/main.rut";
    let hits = edits(&s.rename_at(uri, src, "x: f64", 1, "px"));
    assert_eq!(
        edit_offsets(src, uri, &hits),
        vec![
            byte_of(src, "x: f64", 1),
            byte_of(src, "x: 1", 1),
            byte_of(src, "p.x;", 1) + 2,
        ],
        "{hits:?}"
    );
}

#[test]
fn an_enum_member_rename_edits_decl_path_and_pattern() {
    let mut s = S::boot();
    let src = "enum Color { Red, Green }\nfn f(c: Color) -> nil { when (c) { Color::Red -> nil, _ -> nil, } }\n";
    let uri = "file:///t/main.rut";
    let hits = edits(&s.rename_at(uri, src, "Red,", 1, "Crimson"));
    assert_eq!(
        edit_offsets(src, uri, &hits),
        vec![byte_of(src, "Red,", 1), byte_of(src, "Color::Red", 1) + 7],
        "{hits:?}"
    );
}

#[test]
fn an_impl_method_rename_edits_decl_and_call_sites() {
    let mut s = S::boot();
    let src = "class Circle {\n    r: f64;\n}\nimpl Circle {\n    fn area(self) -> f64 { return 3.14; }\n}\nfn go(c: Circle) -> f64 {\n    return c.area();\n}\n";
    let uri = "file:///t/main.rut";
    let hits = edits(&s.rename_in(uri, src, "fn area", 1, 3, "size"));
    assert_eq!(
        edit_offsets(src, uri, &hits),
        vec![
            byte_of(src, "fn area", 1) + 3,
            byte_of(src, "c.area()", 1) + 2
        ],
        "{hits:?}"
    );
}

#[test]
fn a_field_rename_reaches_another_files_access_and_label() {
    let mut s = S::boot();
    let root = "file:///ws/app/src/mod.rut";
    let geom = "file:///ws/app/src/geom/mod.rut";
    let site = "file:///ws/app/src/use_site/mod.rut";
    let root_src = "mod geom;\nmod use_site;\n";
    let geom_src = "pub struct Point {\n    x: f64,\n    y: f64,\n}\n";
    let site_src = "use geom::{ Point };\nfn f(p: Point) -> f64 {\n    let q = Point { x: 1, y: 2 };\n    return p.x;\n}\n";
    s.index_mod_at(geom, "app", "geom", geom_src);
    s.index_mod_at(site, "app", "use_site", site_src);
    s.index_mod_at(root, "app", "", root_src);

    // rename from the declaration file: the OTHER file's label + access
    // join (a member is resolvable from any world file through the one
    // walk — the candidate set is world-wide, like a module-level name)
    let a = s.rename_in(geom, geom_src, "x: f64", 1, 0, "px");
    let hits = edits(&a);
    assert_eq!(
        edit_offsets(geom_src, geom, &hits),
        vec![byte_of(geom_src, "x: f64", 1)],
        "{hits:?}"
    );
    assert_eq!(
        edit_offsets(site_src, site, &hits),
        vec![
            byte_of(site_src, "x: 1", 1),
            byte_of(site_src, "p.x;", 1) + 2,
        ],
        "the other file's label + access: {hits:?}"
    );

    // references from the OTHER file's access see the declaration too
    let hits = s.refs_in(site, site_src, "p.x", 1, 2, true);
    assert_eq!(
        edit_offsets(geom_src, geom, &hits),
        vec![byte_of(geom_src, "x: f64", 1)],
        "the declaration joins with include_decl: {hits:?}"
    );
    assert_eq!(
        edit_offsets(site_src, site, &hits),
        vec![
            byte_of(site_src, "x: 1", 1),
            byte_of(site_src, "p.x;", 1) + 2,
        ],
        "{hits:?}"
    );
}

#[test]
fn an_enum_member_rename_reaches_another_files_path_and_pattern() {
    let mut s = S::boot();
    let root = "file:///ws/app/src/mod.rut";
    let geom = "file:///ws/app/src/geom/mod.rut";
    let site = "file:///ws/app/src/use_site/mod.rut";
    let root_src = "mod geom;\nmod use_site;\n";
    let geom_src = "pub enum Color {\n    Red,\n    Green,\n}\n";
    let site_src = "use geom::{ Color };\nfn f(c: Color) -> nil {\n    let r = Color::Red;\n    when (c) { Color::Red -> nil, _ -> nil, }\n}\n";
    s.index_mod_at(geom, "app", "geom", geom_src);
    s.index_mod_at(site, "app", "use_site", site_src);
    s.index_mod_at(root, "app", "", root_src);

    let hits = edits(&s.rename_at(geom, geom_src, "Red,", 1, "Crimson"));
    assert_eq!(
        edit_offsets(geom_src, geom, &hits),
        vec![byte_of(geom_src, "Red,", 1)],
        "{hits:?}"
    );
    assert_eq!(
        edit_offsets(site_src, site, &hits),
        vec![
            byte_of(site_src, "Color::Red", 1) + 7,
            byte_of(site_src, "Color::Red", 2) + 7,
        ],
        "the other file's path + pattern: {hits:?}"
    );
}

// ---- the refusals ----

#[test]
fn an_interface_signature_rename_is_refused() {
    let mut s = S::boot();
    let src = "interface Shape {\n    fn area(self) -> f64;\n}\n";
    let a = s.rename_in("file:///t/main.rut", src, "fn area", 1, 3, "size");
    assert!(edits_empty(&a), "{a:?}");
    assert!(rejection(&a).contains("is an interface signature"), "{a:?}");
}

#[test]
fn a_contract_named_method_rename_is_refused() {
    let mut s = S::boot();
    let src = "interface Shape {\n    fn area(self) -> f64;\n}\nclass P {\n    n: f64;\n}\nimpl P {\n    fn area(self) -> f64 { return self.n; }\n}\n";
    let a = s.rename_in(
        "file:///t/main.rut",
        src,
        "fn area(self) -> f64 { return self.n;",
        1,
        3,
        "size",
    );
    assert!(edits_empty(&a), "{a:?}");
    assert!(
        rejection(&a).contains("participates in an interface contract"),
        "{a:?}"
    );
}

#[test]
fn a_mod_edge_rename_is_refused() {
    let mut s = S::boot();
    let root = "file:///ws/pkg/src/mod.rut";
    s.index_mod_at(
        "file:///ws/pkg/src/m/mod.rut",
        "pkg",
        "m",
        "pub fn f() -> i32 { return 1; }\n",
    );
    let src = "mod m;\nentry fn main() -> i32 { return m::f(); }\n";
    s.index_mod_at(root, "pkg", "", src);
    let a = s.rename_in(root, src, "mod m;", 1, 4, "n");
    assert!(edits_empty(&a), "{a:?}");
    assert!(rejection(&a).contains("names a file"), "{a:?}");
}

#[test]
fn a_prelude_symbol_rename_is_refused() {
    let mut s = S::boot();
    let src = "fn go(s: str) -> i32 {\n    return 1;\n}\n";
    let a = s.rename_in("file:///t/main.rut", src, "s: str", 1, 3, "text");
    assert!(edits_empty(&a), "{a:?}");
    assert!(rejection(&a).contains("declared in the prelude"), "{a:?}");
}

#[test]
fn a_dep_symbol_rename_is_refused() {
    let (mut s, _io) = rut_new::boot();
    let uri = rut_new::at("src/child/mod.rut");
    let src = "use calc::math::{ cmk };\nfn k() -> i32 { return cmk(1).deg(); }\n";
    let a = s.rename_in(&uri, src, "{ cmk }", 1, 2, "make");
    assert!(edits_empty(&a), "{a:?}");
    assert!(rejection(&a).contains("declared in a dependency"), "{a:?}");
}

#[test]
fn an_ambiguous_site_refuses() {
    let mut s = S::boot();
    let src = "fn area() -> i32 { return 1; }\nclass P {\n    n: i32;\n}\nimpl P {\n    fn area(self) -> i32 { return self.n; }\n}\nfn go(p: P) -> i32 {\n    return area();\n}\n";
    let a = s.rename_in("file:///t/main.rut", src, "fn area()", 1, 3, "size");
    assert!(edits_empty(&a), "{a:?}");
    assert!(rejection(&a).contains("ambiguous at"), "{a:?}");
}

#[test]
fn an_invalid_new_name_is_refused() {
    let mut s = S::boot();
    let uri = "file:///t/main.rut";
    let src = "fn go() -> i32 {\n    let v = 1;\n    return v;\n}\n";
    for bad in ["1x", ""] {
        let a = s.rename_in(uri, src, "let v", 1, 4, bad);
        assert!(edits_empty(&a), "{bad:?}: {a:?}");
        assert!(
            rejection(&a).contains("is not a valid identifier"),
            "{bad:?}: {a:?}"
        );
    }
    let a = s.rename_in(uri, src, "let v", 1, 4, "fn");
    assert!(edits_empty(&a), "{a:?}");
    assert!(rejection(&a).contains("is a reserved word"), "{a:?}");
    // `$` is an ordinary identifier character; contextual words stay
    // legal names by design
    for ok in ["$ok", "trait"] {
        let a = s.rename_in(uri, src, "let v", 1, 4, ok);
        assert_eq!(edits(&a).len(), 2, "{ok}: {a:?}");
    }
}

#[test]
fn an_unchanged_name_is_refused() {
    let mut s = S::boot();
    let src = "fn go() -> i32 {\n    let v = 1;\n    return v;\n}\n";
    let a = s.rename_in("file:///t/main.rut", src, "let v", 1, 4, "v");
    assert!(edits_empty(&a), "{a:?}");
    assert!(rejection(&a).contains("the name is unchanged"), "{a:?}");
}

// ---- prepare + doc-sync ----

#[test]
fn prepare_answers_the_caret_range_not_the_decl() {
    let mut s = S::boot();
    let src = "fn make() -> i32 {\n    return 1;\n}\nfn go() -> i32 {\n    return make();\n}\n";
    let uri = "file:///t/main.rut";
    let p = s.prepare_in(uri, src, "return make();", 1, 7);
    assert_eq!(p["placeholder"], "make", "{p:?}");
    assert_eq!(
        span_of(src, &p),
        (
            byte_of(src, "return make();", 1) as usize + 7,
            byte_of(src, "return make();", 1) as usize + 11,
        ),
        "the caret's leaf, not the decl: {p:?}"
    );
}

#[test]
fn a_dollar_leaf_selects_the_whole_name() {
    let mut s = S::boot();
    let src = "fn go() -> i32 {\n    let $ok = 1;\n    return $ok;\n}\n";
    let p = s.prepare_in("file:///t/main.rut", src, "return $ok;", 1, 7);
    assert_eq!(p["placeholder"], "$ok", "{p:?}");
    let lo = byte_of(src, "return $ok;", 1) as usize + 7;
    assert_eq!(span_of(src, &p), (lo, lo + 3), "{p:?}");
}

#[test]
fn rename_reads_the_current_source() {
    let mut s = S::boot();
    let uri = "file:///t/main.rut";
    let stored = "fn go() -> i32 {\n    let v = 1;\n    return v;\n}\n";
    let grown = "fn go() -> i32 {\n    let v = 1;\n    let w = v;\n    return v;\n}\n";
    s.analyze(uri, stored);
    let (l, c) = pos_of(grown, "let v", 1);
    let a = s.rename_pos(uri, grown, (l, c + 4), "x");
    let hits = edits(&a);
    assert_eq!(
        edit_offsets(grown, uri, &hits),
        vec![
            byte_of(grown, "let v", 1) + 4,
            byte_of(grown, "= v;", 1) + 2,
            byte_of(grown, "return v;", 1) + 7,
        ],
        "the new site is in the set — the current text synced first: {hits:?}"
    );
}
