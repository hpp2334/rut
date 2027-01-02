//! References' gate — the definition index read BACKWARDS through the
//! `references` envelope: the shadow-aware binding pass, the decl
//! layer, the receiver-typed members, the includeDeclaration toggle,
//! and the use graph's cross-file reverse edges.

mod common;

use common::*;
use serde_json::Value;

/// the gadget pkg's export — `pub`: a cross-package leaf binds only
/// `pub` rows (the compiler's leaf gate, mirrored by the use tier)
const WIDGET_SRC: &str = "export struct Widget {\n    id: int32;\n}\n";
const WIDGET_URI: &str = "file:///ws/gadgets/lib.rut";

/// byte starts of the reference Locations that point into `src`'s uri
fn ref_offsets(src: &str, uri: &str, hits: &[Value]) -> Vec<u32> {
    let mut out: Vec<u32> = hits
        .iter()
        .filter(|l| l["uri"] == uri)
        .map(|l| span_of(src, l).0 as u32)
        .collect();
    out.sort();
    out.dedup();
    out
}

/// references at `off` past the `occ`-th needle must be EXACTLY the
/// idents at `want` (byte starts over `src`, order-insensitive)
fn assert_refs(s: &mut S, uri: &str, src: &str, needle: &str, occ: usize, off: u32, want: &[u32]) {
    let hits = s.refs_in(uri, src, needle, occ, off, false);
    let got = ref_offsets(src, uri, &hits);
    let mut want_sorted = want.to_vec();
    want_sorted.sort();
    assert_eq!(
        got, want_sorted,
        "references at `{needle}` #{occ}: {hits:?}"
    );
}

#[test]
fn local_binding_refs_are_the_shadow_correct_set() {
    let mut s = S::boot();
    let src = "function go() -> int32 {\n    let v = 1;\n    if (v > 0) {\n        let v = 2;\n        return v;\n    }\n    return v;\n}\n";
    let uri = "file:///t/main.rut";
    // the OUTER v: its use in the if-condition + the final return —
    // the inner shadow's decl and its return do NOT leak in
    assert_refs(
        &mut s,
        uri,
        src,
        "v = 1;",
        1,
        0,
        &[byte_of(src, "v > 0", 1), byte_of(src, "return v;", 2) + 7],
    );
    // the INNER v: exactly its own return — the outer's uses don't leak in
    assert_refs(
        &mut s,
        uri,
        src,
        "v = 2;",
        1,
        0,
        &[byte_of(src, "return v;", 1) + 7],
    );
    // a use site resolves to its own binding (the same set as its decl)
    assert_refs(
        &mut s,
        uri,
        src,
        "return v;", // occurrence 2 — the final return
        2,
        7,
        &[byte_of(src, "v > 0", 1), byte_of(src, "return v;", 2) + 7],
    );
}

#[test]
fn include_declaration_appends_the_declaring_ident() {
    let mut s = S::boot();
    let src = "function go() -> int32 {\n    let c = 1;\n    return c;\n}\n";
    let uri = "file:///t/main.rut";
    let hits = s.refs_in(uri, src, "let c", 1, 4, false);
    assert_eq!(
        ref_offsets(src, uri, &hits),
        vec![byte_of(src, "return c;", 1) + 7],
        "use only without the toggle"
    );
    let hits = s.refs_in(uri, src, "let c", 1, 4, true);
    let mut offs = ref_offsets(src, uri, &hits);
    offs.sort();
    assert_eq!(
        offs,
        vec![
            byte_of(src, "let c", 1) + 4,
            byte_of(src, "return c;", 1) + 7
        ],
        "the decl ident joins with include_declaration"
    );
}

#[test]
fn param_refs_follow_the_landed_shadow_rule() {
    let mut s = S::boot();
    let src = "function go(k: int32) -> int32 {\n    let k = k + 1;\n    return k;\n}\n";
    let uri = "file:///t/main.rut";
    let rhs = byte_of(src, "k + 1", 1);
    let ret = byte_of(src, "return k;", 1) + 7;
    // the PARAM k: the initializer's RHS — the let is not visible in
    // its own initializer — and nothing after; the shadowing local
    // owns the return
    assert_refs(&mut s, uri, src, "k: int32", 1, 0, &[rhs]);
    // from the RHS use itself: the same single-site set
    assert_refs(&mut s, uri, src, "k + 1", 1, 0, &[rhs]);
    // the LOCAL k: only the return — the initializer RHS reads the
    // outer param, never the binding it initializes
    assert_refs(&mut s, uri, src, "let k", 1, 4, &[ret]);
    // from the return use: the same single-site set
    assert_refs(&mut s, uri, src, "return k;", 1, 7, &[ret]);
}

#[test]
fn scope_exit_never_leaks_a_use() {
    let mut s = S::boot();
    let src = "function go() -> int32 {\n    if (true) {\n        let w = 1;\n        return w;\n    }\n    return 0;\n}\n";
    assert_refs(
        &mut s,
        "file:///t/main.rut",
        src,
        "w = 1;",
        1,
        0,
        &[byte_of(src, "return w;", 1) + 7],
    );
}

// ---- the decl layer, reversed ----

#[test]
fn fn_refs_cover_calls_and_the_decl_toggle() {
    let mut s = S::boot();
    let src = "function make() -> int32 {\n    return 1;\n}\noffer function main() -> int32 {\n    let a = make();\n    let b = make();\n    return a + b;\n}\n";
    let uri = "file:///t/main.rut";
    let call1 = byte_of(src, "= make();", 1) + 2;
    let call2 = byte_of(src, "= make();", 2) + 2;
    // from the decl: both calls (the decl itself stays out) — the
    // click lands on the declared ident
    let hits = s.refs_in(uri, src, "function make()", 1, 9, false);
    assert_eq!(ref_offsets(src, uri, &hits), vec![call1, call2], "{hits:?}");
    // include_declaration puts the declaring ident in
    let hits = s.refs_in(uri, src, "function make()", 1, 9, true);
    assert_eq!(hits.len(), 3, "{hits:?}");
    // from a call site: the same set (references work from any occurrence)
    let hits = s.refs_pos(uri, S::pos_at_byte(src, call2), false);
    assert_eq!(ref_offsets(src, uri, &hits), vec![call1, call2], "{hits:?}");
}

#[test]
fn type_refs_cover_type_positions_and_ctor_paths() {
    let mut s = S::boot();
    let src = "struct Circle {\n    r: float64;\n\n    function area(self) -> float64 { return 3.14; }\n}\nfunction go(c: Circle) -> float64 {\n    let w = Circle::new(1.0);\n    return c.area() + w.r;\n}\n";
    // the decl of `Circle` → the param annotation and the ctor path
    // (NOT the field read `w.r` / members)
    assert_refs(
        &mut s,
        "file:///t/main.rut",
        src,
        "struct Circle", // the decl ident
        1,
        7,
        &[
            byte_of(src, "c: Circle", 1) + 3,
            byte_of(src, "= Circle::new", 1) + 2,
        ],
    );
}

#[test]
fn method_refs_need_the_receiver_type() {
    let mut s = S::boot();
    let src = "struct Circle {\n    r: float64;\n\n    function area(self) -> float64 { return 3.14; }\n}\nstruct Box2 {\n    public s: float64;\n\n    function area(self) -> float64 { return 1.0; }\n}\nfunction go(c: Circle, b: Box2) -> float64 {\n    let a = c.area();\n    let z = b.area();\n    return a + z;\n}\n";
    let uri = "file:///t/main.rut";
    // references on Circle's `area` decl: the `c.area()` call, whose
    // receiver types to Circle — but NOT `b.area()`
    let hits = s.refs_in(
        uri,
        src,
        "function area(self) -> float64 { return 3.14;",
        1,
        9,
        false,
    );
    assert_eq!(
        ref_offsets(src, uri, &hits),
        vec![byte_of(src, "c.area();", 1) + 2],
        "{hits:?}"
    );
    // and Box2's own `area` answers with its own call
    let hits = s.refs_in(
        uri,
        src,
        "function area(self) -> float64 { return 1.0;",
        1,
        9,
        false,
    );
    assert_eq!(
        ref_offsets(src, uri, &hits),
        vec![byte_of(src, "b.area();", 1) + 2],
        "{hits:?}"
    );
}

#[test]
fn field_refs_ride_the_receiver_inference() {
    let mut s = S::boot();
    let src = "struct Circle {\n    r: float64;\n}\nfunction go(c: Circle, k: float64) -> float64 {\n    c.r = k;\n    return c.r;\n}\n";
    assert_refs(
        &mut s,
        "file:///t/main.rut",
        src,
        "r: float64;",
        1,
        0,
        &[
            byte_of(src, "c.r = k;", 1) + 2,
            byte_of(src, "return c.r;", 1) + 9,
        ],
    );
}

#[test]
fn references_on_an_enum_member_include_the_pattern() {
    let mut s = S::boot();
    let src = "enum Color { Red, Green }\nfunction f(c: Color) -> nil { when (c) { Color::Red -> nil, _ -> nil, } }\n";
    let uri = "file:///t/main.rut";
    // from the decl: the pattern tail, not the decl
    let hits = s.refs_in(uri, src, "Red,", 1, 0, false);
    assert_eq!(
        ref_offsets(src, uri, &hits),
        vec![byte_of(src, "Color::Red", 1) + 7],
        "{hits:?}"
    );
    // from the tail: the decl joins with include_declaration
    let hits = s.refs_in(uri, src, "Color::Red", 1, 7, true);
    let mut offs = ref_offsets(src, uri, &hits);
    offs.sort();
    assert_eq!(
        offs,
        vec![byte_of(src, "Red,", 1), byte_of(src, "Color::Red", 1) + 7,],
        "{hits:?}"
    );
}

#[test]
fn module_const_refs_skip_local_shadows() {
    let mut s = S::boot();
    let src = "const TOTAL = 41;\nfunction bump() -> int32 {\n    return TOTAL + 1;\n}\nfunction shadow() -> int32 {\n    let TOTAL = 5;\n    return TOTAL;\n}\n";
    let uri = "file:///t/main.rut";
    // the module const: bump's return only — the shadow's decl and its
    // return belong to the local
    assert_refs(
        &mut s,
        uri,
        src,
        "const TOTAL = 41;", // the decl ident
        1,
        6,
        &[byte_of(src, "return TOTAL + 1;", 1) + 7],
    );
    // the LOCAL TOTAL: its own return only
    assert_refs(
        &mut s,
        uri,
        src,
        "let TOTAL = 5;",
        1,
        4,
        &[byte_of(src, "return TOTAL;", 1) + 7],
    );
}

// ---- cross-file: the use graph's reverse edges ----

fn widget_user_src() -> &'static str {
    "import { Widget } from \"gadgets\";\nfunction main() -> nil {\n    let w = Widget::new();\n}\n"
}

#[test]
fn cross_file_refs_find_the_importing_files() {
    let mut s = S::boot();
    s.index_file(WIDGET_URI, WIDGET_SRC);
    let norm = widget_user_src();
    let uri = "file:///t/main.rut";
    // references on the LIB's type — queried from the importing doc:
    // the use-statement name + the usage site, nothing else
    let hits = s.refs_in(uri, norm, "Widget::new", 1, 0, false);
    let mut offs = ref_offsets(norm, uri, &hits);
    offs.sort();
    assert_eq!(
        offs,
        vec![
            byte_of(norm, "Widget }", 1),
            byte_of(norm, "Widget::new", 1)
        ],
        "{hits:?}"
    );
}

#[test]
fn refs_from_the_decl_side_reach_the_importing_doc() {
    let mut s = S::boot();
    s.index_file("file:///t/main.rut", widget_user_src());
    // the lib rides the workspace scan's lane too — one world: a file
    // only an open document carries answers its own query, never other
    // files' resolution (the old scan lent every candidate the query's
    // own chain; hover from the importer and the reverse edge disagreed)
    s.index_file(WIDGET_URI, WIDGET_SRC);
    let norm = widget_user_src();
    // query from the LIB's decl ident, doc = the lib: the scan's
    // reverse edge finds the importing doc's two sites
    let hits = s.refs_in(WIDGET_URI, WIDGET_SRC, "struct Widget", 1, 7, false);
    assert_eq!(hits.len(), 2, "{hits:?}");
    assert!(
        hits.iter().all(|l| l["uri"] == "file:///t/main.rut"),
        "{hits:?}"
    );
    let mut offs = ref_offsets(norm, "file:///t/main.rut", &hits);
    offs.sort();
    assert_eq!(
        offs,
        vec![
            byte_of(norm, "Widget }", 1),
            byte_of(norm, "Widget::new", 1)
        ]
    );
}

#[test]
fn an_unrelated_same_named_type_does_not_leak_in() {
    let mut s = S::boot();
    s.index_file(WIDGET_URI, WIDGET_SRC);
    s.index_file(
        "file:///ws/other/lib.rut",
        "struct Widget {\n    other: int32;\n}\n",
    );
    let norm = widget_user_src();
    // references on the gadgets Widget (via the importing doc's use
    // site): the other pkg's same-named type must contribute nothing
    let hits = s.refs_in("file:///t/main.rut", norm, "Widget::new", 1, 0, false);
    assert_eq!(hits.len(), 2, "use name + usage only: {hits:?}");
}

#[test]
fn sibling_duplicates_scope_the_reference_set() {
    // Act 1 made sibling same-name decls legal — the reference set of
    // the queried file's own binding stays in the file's view: the
    // twins' same-named idents resolve to their OWN decls (the
    // matcher law rides the file scope now) and never join, and the
    // non-importing twin file is not even scanned
    let mut s = S::boot();
    s.index_file(
        "file:///t/a.rut",
        "function helper() -> int32 { return 1; }\n",
    );
    let src =
        "function helper() -> int32 { return 2; }\noffer function main() -> nil {\n    let x = helper();\n}\n";
    let uri = "file:///t/main.rut";
    let hits = s.refs_in(uri, src, "function helper()", 1, 9, true);
    let mut offs = ref_offsets(src, uri, &hits);
    offs.sort();
    assert_eq!(
        offs,
        vec![
            byte_of(src, "function helper()", 1) + 9,
            byte_of(src, "= helper();", 1) + 2
        ],
        "the file's own set (the decl via include_declaration): {hits:?}"
    );
    assert!(
        hits.iter().all(|l| l["uri"] == uri),
        "the twin's file never joins: {hits:?}"
    );
}

// ---- misses ----

#[test]
fn misses_stay_empty() {
    let mut s = S::boot();
    let src = "offer function main() -> nil {\n}\n";
    let hits = s.refs_at("file:///t/main.rut", src, "function", 1, true);
    assert!(hits.is_empty(), "keywords have no references: {hits:?}");
    let src = "offer function main() -> nil {\n    let x = mystery();\n}\n";
    let hits = s.refs_at("file:///t/main.rut", src, "mystery", 1, true);
    assert!(hits.is_empty(), "unknown names too: {hits:?}");
}

both_uri_shapes! {
#[test]
fn qualified_paths_reference_through_the_module_lane() {
    // the qualified spelling's reference set rides the module lane
    // (the matcher law: a reference iff definition lands on the
    // target). The honest scan limit holds — the asking file and the
    // declaring module are the candidates (a mod-edge-only world
    // pulls no reverse edges), include_declaration adds the decl.
    let mut s = S::boot();
    let layout_src = "export function span() -> int32 { return 1; }\n";
    s.index_file_at("file:///ws/pkg/src/layout/index.rut", layout_src, Some("pkg"), "layout/index.rut");
    let one = "\nimport * as layout from \"@/layout\";\noffer function main() -> int32 { return layout::span(); }\n";
    let uri = "file:///ws/pkg/src/index.rut";
    s.index_file_at(uri, one, Some("pkg"), "index.rut");
    let hits = s.refs_in(uri, one, "layout::span()", 1, 9, false);
    assert_eq!(
        ref_offsets(one, uri, &hits),
        vec![byte_of(one, "layout::span();", 1) + 8],
        "the qualified call site is a reference: {hits:?}"
    );
    // include_declaration joins the module's declaring ident
    let hits = s.refs_in(uri, one, "layout::span()", 1, 9, true);
    assert_eq!(hits.len(), 2, "{hits:?}");
    assert!(
        hits.iter()
            .any(|l| l["uri"] == "file:///ws/pkg/src/layout/index.rut"),
        "the module's decl ident joins: {hits:?}"
    );
}
}

both_uri_shapes! {
#[test]
fn qualified_leaves_never_leak_through_use_rows() {
    // HIGH 2 through the matcher: the qualified tail resolves
    // decls-only, so a private use import in the target yields NO
    // references (the old file-scope layers leaked helper's decl in
    // through the definition answer)
    let mut s = S::boot();
    s.index_file_at("file:///deps/helper/src/index.rut", "export function two() -> int32 { return 20; }\n", Some("helper"), "index.rut");
    s.index_file_at("file:///ws/pkg/src/layout/index.rut", "import { two } from \"helper\";\nexport function span() -> int32 { return 1; }\n", Some("pkg"), "layout/index.rut");
    let doc = "\nimport * as layout from \"@/layout\";\noffer function main() -> int32 { return layout::two(); }\n";
    let uri = "file:///ws/pkg/src/index.rut";
    s.index_file_at(uri, doc, Some("pkg"), "index.rut");
    let hits = s.refs_in(uri, doc, "layout::two()", 1, 9, true);
    assert!(
        hits.is_empty(),
        "a use-row leaf has no references: {hits:?}"
    );
}
}

both_uri_shapes! {
#[test]
fn cross_package_module_consts_have_no_references() {
    // the references face of the consts rule: a module const behind a
    // cross-package head resolves to nothing, so its reference set is
    // empty (the compiler refuses the spelling)
    let mut s = S::boot();
    s.index_file_at("file:///deps/calc/src/index.rut", "export * as math from \"./math\";\n", Some("calc"), "index.rut");
    s.index_file_at("file:///deps/calc/src/math.rut", "export const PI2: float64 = 6.28;\nexport function half() -> float64 { return 1.0; }\n", Some("calc"), "math/index.rut");
    let doc = "offer function main() -> float64 {\n    return calc::math::PI2;\n}\n";
    let uri = "file:///t/main.rut";
    let hits = s.refs_in(uri, doc, "calc::math::PI2", 1, 13, true);
    assert!(
        hits.is_empty(),
        "a cross-package module const has no references: {hits:?}"
    );
}
}

// ---- round 4: the rut-new layout — references across the own-package
//      lanes, through the extension's own mounts ----

both_uri_shapes! {
    #[test]
    fn references_reach_a_qualified_site_through_the_own_pkg_head() {
        // DEFECT 1: `app::LIMIT` from a child — the site is a
        // reference of the root's const (queried from the site, and
        // from the declaration: the scan resolves the child's token
        // in the CHILD's own context)
        let (mut s, _io) = rut_new::boot();
        let uri = rut_new::at("src/child/index.rut");
        let root = rut_new::at("src/index.rut");
        let src = "import * as app from \"@\";\nfunction k() -> int32 { return app::LIMIT; }\n";
        let site = byte_of(src, "app::LIMIT", 1) + 5;
        assert_refs(&mut s, &uri, src, "app::LIMIT", 1, 6, &[site]);
        // include_declaration joins the root's own ident
        let hits = s.refs_in(&uri, src, "app::LIMIT", 1, 6, true);
        assert_eq!(hits.len(), 2, "{hits:?}");
        assert!(hits.iter().any(|l| l["uri"] == root), "{hits:?}");
        // from the declaration: the sibling file's qualified site
        s.index_file_at(&uri, src, Some("app"), "child/index.rut");
        let hits = s.refs_in(&root, rut_new::ROOT, "export const LIMIT", 1, 13, false);
        assert_eq!(hits.len(), 1, "the child's site: {hits:?}");
        assert_eq!(hits[0]["uri"], uri, "{hits:?}");
        assert_eq!(span_of(src, &hits[0]), (site as usize, site as usize + 5), "{hits:?}");
    }
}

both_uri_shapes! {
    #[test]
    fn references_of_a_root_declared_edge_leaf_span_every_file() {
        // `mod m;` declared by the ROOT: every spelling of its leaf is
        // a reference — a grandchild's bare use binding, a child's
        // qualified call, the root's own call
        let (mut s, _io) = rut_new::boot();
        let child = rut_new::at("src/child/index.rut");
        let sub = rut_new::at("src/child/sub/index.rut");
        let root = rut_new::at("src/index.rut");
        let child_src = "import * as m from \"@/m\";\nfunction k() -> int32 { return m::mk(41).bump(); }\n";
        s.index_file_at(&child, child_src, Some("app"), "child/index.rut");
        let sub_src = "import { mk } from \"@/m\";\nfunction k3() -> int32 { return mk(1).bump(); }\n";
        s.index_file_at(&sub, sub_src, Some("app"), "child/sub/index.rut");
        let hits = s.refs_in(
            &rut_new::at("src/m/index.rut"),
            rut_new::M,
            "function mk(",
            1,
            9,
            false,
        );
        assert_eq!(
            ref_offsets(child_src, &child, &hits),
            vec![byte_of(child_src, "m::mk", 1) + 3],
            "{hits:?}"
        );
        assert_eq!(
            ref_offsets(sub_src, &sub, &hits),
            vec![byte_of(sub_src, "{ mk }", 1) + 2, byte_of(sub_src, "mk(1)", 1)],
            "{hits:?}"
        );
        assert_eq!(
            ref_offsets(rut_new::ROOT, &root, &hits),
            vec![byte_of(rut_new::ROOT, "m::mk(41)", 1) + 3],
            "{hits:?}"
        );
        assert_eq!(hits.len(), 4, "no other site: {hits:?}");
        // queried at a site: itself (and the declaration on request)
        let hits = s.refs_in(&child, child_src, "m::mk", 1, 3, false);
        // — the whole set (every reference of the name, the queried
        // site among them)
        assert_eq!(hits.len(), 4, "{hits:?}");
    }
}

both_uri_shapes! {
    #[test]
    fn references_span_an_intra_package_use_edge() {
        // DEFECT 2: `use m::{ mk }` — the leaf and the call site are
        // references of the module's fn (the use tier answers the
        // bare name, so the scan's matcher lands on the declaration)
        let (mut s, _io) = rut_new::boot();
        let uri = rut_new::at("src/child/index.rut");
        let src = "import { mk } from \"@/m\";\nfunction k() -> int32 { return mk(41).bump(); }\n";
        let want = [byte_of(src, "{ mk }", 1) + 2, byte_of(src, "mk(41)", 1)];
        assert_refs(&mut s, &uri, src, "mk(41)", 1, 0, &want);
        assert_refs(&mut s, &uri, src, "{ mk }", 1, 2, &want);
        // and from the declaration: the sibling's two sites beside
        // the root's own qualified call (`m::mk(41)` in main)
        s.index_file_at(&uri, src, Some("app"), "child/index.rut");
        let hits = s.refs_in(
            &rut_new::at("src/m/index.rut"),
            rut_new::M,
            "function mk(",
            1,
            9,
            false,
        );
        assert_eq!(
            ref_offsets(src, &uri, &hits),
            want,
            "{hits:?}"
        );
        assert_eq!(hits.len(), 3, "the root's own call too: {hits:?}");
    }
}

both_uri_shapes! {
    #[test]
    fn a_twice_bound_name_has_no_references() {
        // the one-name shape: two use leaves of one name — nothing
        // counts as a reference of either binding
        let (mut s, _io) = rut_new::boot();
        let uri = rut_new::at("src/child/index.rut");
        let math = format!(
            "{}export function mk(n: int32) -> Calc {{ return Calc {{ d: n }}; }}\n",
            rut_new::CALC_MATH
        );
        s.index_file_at(&rut_new::calc("src/math/index.rut"), &math, Some("calc"), "math/index.rut");
        let src = "import { mk } from \"@/m\";\nimport { mk } from \"calc\";\nfunction k() -> int32 { return mk(41).bump(); }\n";
        for (needle, occ, off) in [("mk(41)", 1, 0), ("{ mk }", 1, 2), ("{ mk }", 2, 2)] {
            let hits = s.refs_in(&uri, src, needle, occ, off, true);
            assert!(hits.is_empty(), "[{needle} #{occ}]: {hits:?}");
        }
    }
}

both_uri_shapes! {
    #[test]
    fn a_member_call_site_is_a_reference_position() {
        // find-references ON a member use (a method call) answers the
        // call sites (and the declaration on request) — the member
        // token names its decl through the same door
        let (mut s, _io) = rut_new::boot();
        let uri = rut_new::at("src/child/index.rut");
        let src = "import { mk } from \"@/m\";\nfunction k() -> int32 { let c = mk(41); return c.bump(); }\n";
        let site = byte_of(src, "c.bump()", 1) + 2;
        assert_refs(&mut s, &uri, src, "c.bump()", 1, 2, &[site]);
        // ... and with the declaration: the module's `fn bump` — beside
        // the root's own `.bump()` call (`m::mk(41).bump()` in main)
        let hits = s.refs_in(&uri, src, "c.bump()", 1, 2, true);
        assert_eq!(hits.len(), 3, "{hits:?}");
        assert!(hits.iter().any(|l| l["uri"] == rut_new::at("src/m/index.rut")), "{hits:?}");
        // a same-file method
        let src = "struct R1 { public n: int32; \n    function go(self) -> int32 { return self.n; }\n}\nfunction k() -> int32 { let r = R1 { n: 1 }; return r.go(); }\n";
        assert_refs(&mut s, &uri, src, "r.go()", 1, 2, &[byte_of(src, "r.go()", 1) + 2]);
    }
}

both_uri_shapes! {
    #[test]
    fn references_on_a_namespace_alias_answer_the_sibling_alias_sites() {
        // a leaf imported from a dep resolves across files: the import
        // clause leaf and every use site in the same and sibling files
        // are references of the declaration
        let mut s = S::boot();
        s.index_file_at(WIDGET_URI, WIDGET_SRC, Some("gadgets"), "index.rut");
        let uri = "file:///t/main.rut";
        let src = "import { Widget } from \"gadgets\";\noffer function main() -> nil {\n    let w = Widget { id: 1 };\n}\n";
        let sibling = "file:///t/sibling.rut";
        s.index_file_at(sibling, "import { Widget } from \"gadgets\";\nfunction make() -> nil {\n    let w = Widget { id: 2 };\n}\n", Some("main"), "sibling.rut");
        let hits = s.refs_in(uri, src, "Widget {", 1, 0, false);
        assert_eq!(hits.len(), 4, "{hits:?}");
        let starts: Vec<(i64, i64)> = hits.iter().map(|l| pos_pair(&l["range"]["start"])).collect();
        assert_eq!(starts, [(0, 9), (2, 12), (0, 9), (2, 12)], "{hits:?}");
        assert!(hits.iter().all(|l| l["uri"] == uri || l["uri"] == sibling), "{hits:?}");
    }
}

#[test]
fn require_bounds_are_name_positions() {
    // the requires bound's type names are recorded name positions —
    // the bound spelling joins the interface's reference set
    let mut s = S::boot();
    let src = "interface Show { }\nfunction f<T requires Show>(x: T) -> nil { nil }\n";
    let uri = "file:///t/main.rut";
    let hits = s.refs_in(uri, src, "Show", 2, 0, true);
    let mut offs = ref_offsets(src, uri, &hits);
    offs.sort();
    assert_eq!(
        offs,
        vec![
            byte_of(src, "interface Show", 1) + 10,
            byte_of(src, "Show>(x", 1)
        ],
        "the bound spelling is a name position beside the decl: {hits:?}"
    );
}

#[test]
fn generic_type_arguments_are_name_positions() {
    // a generic argument rides the reference set of the type it names
    let mut s = S::boot();
    let src = "struct T { }\nfunction f(x: Vec<T>) -> ?T { x }\n";
    let uri = "file:///t/main.rut";
    let hits = s.refs_in(uri, src, "Vec<T>", 1, 4, true);
    let mut offs = ref_offsets(src, uri, &hits);
    offs.sort();
    assert_eq!(
        offs,
        vec![
            byte_of(src, "struct T", 1) + 7,
            byte_of(src, "Vec<T>", 1) + 4,
            byte_of(src, "?T", 1) + 1
        ],
        "the annotation's argument and the ret's argument both join: {hits:?}"
    );
}

#[test]
fn impl_clause_names_are_name_positions() {
    // the clause's leaf and its generic arguments are recorded name
    // positions of the types they name
    let mut s = S::boot();
    let src = "struct Shape { }\nstruct Inner { }\nstruct C implement Shape<Inner> { x: int32; }\nstruct S implement Shape { y: int32; }\n";
    let uri = "file:///t/main.rut";
    // the generic argument inside the clause joins Inner's set
    let hits = s.refs_in(uri, src, "Shape<Inner>", 1, 6, true);
    let mut offs = ref_offsets(src, uri, &hits);
    offs.sort();
    assert_eq!(
        offs,
        vec![
            byte_of(src, "struct Inner", 1) + 7,
            byte_of(src, "Shape<Inner>", 1) + 6
        ],
        "the clause argument joins the argument type's set: {hits:?}"
    );
    // both clause leaves join Shape's set
    let hits = s.refs_in(uri, src, "struct Shape", 1, 7, true);
    let mut offs = ref_offsets(src, uri, &hits);
    offs.sort();
    assert_eq!(
        offs,
        vec![
            byte_of(src, "struct Shape", 1) + 7,
            byte_of(src, "implement Shape<Inner>", 1) + 10,
            byte_of(src, "implement Shape {", 1) + 10
        ],
        "the clause leaves join the interface's set: {hits:?}"
    );
}

#[test]
fn record_keys_are_name_positions_once() {
    // a data record's explicit key and its shorthand each ride the
    // field's reference set — emitted once, never doubled; a map
    // literal's bare key is a VALUE use (the param's set)
    let mut s = S::boot();
    let src = "struct P { x: int32; }\nfunction f(k: string) -> nil {\n    let a = P { x: 1 };\n    let b = map::<string, int32> { k: 1, \"s\": 2 };\n    let c = P { x };\n    nil\n}\n";
    let uri = "file:///t/main.rut";
    // the field x: its decl + the explicit `x: 1` key (the shorthand
    // spells the same span once in the inventory and resolves as a
    // plain value use — the pre-existing label shape)
    let hits = s.refs_in(uri, src, "P { x: 1 }", 1, 4, true);
    let mut offs = ref_offsets(src, uri, &hits);
    offs.sort();
    assert_eq!(
        offs,
        vec![
            byte_of(src, "P { x: int32", 1) + 4,
            byte_of(src, "P { x: 1 }", 1) + 4
        ],
        "the field's set: decl, explicit key — once each: {hits:?}"
    );
    // the map's bare key `k` is a value use of the param
    let hits = s.refs_in(uri, src, "k: string", 1, 0, true);
    let mut offs = ref_offsets(src, uri, &hits);
    offs.sort();
    assert_eq!(
        offs,
        vec![byte_of(src, "k: string", 1), byte_of(src, "{ k: 1", 1) + 2],
        "the param's set: its decl and the map key: {hits:?}"
    );
}
