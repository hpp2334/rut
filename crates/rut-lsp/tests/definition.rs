//! Definition's gate — the four layers (binding pass → decl layer →
//! use graph → the mounted world) plus typeDefinition, driven through
//! the `definition`/`typeDefinition` envelopes and the workspace-scan
//! push lane. Pins: the shadow-aware targets, the body-over-decl
//! preference, the mounted-over-ambient law, the own-package lanes
//! keyed on the stamp the index lane laid down on the uri (opening
//! adopts it), the module matcher's derivation, and the
//! misses that stay misses.

mod common;

use common::*;
use serde_json::Value;

/// the gadget pkg's export — `pub`: a cross-package leaf binds only
/// `pub` rows (the compiler's leaf gate, mirrored by the use tier)
const WIDGET_SRC: &str = "export struct Widget {\n    id: int32;\n}\n";
const WIDGET_URI: &str = "file:///ws/gadgets/lib.rut";

/// the `occ`-th needle's byte span in the target file must be exactly
/// what the Location points at (the ASCII docs make this a plain
/// byte check)
fn assert_target(src: &str, loc: &Value, needle: &str, occ: usize, len: usize, what: &str) {
    let want = byte_of(src, needle, occ) as usize;
    assert_eq!(span_of(src, loc), (want, want + len), "{what}: {loc}");
}

#[test]
fn local_binding_jumps_to_declaring_ident() {
    let mut s = S::boot();
    let src = "function go() -> int32 {\n    let c = 1;\n    return c;\n}\n";
    let uri = "file:///t/main.rut";
    let hits = s.def_in(uri, src, "return c", 1, 7);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0]["uri"], uri);
    assert_target(src, &hits[0], "c = 1", 1, 1, "the declaring ident");
}

#[test]
fn shadowing_picks_the_latest_decl() {
    let mut s = S::boot();
    let src = "function go() -> int32 {\n    let v = 1;\n    if (v > 0) {\n        let v = 2;\n        return v;\n    }\n    return 0;\n}\n";
    let hits = s.def_in("file:///t/main.rut", src, "return v", 1, 7);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_target(src, &hits[0], "v = 2", 1, 1, "the INNER v");
}

#[test]
fn scope_exit_keeps_the_outer_binding() {
    let mut s = S::boot();
    let src = "function go() -> int32 {\n    let v = 1;\n    if (v > 0) {\n        let v = 2;\n    }\n    return v;\n}\n";
    let hits = s.def_in("file:///t/main.rut", src, "return v", 1, 7);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_target(src, &hits[0], "v = 1", 1, 1, "the OUTER v");
}

#[test]
fn param_jumps_to_its_decl() {
    let mut s = S::boot();
    let src =
        "function go(p: Point) -> float64 {\n    return p.x;\n}\nstruct Point {\n    x: float64;\n}\n";
    // the param decl site answers itself
    let hits = s.def_at("file:///t/main.rut", src, "p: Point", 1);
    assert_eq!(hits.len(), 1);
    // the use site
    let hits = s.def_in("file:///t/main.rut", src, "return p", 1, 7);
    assert_target(src, &hits[0], "p: Point", 1, 1, "the param's decl");
}

// ---- the decl layer ----

#[test]
fn field_read_jumps_to_the_field_decl() {
    let mut s = S::boot();
    let src = "struct Circle {\n    r: float64;\n}\nstruct Wrap {\n    c: Circle;\n}\nfunction go(wrap: Wrap) -> float64 {\n    let inner = wrap.c;\n    return inner.r;\n}\n";
    // `wrap.c` — the `c` after the dot → the field decl ident
    let hits = s.def_in("file:///t/main.rut", src, "wrap.c", 1, 5);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_target(src, &hits[0], "c: Circle", 1, 1, "the declaring c");
    // the field DECL site answers itself
    let hits = s.def_at("file:///t/main.rut", src, "c: Circle", 1);
    assert_target(src, &hits[0], "c: Circle", 1, 1, "the decl site");
}

#[test]
fn a_struct_literal_label_answers_the_field() {
    let mut s = S::boot();
    let src = "struct Point { x: float64; y: float64; }\nfunction f() -> float64 { let p = Point { x: 1, y: 2 }; return p.x; }\n";
    let uri = "file:///t/main.rut";
    // the label `x` in `Point { x: 1 }` names the field, like `p.x`
    let hits = s.def_in(uri, src, "{ x: 1", 1, 2);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_target(src, &hits[0], "x: float64", 1, 1, "the field decl");
    // the field's references include the label AND the access
    let hits = s.refs_in(uri, src, "x: float64", 1, 0, false);
    let mut offs: Vec<u32> = hits.iter().map(|l| span_of(src, l).0 as u32).collect();
    offs.sort();
    assert_eq!(
        offs,
        vec![byte_of(src, "{ x: 1", 1) + 2, byte_of(src, "p.x", 1) + 2,],
        "{hits:?}"
    );
}

#[test]
fn method_call_jumps_to_the_method_name() {
    let mut s = S::boot();
    let src = "struct Circle {\n    r: float64;\n\n    function area(self) -> float64 { return 3.14; }\n}\nfunction go() -> float64 {\n    let c = Circle::new(1.0);\n    return c.area();\n}\n";
    let hits = s.def_in("file:///t/main.rut", src, "c.area", 1, 2);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_target(src, &hits[0], "area(self)", 1, 4, "the method name");
}

#[test]
fn a_body_method_resolves_through_the_type_parent() {
    // the member-home law's LSP pin: hover and definition both find a
    // method declared in its type's body, the owner read from the
    // parent struct decl (FnView::owner)
    let mut s = S::boot();
    let src = "struct Counter {\n    n: int32;\n\n    function bump(self) -> int32 { self.n += 1; return self.n; }\n}\nfunction go(c: Counter) -> int32 { return c.bump(); }\n";
    let uri = "file:///t/main.rut";
    let md = markdown(s.hover_in(uri, src, "c.bump", 1, 2));
    assert!(
        md.contains("function bump(self) -> int32") && md.contains("in `Counter`"),
        "{md}"
    );
    let hits = s.def_in(uri, src, "c.bump", 1, 2);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_target(src, &hits[0], "bump(self)", 1, 4, "the body method's name");
}

#[test]
fn a_member_value_jumps_to_the_method_name() {
    // `Bar::g` in a VALUE position (no call parens) is the member's
    // function value — definition still lands on the declaring member
    let mut s = S::boot();
    let src = "struct Bar {\n    n: int32;\n\n    public function g(self, x: string) -> int32 { return self.n; }\n}\nfunction go() -> nil {\n    let y = Bar::g;\n}\n";
    let hits = s.def_in("file:///t/main.rut", src, "Bar::g;", 1, 5);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_target(src, &hits[0], "g(self, x", 1, 1, "the method name");
}

#[test]
fn enum_member_jumps_to_its_decl_ident() {
    let mut s = S::boot();
    let src = "enum Color { Red, Blue }\nfunction pick(c: Color) -> Color {\n    return c;\n}\nfunction go() -> Color {\n    return Color::Red;\n}\n";
    let hits = s.def_in("file:///t/main.rut", src, "Color::Red", 1, 7);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_target(src, &hits[0], "Red,", 1, 3, "the member's decl ident");
}

#[test]
fn a_pattern_tail_answers_the_enum_member() {
    let mut s = S::boot();
    let src = "enum Color { Red, Green }\nfunction f(c: Color) -> nil { when (c) { Color::Red -> nil, _ -> nil, } }\n";
    let uri = "file:///t/main.rut";
    // the path's head names the enum
    let hits = s.def_in(uri, src, "Color::Red", 1, 0);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_target(src, &hits[0], "Color", 1, 5, "the enum decl");
    // the tail names the member
    let hits = s.def_in(uri, src, "Color::Red", 1, 7);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_target(src, &hits[0], "Red,", 1, 3, "the enum member");
}

#[test]
fn type_and_fn_names_jump_to_their_decls() {
    let mut s = S::boot();
    let src = "struct Circle {\n    r: float64;\n}\nfunction make() -> Circle {\n    return Circle::new(1.0);\n}\noffer function main() -> nil {\n    let c = make();\n    let d = make();\n}\n";
    // the type token in `Circle::new` → the struct decl ident
    let hits = s.def_at("file:///t/main.rut", src, "Circle::new(1.0)", 1);
    assert_eq!(hits.len(), 1, "{hits:?}");
    {
        let want = byte_of(src, "struct Circle", 1) + 7;
        assert_eq!(
            span_of(src, &hits[0]),
            (want as usize, want as usize + 6),
            "the struct decl ident"
        );
    }
    // a free-fn call site → the fn decl ident
    let hits = s.def_in("file:///t/main.rut", src, "= make();", 2, 2);
    assert_eq!(hits.len(), 1, "{hits:?}");
    {
        let want = byte_of(src, "function make()", 1) + 9;
        assert_eq!(
            span_of(src, &hits[0]),
            (want as usize, want as usize + 4),
            "the fn decl ident"
        );
    }
}

#[test]
fn module_const_use_site_jumps_to_the_decl() {
    let mut s = S::boot();
    let src = "const TOTAL = 41;\nfunction bump() -> int32 {\n    return TOTAL + 1;\n}\n";
    let hits = s.def_in("file:///t/main.rut", src, "return TOTAL", 1, 7);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_target(src, &hits[0], "TOTAL", 1, 5, "the module const's decl");
}

// ---- the use graph ----

#[test]
fn use_name_jumps_to_the_exporting_module() {
    let mut s = S::boot();
    let uri = "file:///t/main.rut";
    s.index_file(WIDGET_URI, WIDGET_SRC);
    let src = "import { Widget } from \"gadgets\";\nfunction main() -> nil {\n    let w = Widget::new();\n}\n";
    // the use-statement name itself
    let hits = s.def_in(uri, src, "{ Widget }", 1, 2);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0]["uri"], WIDGET_URI);
    {
        let want = byte_of(WIDGET_SRC, "struct Widget", 1) + 7;
        assert_eq!(
            span_of(WIDGET_SRC, &hits[0]),
            (want as usize, want as usize + 6),
            "the export's decl"
        );
    }
    // and a usage site resolves through the same edge
    let hits = s.def_in(uri, src, "= Widget::new();", 1, 2);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0]["uri"], WIDGET_URI);
}

#[test]
fn the_use_graph_restricts_the_search_to_the_imported_pkg() {
    let mut s = S::boot();
    s.index_file(WIDGET_URI, WIDGET_SRC);
    s.index_file(
        "file:///ws/other/lib.rut",
        "struct Widget {\n    other: int32;\n}\n",
    );
    let src = "import { Widget } from \"gadgets\";\nfunction main() -> nil {\n    let w = Widget::new();\n}\n";
    let hits = s.def_in("file:///t/main.rut", src, "= Widget::new();", 1, 2);
    assert_eq!(
        hits.len(),
        1,
        "ambiguity from the OTHER pkg must not leak: {hits:?}"
    );
    assert_eq!(hits[0]["uri"], WIDGET_URI);
}

#[test]
fn un_imported_names_answer_nothing() {
    // the file-scope law (the one-name law's Act 2): the file never
    // binds the name — no decl, no use edge — so the world's
    // same-named decl is NOT the file's answer (the old flat chain
    // jumped to it; the compile refuses the bare spelling with a
    // `use` hint)
    let mut s = S::boot();
    s.index_file(WIDGET_URI, WIDGET_SRC);
    let src = "offer function main() -> nil {\n    let w = Widget::new();\n}\n";
    let hits = s.def_in("file:///t/main.rut", src, "= Widget::new();", 1, 2);
    assert!(hits.is_empty(), "an un-imported name is no jump: {hits:?}");
}

#[test]
fn sibling_duplicates_answer_the_file_own_decl() {
    // Act 1 made sibling same-name decls legal — the queried file's
    // own binding IS the answer; the siblings contribute nothing (the
    // old flat chain answered a candidate list)
    let mut s = S::boot();
    s.index_file(
        "file:///t/a.rut",
        "function make() -> int32 { return 1; }\n",
    );
    s.index_file(
        "file:///t/b.rut",
        "function make() -> int32 { return 2; }\n",
    );
    let src = "function make() -> int32 { return 3; }\noffer function main() -> nil {\n    let x = make();\n}\n";
    let uri = "file:///t/main.rut";
    let hits = s.def_in(uri, src, "= make();", 1, 2);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0]["uri"], uri);
    assert_target(src, &hits[0], "make()", 1, 4, "the file's own decl");
}

// ---- the pkg's two files: the body over the decl surface ----

both_uri_shapes! {
#[test]
fn a_stale_twin_answers_both_rows() {
    // no body-over-decl preference: a world carrying TWO roots under
    // one module name (a stale `.d.rut` twin beside the `index.rut`
    // root — a shape the loader never lays down) answers BOTH
    // declarations, in store order — the honest candidate list,
    // never a pick
    let mut s = S::boot();
    let surface = "export host function make() -> int32;\n";
    let body = "export function make() -> int32 { return 1; }\n";
    s.index_file_at("file:///deps/pkg/pkg.d.rut", surface, Some("pkg"), "index.rut");
    s.index_file_at("file:///deps/pkg/index.rut", body, Some("pkg"), "index.rut");
    let src = "import { make } from \"pkg\";\noffer function main() -> nil {\n    let x = make();\n}\n";
    let uri = "file:///t/main.rut";
    // the use leaf: both rows, store order
    let hits = s.def_in(uri, src, "{ make }", 1, 2);
    assert_eq!(hits.len(), 2, "{hits:?}");
    assert_eq!(hits[0]["uri"], "file:///deps/pkg/pkg.d.rut");
    assert_target(surface, &hits[0], "make()", 1, 4, "the first row's ident");
    assert_eq!(hits[1]["uri"], "file:///deps/pkg/index.rut");
    assert_target(body, &hits[1], "make()", 1, 4, "the second row's ident");
    // the specifier: the first-mounted root's file top
    let hits = s.def_in(uri, src, "\"pkg\"", 1, 1);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0]["uri"], "file:///deps/pkg/pkg.d.rut");
    assert_eq!(span_of(surface, &hits[0]), (0, 0), "file top: {hits:?}");
}
}

both_uri_shapes! {
#[test]
fn a_decl_only_host_pkg_lands_in_the_surface() {
    // a host pkg indexes its `.d.rut` surface ALONE (calc's shape):
    // leaf and pkg head both land in it — the surface is all there is
    let mut s = S::boot();
    let surface = "export host function sqrt(x: float64) -> float64;\n";
    s.index_file_at("file:///deps/calc/calc.d.rut", surface, Some("calc"), "index.rut");
    let src = "import { sqrt } from \"calc\";\noffer function main() -> nil {\n    let x = sqrt(1.0);\n}\n";
    let uri = "file:///t/main.rut";
    let hits = s.def_in(uri, src, "{ sqrt }", 1, 2);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0]["uri"], "file:///deps/calc/calc.d.rut");
    assert_target(surface, &hits[0], "sqrt(x", 1, 4, "the surface's ident");
    let hits = s.def_in(uri, src, "\"calc\"", 1, 1);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0]["uri"], "file:///deps/calc/calc.d.rut");
    assert_eq!(span_of(surface, &hits[0]), (0, 0), "file top: {hits:?}");
}
}

both_uri_shapes! {
#[test]
fn a_mounted_root_beats_the_ambient_surface_twin() {
    // the transitive-mount world: a pkg the walk mounted (a real
    // file:// origin) AND the ambient dep-lane twin's index of the
    // same name (scheme-less `rut/…`) both carry a flat root —
    // the mount wins for the pkg head and the leaf
    let mut s = S::boot();
    let row = "export host function create_logger(name: string) -> opaque;\n";
    // the ambient twin registered first (the boot-time shape), the
    // mounted twin second
    s.index_file_at("rut/ink/src/index.rut", row, Some("ink"), "index.rut");
    s.index_file_at("file:///ws/.rut/deps/ink-eb2b568316ef/deps/ink@7e9a5d738fbd9797/src/index.rut", row, Some("ink"), "index.rut");
    let src = "import { create_logger } from \"ink\";\noffer function main() -> nil {\n    create_logger(\"a\");\n}\n";
    let uri = "file:///t/main.rut";
    // the specifier: the MOUNTED root's file top, never the ambient
    let hits = s.def_in(uri, src, "\"ink\"", 1, 1);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(
        hits[0]["uri"],
        "file:///ws/.rut/deps/ink-eb2b568316ef/deps/ink@7e9a5d738fbd9797/src/index.rut"
    );
    assert_eq!(span_of(src, &hits[0]), (0, 0), "file top: {hits:?}");
    // the leaf: the MOUNTED one among the twins
    let hits = s.def_in(uri, src, "{ create_logger }", 1, 2);
    assert!(
        hits.iter().any(|h| h["uri"]
            .as_str()
            .unwrap()
            .starts_with("file:///ws/.rut/deps/")),
        "{hits:?}"
    );
}
}

#[test]
fn a_ctor_decl_click_answers_itself() {
    // `fn new` — the one name every struct reuses. The
    // decl click answers ITSELF, never the cross-pkg fan-out of every
    // other struct's ctor the name layers would peek
    let mut s = S::boot();
    let src = "struct Logger {\n    internal: opaque;\n\n    public function new(name: string) -> Self {\n        return Self { internal: 1 };\n    }\n}\n";
    s.index_file(
        "file:///ws/flow/lib.rut",
        "struct Ctx {\n    internal: opaque;\n\n    public function new(cap: int32) -> Self {\n        return Self { internal: 2 };\n    }\n}\n",
    );
    let uri = "file:///t/main.rut";
    let hits = s.def_in(uri, src, "function new", 1, 9);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0]["uri"], uri);
    assert_target(src, &hits[0], "new(name", 1, 3, "itself");
}

#[test]
fn a_fn_decl_click_answers_itself_despite_a_foreign_twin() {
    let mut s = S::boot();
    let src = "function make() -> int32 { return 1; }\noffer function main() -> nil {\n    let x = make();\n}\n";
    s.index_file(
        "file:///ws/other/lib.rut",
        "function make() -> int32 { return 2; }\n",
    );
    let uri = "file:///t/main.rut";
    let hits = s.def_in(uri, src, "function make", 1, 9);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0]["uri"], uri);
    assert_target(src, &hits[0], "make()", 1, 4, "itself");
}

#[test]
fn an_indexed_file_opened_under_its_own_uri_answers_once() {
    // a file indexed by the scan lane at its own uri, then opened —
    // opening ADOPTS the stamp the index lane laid down: one entry,
    // and a name both lanes carry resolves once. The ambiguity peek
    // is for DISTINCT targets
    let mut s = S::boot();
    let src = "struct Widget {\n    id: int32;\n}\n";
    s.index_file("file:///t/main.rut", src); // the index lane's stamp, which opening adopts
    let hits = s.def_at("file:///t/main.rut", src, "Widget", 1);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0]["uri"], "file:///t/main.rut");
    assert_target(src, &hits[0], "Widget", 1, 6, "the decl ident");
}

#[test]
fn a_workspace_member_beats_the_prelude_twin() {
    // the mounted-over-embed law through today's world shape: the
    // prelude's `string` surface is the ONE embedded index (its
    // `src_path` marks it), and a workspace file that carries the same
    // name wins the member lane — the definition answers in the
    // workspace file, never the embedded twin
    let mut s = S::boot();
    s.index_file(
        "file:///t/strx/lib.rut",
        "intrinsic primitive string {\nfunction length(self) -> int32;\n}\n",
    );
    let src = "function go(s: string) -> int32 {\n    return s.length();\n}\n";
    let hits = s.def_in("file:///t/main.rut", src, "s.length", 1, 2);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0]["uri"], "file:///t/strx/lib.rut");
    assert_target(
        "intrinsic primitive string {\nfunction length(self) -> int32;\n}\n",
        &hits[0],
        "length(self)",
        1,
        6,
        "the workspace surface's ident",
    );
}

both_uri_shapes! {
#[test]
fn a_middle_use_segment_jumps_to_the_module() {
    // `import * as gadgets from "gadgets"; gadgets::layout::Column` —
    // the `layout` segment jumps to the target module's file top; the
    // leaf lands on the struct's decl ident
    let mut s = S::boot();
    let root = "export * as layout from \"./layout\";\nexport function tag() -> int32 { return 1; }\n";
    let layout = "export struct Column {\n    w: int32;\n}\n";
    s.index_file_at("file:///deps/gadgets/index.rut", root, Some("gadgets"), "index.rut");
    s.index_file_at("file:///deps/gadgets/layout/index.rut", layout, Some("gadgets"), "layout/index.rut");
    let src = "import * as gadgets from \"gadgets\";\noffer function main() -> nil {\n    let c: gadgets::layout::Column;\n}\n";
    let hits = s.def_in("file:///t/main.rut", src, "gadgets::layout", 1, 9);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0]["uri"], "file:///deps/gadgets/layout/index.rut");
    assert_eq!(pos_pair(&hits[0]["range"]["start"]), (0, 0), "{hits:?}");
    let hits = s.def_in("file:///t/main.rut", src, "Column;", 1, 0);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_target(layout, &hits[0], "Column", 1, 6, "the leaf's decl");
}
}

#[test]
fn a_pkg_head_with_no_indexed_pkg_is_an_honest_miss() {
    let mut s = S::boot();
    let src = "import { Thing } from \"ghost\";\noffer function main() -> nil {\n}\n";
    let hits = s.def_in("file:///t/main.rut", src, "\"ghost\"", 1, 1);
    assert!(hits.is_empty(), "{hits:?}");
}

// ---- the own-package lanes (the uri's stamp keys them) ----

const APP_URI: &str = "file:///ws/app/index.rut";
const HELPERS_SRC: &str = "export struct Slot {\n    n: int32;\n}\n";
const HELPERS_URI: &str = "file:///ws/app/helpers/index.rut";

both_uri_shapes! {
#[test]
fn an_edge_click_opens_the_child_file_top() {
    let mut s = S::boot();
    let doc = "\nimport * as helpers from \"@/helpers\";\noffer function main() -> nil {\n}\n";
    s.index_file_at(APP_URI, doc, Some("app"), "index.rut");
    s.index_file_at(HELPERS_URI, HELPERS_SRC, Some("app"), "helpers/index.rut");
    let hits = s.def_in(APP_URI, doc, "@/helpers", 1, 0);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0]["uri"], HELPERS_URI);
    assert_eq!(pos_pair(&hits[0]["range"]["start"]), (0, 0), "the file top");
}
}

both_uri_shapes! {
#[test]
fn an_edge_click_on_an_unstamped_doc_is_a_miss() {
    // no stamp laid down on this uri — the own lanes stay off
    let mut s = S::boot();
    let doc = "\nimport * as helpers from \"@/helpers\";\noffer function main() -> nil {\n}\n";
    s.index_file_at(HELPERS_URI, HELPERS_SRC, Some("app"), "helpers/index.rut");
    let hits = s.def_in("file:///ws/scratch.rut", doc, "@/helpers", 1, 1);
    assert!(hits.is_empty(), "{hits:?}");
}
}

both_uri_shapes! {
#[test]
fn an_edge_click_on_an_unmounted_child_is_a_miss() {
    // the doc is stamped but the chain carries no index at the child's
    // path — an empty jump, never a wrong one
    let mut s = S::boot();
    let doc = "\nimport * as ghost from \"@/ghost\";\noffer function main() -> nil {\n}\n";
    s.index_file_at(APP_URI, doc, Some("app"), "index.rut");
    let hits = s.def_in(APP_URI, doc, "@/ghost", 1, 1);
    assert!(hits.is_empty(), "{hits:?}");
}
}

both_uri_shapes! {
#[test]
fn a_nested_edge_click_walks_from_the_doc_s_own_path() {
    // the doc IS `helpers` (mounted dir-form): its `./deep` specifier
    // resolves relative to the doc's own record, to `helpers/deep.rut`
    let mut s = S::boot();
    let doc = "\nimport * as deep from \"./deep\";\nexport struct Slot {\n    n: int32;\n}\n";
    let uri = "file:///ws/app/helpers.rut";
    s.index_file_at(uri, doc, Some("app"), "helpers/index.rut");
    s.index_file_at("file:///ws/app/helpers/deep.rut", "export function dig() -> int32 { return 1; }\n", Some("app"), "helpers/deep.rut");
    let hits = s.def_in(uri, doc, "./deep", 1, 1);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0]["uri"], "file:///ws/app/helpers/deep.rut");
    assert_eq!(pos_pair(&hits[0]["range"]["start"]), (0, 0));
}
}

both_uri_shapes! {
#[test]
fn an_edge_click_never_leaks_across_packages() {
    // another pkg's index stamped at the SAME record must not answer
    // the app root's specifier click (the (pkg, path) pair keys)
    let mut s = S::boot();
    let doc = "\nimport * as helpers from \"@/helpers\";\noffer function main() -> nil {\n}\n";
    s.index_file_at(APP_URI, doc, Some("app"), "index.rut");
    s.index_file_at("file:///ws/other/helpers/index.rut", HELPERS_SRC, Some("other"), "helpers/index.rut");
    let hits = s.def_in(APP_URI, doc, "@/helpers", 1, 1);
    assert!(hits.is_empty(), "{hits:?}");
}
}

both_uri_shapes! {
#[test]
fn an_own_pkg_use_path_resolves_intra_package() {
    // own package specifiers: `@` opens the root module, `@/helpers`
    // opens the child, and the named leaf lands in the child
    let mut s = S::boot();
    let doc = "\nimport { Slot } from \"@/helpers\";\nimport * as helpers from \"@/helpers\";\nimport * as app from \"@\";\noffer function main() -> nil {\n}\n";
    let uri = APP_URI;
    s.index_file_at(uri, doc, Some("app"), "index.rut");
    s.index_file_at(HELPERS_URI, HELPERS_SRC, Some("app"), "helpers/index.rut");
    // the root specifier: the doc's own file top (the open buffer's truth)
    let hits = s.def_in(uri, doc, "\"@\"", 1, 1);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0]["uri"], uri);
    assert_eq!(pos_pair(&hits[0]["range"]["start"]), (0, 0));
    // the child specifier: the helpers file top
    let hits = s.def_in(uri, doc, "@/helpers", 1, 0);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0]["uri"], HELPERS_URI);
    assert_eq!(pos_pair(&hits[0]["range"]["start"]), (0, 0));
    // the leaf: the child's declaring ident
    let hits = s.def_in(uri, doc, "{ Slot }", 1, 2);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0]["uri"], HELPERS_URI);
    assert_target(HELPERS_SRC, &hits[0], "Slot {", 1, 4, "the child's ident");
}
}

both_uri_shapes! {
#[test]
fn an_own_mod_edge_use_head_resolves_through_the_ancestor_walk() {
    // an explicit own namespace import opens the child module; a
    // nested namespace re-export walks to the grandchild's decl
    let mut s = S::boot();
    let doc = "import * as helpers from \"@/helpers\";\noffer function main() -> nil {\n    let g: helpers::deep::Gem;\n}\n";
    let uri = APP_URI;
    s.index_file_at(uri, doc, Some("app"), "index.rut");
    let helpers = "\nexport * as deep from \"./deep\";\nexport struct Slot {\n    n: int32;\n}\n";
    s.index_file_at(HELPERS_URI, helpers, Some("app"), "helpers/index.rut");
    let deep = "export struct Gem {\n    g: int32;\n}\n";
    let deep_uri = "file:///ws/app/helpers/deep.rut";
    s.index_file_at(deep_uri, deep, Some("app"), "helpers/deep.rut");
    // the specifier: the child file's top
    let hits = s.def_in(uri, doc, "@/helpers", 1, 1);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0]["uri"], HELPERS_URI);
    assert_eq!(pos_pair(&hits[0]["range"]["start"]), (0, 0));
    // the leaf: the walked path's decl
    let hits = s.def_in(uri, doc, "Gem;", 1, 0);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0]["uri"], deep_uri);
    assert_target(deep, &hits[0], "Gem {", 1, 3, "the leaf's ident");
}
}

// ---- the module matcher (the explicit name, then the derivation) ----

both_uri_shapes! {
#[test]
fn the_explicit_module_name_beats_the_path_derivation() {
    // a dep index named `matched` whose paths spell something else: the
    // explicit module is the WHOLE match — the path stem must NOT
    // match once the module is named
    let mut s = S::boot();
    s.index_file_at("file:///ws/gadgets/lib.rut", WIDGET_SRC, Some("matched"), "index.rut");
    let src = "import { Widget } from \"matched\";\nfunction main() -> nil {\n    let w = Widget::new();\n}\n";
    let hits = s.def_in("file:///t/main.rut", src, "= Widget::new();", 1, 2);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0]["uri"], "file:///ws/gadgets/lib.rut");
    // the same file never speaks for its path's segment
    let src = "import { Widget } from \"gadgets\";\nfunction main() -> nil {\n    let w = Widget::new();\n}\n";
    let hits = s.def_at("file:///t/main2.rut", src, "= Widget::new();", 1);
    assert!(hits.is_empty(), "{hits:?}");
}
}

#[test]
fn the_unnamed_fallback_stays_the_path_derivation() {
    // an unnamed workspace index: the path segment (stem stripped)
    // resolves — `…/gadgets/lib.rut` speaks for `gadgets`,
    // `…/bag.rut` for `bag`
    let mut s = S::boot();
    s.index_file(WIDGET_URI, WIDGET_SRC);
    s.index_file(
        "file:///ws/bag.rut",
        "export struct Bag {\n    n: int32;\n}\n",
    );
    let src = "import { Widget } from \"gadgets\";\nfunction main() -> nil {\n    let w = Widget::new();\n}\n";
    let hits = s.def_in("file:///t/main.rut", src, "= Widget::new();", 1, 2);
    assert_eq!(hits.len(), 1, "{hits:?}");
    let src =
        "import { Bag } from \"bag\";\nfunction main() -> nil {\n    let b = Bag::new();\n}\n";
    let hits = s.def_in("file:///t/main2.rut", src, "= Bag::new();", 1, 2);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0]["uri"], "file:///ws/bag.rut");
}

// ---- the stdlib dep lane ----

both_uri_shapes! {
#[test]
fn std_use_jumps_to_the_true_source_path() {
    // flow rides the dep lane: the repo's own source mounted as a
    // fixture through the scan lane, and F12 lands on the origin the
    // fixture serves — the TRUE rut/... path, not a label
    const FLOW: &str = include_str!("../../../pkgs/flow/rut/src/index.rut");
    let mut s = S::boot();
    s.index_file_at("rut/flow/src/index.rut", FLOW, Some("flow"), "index.rut");
    let src = "import { Flow } from \"flow\";\nfunction main() -> nil {\n    let f: Flow<int32> = Flow::new();\n}\n";
    let hits = s.def_in("file:///t/main.rut", src, "= Flow::new();", 1, 2);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0]["uri"], "rut/flow/src/index.rut");
    // the reported range is the declaring `Flow` ident in the REAL
    // source file (normalized like the server normalizes)
    let real = FLOW.replace("\r\n", "\n");
    {
        let want = byte_of(&real, "struct Flow", 1) + 7;
        assert_eq!(
            span_of(&real, &hits[0]),
            (want as usize, want as usize + 4),
            "the real source's ident"
        );
    }
    // the use-statement name resolves to the same target
    let hits = s.def_in("file:///t/main.rut", src, "{ Flow }", 1, 2);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0]["uri"], "rut/flow/src/index.rut");
    {
        let want = byte_of(&real, "struct Flow", 1) + 7;
        assert_eq!(
            span_of(&real, &hits[0]),
            (want as usize, want as usize + 4),
            "the real source's ident"
        );
    }
}
}

// ---- typeDefinition ----

#[test]
fn type_definition_from_a_binding() {
    let mut s = S::boot();
    let src = "struct Circle {\n    r: float64;\n}\nfunction go() -> float64 {\n    let c = Circle::new(1.0);\n    return c.r;\n}\n";
    let hits = s.typedef_in("file:///t/main.rut", src, "return c.r", 1, 7);
    assert_eq!(hits.len(), 1, "{hits:?}");
    {
        let want = byte_of(src, "struct Circle", 1) + 7;
        assert_eq!(
            span_of(src, &hits[0]),
            (want as usize, want as usize + 6),
            "the struct decl"
        );
    }
}

#[test]
fn type_definition_from_a_nullable_field_member() {
    let mut s = S::boot();
    let src = "struct Circle {\n    r: float64;\n}\nstruct Slot {\n    item: ?Circle;\n}\nfunction go(s: Slot) -> float64 {\n    return s.item.r;\n}\n";
    // `s.item` — the `?Circle` field's type head is `Circle`
    let hits = s.typedef_in("file:///t/main.rut", src, "s.item.r", 1, 2);
    assert_eq!(hits.len(), 1, "{hits:?}");
    {
        let want = byte_of(src, "struct Circle", 1) + 7;
        assert_eq!(
            span_of(src, &hits[0]),
            (want as usize, want as usize + 6),
            "the struct decl"
        );
    }
}

#[test]
fn type_definition_on_a_type_token_is_its_own_decl() {
    let mut s = S::boot();
    let src = "struct Circle {\n    r: float64;\n}\nfunction go() -> float64 {\n    let c = Circle::new(1.0);\n    return c.r;\n}\n";
    let hits = s.typedef_at("file:///t/main.rut", src, "Circle::new(1.0)", 1);
    assert_eq!(hits.len(), 1, "{hits:?}");
    {
        let want = byte_of(src, "struct Circle", 1) + 7;
        assert_eq!(
            span_of(src, &hits[0]),
            (want as usize, want as usize + 6),
            "the struct decl"
        );
    }
}

#[test]
fn misses_stay_misses() {
    // the store mirror rides the session, so the prelude jump below
    // answers (no env = no vouch = the target drops)
    let mut io = MemIo::default();
    common::put_core_tree(&mut io);
    let io = std::rc::Rc::new(io);
    let mut s = S::with_io(&io);
    // keywords and unknown names are empty; a PRIMITIVE's name has a
    // decl to jump to since the numerics re-spell (the widths declare
    // on their own bodies) — pinned below, not here
    let src = "offer function main() -> nil {\n}\n";
    let hits = s.def_at("file:///t/main.rut", src, "function", 1);
    assert!(hits.is_empty(), "{hits:?}");
    // `int32` names the integer primitive's own body now — the jump
    // lands on the declaring row in the vouched mirror
    let src = "offer function main() -> nil {\n    let x = int32::max(1);\n}\n";
    let hits = s.def_at("file:///t/main.rut", src, "int32::max", 1);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0]["uri"], ".rut/builtin/src/primitives.rut");
    const PRIMITIVES: &str = include_str!("../../../crates/rut-driver/builtin/src/primitives.rut");
    let real = PRIMITIVES.replace("\r\n", "\n");
    let want = byte_of(&real, "primitive int32 {", 1) + "primitive ".len() as u32;
    assert_eq!(
        span_of(&real, &hits[0]),
        (want as usize, want as usize + "int32".len()),
        "the primitive body's own name: {hits:?}"
    );
    let src = "offer function main() -> nil {\n    let x = mystery();\n}\n";
    let hits = s.def_at("file:///t/main.rut", src, "mystery", 1);
    assert!(hits.is_empty(), "{hits:?}");
}

#[test]
fn nan_definition_lands_on_the_declared_const() {
    // core's `NAN` is a real declared const now — `use builtin::{ NAN }`
    // jumps to the decl in the vouched mirror, not a synthetic row
    let mut io = MemIo::default();
    common::put_core_tree(&mut io);
    let io = std::rc::Rc::new(io);
    let mut s = S::with_io(&io);
    let src =
        "import { NAN } from \"builtin\";\noffer function main() -> nil {\n    let x = NAN;\n}\n";
    let hits = s.def_at("file:///t/main.rut", src, "NAN", 1);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0]["uri"], ".rut/builtin/src/codec.rut");
    const CODEC: &str = include_str!("../../../crates/rut-driver/builtin/src/codec.rut");
    let real = CODEC.replace("\r\n", "\n");
    let want = byte_of(&real, "export const NAN", 1) + "export const ".len() as u32;
    assert_eq!(
        span_of(&real, &hits[0]),
        (want as usize, want as usize + "NAN".len()),
        "the declared const's ident: {hits:?}"
    );
}

both_uri_shapes! {
#[test]
fn member_definition_gates_the_foreign_privates() {
    // the member-vis law on goto-def: a foreign struct's private field
    // is no jump (the compile refuses it — Act 1), the pub impl
    // method still jumps, and the doc's own private field still does
    let mut s = S::boot();
    s.index_file_at("file:///deps/http/index.rut", "export struct RequestBuilder {\nheaders: string;\n\npublic function build(self) -> int32 { return 0; }\n}\n\
         public function builder() -> RequestBuilder { return nil; }\n",
        Some("http"),
        "index.rut",
    );
    let src = "import { builder } from \"http\";\nfunction go() -> nil {\n    let b = builder();\n    b.headers;\n    b.build();\n}\n";
    let hits = s.def_in("file:///t/main.rut", src, "b.headers", 1, 2);
    assert!(
        hits.is_empty(),
        "a private foreign field is no jump: {hits:?}"
    );
    let hits = s.def_in("file:///t/main.rut", src, "b.build", 1, 2);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0]["uri"], "file:///deps/http/index.rut", "{hits:?}");

    let own =
        "struct C {\nhidden: int32;\n\nfunction read(self) -> int32 { return self.hidden; }\n}\n";
    let hits = s.def_in("file:///t/own.rut", own, "self.hidden", 1, 5);
    assert_eq!(hits.len(), 1, "own privates still jump: {hits:?}");
}
}

both_uri_shapes! {
#[test]
fn qualified_paths_resolve_through_the_module_lane() {
    // the qualified spelling is one of the two explicit forms of
    // file-scope access: `layout::span()` over an own namespace import
    // and `calc::math::sqrt` over a dep namespace import; an unbound
    // head is no jump, and the package's own name is no head (S7)
    let mut s = S::boot();
    let layout_src = "export * as grid from \"./grid\";\nexport function span() -> int32 { return 1; }\n";
    let grid_src = "export function cell() -> int32 { return 2; }\n";
    s.index_file_at("file:///ws/pkg/src/layout/index.rut", layout_src, Some("pkg"), "layout/index.rut");
    s.index_file_at("file:///ws/pkg/src/layout/grid.rut", grid_src, Some("pkg"), "layout/grid.rut");
    let doc = "\nimport * as layout from \"@/layout\";\noffer function main() -> int32 { return layout::span(); }\n";
    let uri = "file:///ws/pkg/src/index.rut";
    s.index_file_at(uri, doc, Some("pkg"), "index.rut");
    let hits = s.def_in(uri, doc, "layout::span()", 1, 9);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0]["uri"], "file:///ws/pkg/src/layout/index.rut");
    assert_target(
        layout_src,
        &hits[0],
        "span()",
        1,
        4,
        "the module's decl ident",
    );
    // the nested walk
    let nested = "\nimport * as layout from \"@/layout\";\noffer function main() -> int32 { return layout::grid::cell(); }\n";
    let hits = s.def_in(uri, nested, "layout::grid::cell", 1, 15);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0]["uri"], "file:///ws/pkg/src/layout/grid.rut");
    assert_target(
        grid_src,
        &hits[0],
        "cell()",
        1,
        4,
        "the deepest module's ident",
    );
    // the dep-bound namespace
    s.index_file_at("file:///deps/calc/src/index.rut", "export * as math from \"./math\";\n", Some("calc"), "index.rut");
    let math_src = "export function sqrt(x: float64) -> float64 { return x; }\n";
    s.index_file_at("file:///deps/calc/src/math.rut", math_src, Some("calc"), "math/index.rut");
    let calc_doc = "import * as calc from \"calc\";\nfunction go(x: float64) -> float64 {\n    return calc::math::sqrt(x);\n}\n";
    let hits = s.def_in("file:///t/main.rut", calc_doc, "calc::math::sqrt", 1, 12);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0]["uri"], "file:///deps/calc/src/math.rut");
    assert_target(
        math_src,
        &hits[0],
        "sqrt(x",
        1,
        4,
        "the use-bound module's ident",
    );
    // the package's own name is no head (S7)
    let pkgdoc = "\nimport * as layout from \"@/layout\";\noffer function main() -> int32 { return pkg::layout::span(); }\n";
    let hits = s.def_in(uri, pkgdoc, "pkg::layout::span", 1, 15);
    assert!(hits.is_empty(), "the package name is no path head: {hits:?}");
    // the negative: no binding → empty, never the flat sweep
    let ghost = "offer function main() -> int32 { return layout::span(); }\n";
    let hits = s.def_in("file:///t/ghost.rut", ghost, "layout::span()", 1, 9);
    assert!(
        hits.is_empty(),
        "an unbound qualified head is no jump: {hits:?}"
    );
}
}

both_uri_shapes! {
#[test]
fn pkg_rooted_dep_names_resolve() {
    // a dep's nested namespace rides an explicit namespace import:
    // `calc::math::sqrt` lands on the module's decl ident; a bare dep
    // name as a head is S7 (no jump); a private leaf never jumps
    let mut s = S::boot();
    let math_src = "export function sqrt(x: float64) -> float64 { return x; }\nexport const PI2: float64 = 6.28;\nfunction hidden() -> int32 { return 0; }\n";
    s.index_file_at("file:///deps/calc/src/index.rut", "export * as math from \"./math\";\n", Some("calc"), "index.rut");
    s.index_file_at("file:///deps/calc/src/math.rut", math_src, Some("calc"), "math/index.rut");
    let uri = "file:///t/main.rut";
    // the bare dep name roots nothing
    let bare = "offer function main() -> float64 {\n    return calc::math::sqrt(4.0);\n}\n";
    let hits = s.def_in(uri, bare, "calc::math::sqrt", 1, 12);
    assert!(hits.is_empty(), "a bare dep head is S7: {hits:?}");
    // the explicit namespace import resolves the nested module
    let doc = "import * as calc from \"calc\";\noffer function main() -> float64 {\n    return calc::math::sqrt(4.0);\n}\n";
    let hits = s.def_in(uri, doc, "calc::math::sqrt", 1, 12);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0]["uri"], "file:///deps/calc/src/math.rut");
    assert_target(math_src, &hits[0], "sqrt(x", 1, 4, "the dep module's ident");

    // a non-pub leaf is no jump
    let doc3 = "import * as calc from \"calc\";\noffer function main() -> int32 {\n    return calc::math::hidden();\n}\n";
    let hits = s.def_in(uri, doc3, "calc::math::hidden", 1, 12);
    assert!(hits.is_empty(), "a non-pub leaf is no jump: {hits:?}");
    // a flat dep likewise needs its import
    s.index_file_at("file:///deps/flat/src/lib.rut", "export function top() -> int32 { return 10; }\n", Some("flatdep"), "index.rut");
    let flatdoc = "offer function main() -> int32 {\n    return flatdep::top();\n}\n";
    let hits = s.def_in("file:///t/flat.rut", flatdoc, "flatdep::top", 1, 10);
    assert!(hits.is_empty(), "a bare flat dep head is S7: {hits:?}");
    let flatdoc = "import * as flatdep from \"flatdep\";\noffer function main() -> int32 {\n    return flatdep::top();\n}\n";
    let hits = s.def_in("file:///t/flat.rut", flatdoc, "flatdep::top", 1, 10);
    assert_eq!(hits.len(), 1, "{hits:?}");
}
}

both_uri_shapes! {
#[test]
fn qualified_annotation_receiver_resolves_members() {
    // the member face of the receiver-inference law: the annotated
    // qualified shape's `.bump` jumps to exactly the module's impl fn
    let mut s = S::boot();
    let m_src = "export struct Counter {\n    n: int32;\n\n    public function bump(self) -> int32 { return self.n + 1; }\n}\nexport function mk(n: int32) -> Counter { return Counter { n: n }; }\n";
    s.index_file_at("file:///ws/pkg/src/m.rut", m_src, Some("pkg"), "m/index.rut");
    let doc = "\nimport * as m from \"@/m\";\noffer function main() -> int32 {\n    let c: m::Counter = m::mk(41);\n    return c.bump();\n}\n";
    let uri = "file:///ws/pkg/src/index.rut";
    s.index_file_at(uri, doc, Some("pkg"), "index.rut");
    let hits = s.def_in(uri, doc, "c.bump();", 1, 2);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0]["uri"], "file:///ws/pkg/src/m.rut");
    assert_target(m_src, &hits[0], "bump(self)", 1, 4, "the module's impl fn");

}
}

// ---- round 4: the rut-new layout — the root landing and the
//      intra-package use edge, through the extension's own mounts ----

/// one jump target: `uri`, and exactly the DECLARED NAME's span (the
/// last non-keyword word of `needle`) over the TARGET file's own text
fn assert_jump(hits: &[Value], uri: &str, target: &str, needle: &str, occ: usize, what: &str) {
    assert_eq!(hits.len(), 1, "{what}: one target, exactly: {hits:?}");
    assert_eq!(hits[0]["uri"], uri, "{what}: {}", hits[0]["uri"]);
    const KW: [&str; 7] = ["pub", "function", "let", "struct", "mod", "struct", "pkg"];
    let (off, len) = needle
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .filter(|w| !w.is_empty())
        .filter(|w| !KW.contains(w))
        .map(|w| (needle.rfind(w).expect("the word is in the needle"), w.len()))
        .next_back()
        .expect("the needle names a declaration");
    let want = byte_of(target, needle, occ) as usize + off;
    assert_eq!(
        span_of(target, &hits[0]),
        (want, want + len),
        "{what}: the declared name: {hits:?}"
    );
}

both_uri_shapes! {
    #[test]
    fn the_own_pkg_head_from_a_child_jumps_into_the_root_module() {
        // the root namespace import names the root module; the
        // package's own item rides its specifier, and a private import
        // of the root is no namespace child
        let (mut s, _io) = rut_new::boot();
        let uri = rut_new::at("src/child/index.rut");
        let root = rut_new::at("src/index.rut");
        let hits = s.def_in(&uri, "import * as app from \"@\";\nfunction k() -> int32 { return app::LIMIT; }\n", "app::LIMIT", 1, 5);
        assert_jump(&hits, &root, rut_new::ROOT, "export const LIMIT", 1, "the root's const");
        let hits = s.def_in(
            &uri,
            "import * as m from \"@/m\";\nfunction k() -> int32 { return m::mk(41).bump(); }\n",
            "m::mk",
            1,
            3,
        );
        assert_jump(
            &hits,
            &rut_new::at("src/m/index.rut"),
            rut_new::M,
            "export function mk(",
            1,
            "the module behind the head",
        );
        // a private import of the root is no namespace child
        let hits = s.def_in(
            &uri,
            "import * as app from \"@\";\nfunction k() -> int32 { return app::m::mk(41).bump(); }\n",
            "app::m::mk",
            1,
            6,
        );
        assert!(hits.is_empty(), "a private root import is no namespace child: {hits:?}");
        // the root specifier opens the root file top
        let hits = s.def_in(
            &uri,
            "import * as app from \"@\";\nfunction k() -> int32 { return app::LIMIT; }\n",
            "\"@\"",
            1,
            1,
        );
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert_eq!(hits[0]["uri"], root, "{hits:?}");
        assert_eq!(pos_pair(&hits[0]["range"]["start"]), (0, 0), "{hits:?}");
}
}

both_uri_shapes! {
    #[test]
    fn a_root_declared_edge_used_from_a_child_jumps() {
        // the child's own namespace import walks to the leaf; head and
        // middle segments open their modules; re-export rows walk to
        // the declaring file; private leaves jump nowhere
        let (mut s, _io) = rut_new::boot();
        let uri = rut_new::at("src/child/index.rut");
        let m = rut_new::at("src/m/index.rut");
        let hits = s.def_in(&uri, "import * as m from \"@/m\";\nfunction k() -> int32 { return m::mk(41).bump(); }\n", "m::mk", 1, 3);
        assert_jump(&hits, &m, rut_new::M, "export function mk(", 1, "the leaf");
        // the nested module, and the segments that name modules
        let src = "import * as m from \"@/m\";\nfunction k() -> int32 { return m::grid::cell(); }\n";
        let hits = s.def_in(&uri, src, "m::grid::cell", 1, 9);
        assert_jump(
            &hits,
            &rut_new::at("src/m/grid/index.rut"),
            rut_new::GRID,
            "export function cell(",
            1,
            "the nested leaf",
        );
        // ... from a grandchild, and the ancestor itself through the
        // root's child import
        let sub = rut_new::at("src/child/sub/index.rut");
        s.analyze(&uri, rut_new::CHILD_HEAD);
        assert_jump(
            &s.def_in(&sub, "import * as m from \"@/m\";\nfunction k() -> int32 { return m::mk(41).bump(); }\n", "m::mk", 1, 3),
            &m,
            rut_new::M,
            "export function mk(",
            1,
            "the root's edge from a grandchild",
        );
        assert_jump(
            &s.def_in(&sub, "import * as child from \"@/child\";\nfunction k() -> int32 { return child::kid(); }\n", "child::kid", 1, 8),
            &rut_new::at("src/child/index.rut"),
            rut_new::CHILD_HEAD,
            "export function kid(",
            1,
            "the ancestor itself",
        );
        // a private leaf jumps nowhere; the re-export row (`m::G`) is a
        // reached declaration in grid
        let hits = s.def_in(&uri, "import * as m from \"@/m\";\nfunction k() -> int32 { return m::secret(); }\n", "m::secret", 1, 3);
        assert!(hits.is_empty(), "[m::secret]: {hits:?}");
        let hits = s.def_in(&uri, "import * as m from \"@/m\";\nfunction k() -> int32 { return m::G; }\n", "m::G", 1, 3);
        assert_jump(
            &hits,
            &rut_new::at("src/m/grid/index.rut"),
            rut_new::GRID,
            "export const G",
            1,
            "the re-export row's target",
        );
}
}

both_uri_shapes! {
    #[test]
    fn an_intra_package_use_edge_jumps_through_the_module_lane() {
        // the file scope's import bindings answer the doc's own-package
        // edges: the call site AND the clause leaf, for a fn, a type, a
        // module const, a nested namespace path, and the root specifier
        let (mut s, _io) = rut_new::boot();
        let uri = rut_new::at("src/child/index.rut");
        let m = rut_new::at("src/m/index.rut");
        let grid = rut_new::at("src/m/grid/index.rut");
        let root = rut_new::at("src/index.rut");
        let src = "import { mk } from \"@/m\";\nfunction k() -> int32 { return mk(41).bump(); }\n";
        assert_jump(&s.def_in(&uri, src, "mk(41)", 1, 0), &m, rut_new::M, "export function mk(", 1, "the call site");
        assert_jump(&s.def_in(&uri, src, "{ mk }", 1, 2), &m, rut_new::M, "export function mk(", 1, "the clause leaf");
        let src = "import { Counter } from \"@/m\";\nfunction k(c: Counter) -> int32 { return c.bump(); }\n";
        assert_jump(
            &s.def_in(&uri, src, "c: Counter", 1, 3),
            &m,
            rut_new::M,
            "export struct Counter",
            1,
            "the type at the annotation",
        );
        assert_jump(&s.def_in(&uri, src, "{ Counter }", 1, 2), &m, rut_new::M, "export struct Counter", 1, "the type's leaf");
        let src = "import { STEP } from \"@/m\";\nfunction k() -> int32 { return STEP; }\n";
        assert_jump(&s.def_in(&uri, src, "return STEP", 1, 7), &m, rut_new::M, "export const STEP", 1, "the module const");
        let src = "import * as m from \"@/m\";\nfunction k() -> int32 { return m::grid::cell(); }\n";
        assert_jump(&s.def_in(&uri, src, "cell()", 1, 0), &grid, rut_new::GRID, "export function cell(", 1, "the nested path's leaf");
        let src = "import { LIMIT } from \"@\";\nfunction k() -> int32 { return LIMIT; }\n";
        assert_jump(
            &s.def_in(&uri, src, "return LIMIT", 1, 7),
            &root,
            rut_new::ROOT,
            "export const LIMIT",
            1,
            "the root specifier's leaf",
        );
}
}

both_uri_shapes! {
    #[test]
    fn a_use_leaf_the_compiler_refuses_jumps_nowhere() {
        // each import the compiler refuses — a private of the module,
        // a private nested leaf, an unexported dep leaf: no jump at the
        // call site and none on the clause leaf
        let (mut s, _io) = rut_new::boot();
        let uri = rut_new::at("src/child/index.rut");
        for (src, needles) in [
            ("import { secret } from \"@/m\";\nfunction k() -> int32 { return secret(); }\n", vec![("secret()", 0), ("{ secret }", 2)]),
            ("import { grid } from \"@/m\";\nfunction k() -> int32 { return 0; }\n", vec![("{ grid }", 2)]),
            ("import * as m from \"@/m\";\nfunction k() -> int32 { return m::secret(); }\n", vec![("m::secret", 3)]),
            ("import { hidden } from \"calc\";\nfunction k() -> int32 { return 0; }\n", vec![("{ hidden }", 2)]),
            ("import { cell } from \"calc\";\nfunction k() -> int32 { return 0; }\n", vec![("{ cell }", 2)]),
        ] {
            for (needle, off) in needles {
                let hits = s.def_in(&uri, src, needle, 1, off);
                assert!(hits.is_empty(), "[{src:?} @ {needle:?}] a refused leaf: {hits:?}");
            }
        }
}
}

both_uri_shapes! {
    #[test]
    fn a_re_exported_leaf_and_its_qualified_spelling_jump_to_the_declaration() {
        // the own lane's `pub use` row NAMES its target: `m` re-exports
        // `grid::G`, so the leaf (`use m::{ G }`), its spelling on the
        // use line, and the qualified spelling (`m::G`) all jump to
        // the DECLARATION in grid — one walk, one answer.
        let (mut s, _io) = rut_new::boot();
        let uri = rut_new::at("src/child/index.rut");
        let grid = rut_new::at("src/m/grid/index.rut");
        let leaf = "import { G } from \"@/m\";\nfunction k() -> int32 { return G; }\n";
        assert_jump(
            &s.def_in(&uri, leaf, "return G", 1, 7),
            &grid,
            rut_new::GRID,
            "export const G",
            1,
            "the re-exported leaf's use site",
        );
        assert_jump(
            &s.def_in(&uri, leaf, "{ G }", 1, 2),
            &grid,
            rut_new::GRID,
            "export const G",
            1,
            "the leaf's spelling",
        );
        let qualified = "import * as m from \"@/m\";\nfunction k() -> int32 { return m::G; }\n";
        assert_jump(
            &s.def_in(&uri, qualified, "m::G", 1, 3),
            &grid,
            rut_new::GRID,
            "export const G",
            1,
            "the qualified spelling",
        );
    }
}

both_uri_shapes! {
    #[test]
    fn a_twice_bound_name_jumps_nowhere() {
        // the one-name shape — every registry kind of it: a use site
        // of a name the file binds TWICE by distinct bindings jumps
        // NOWHERE (never a pick between the bindings; the hover lists
        // the candidates), and every decl SITE stays exact (itself)
        let (mut s, _io) = rut_new::boot();
        let uri = rut_new::at("src/child/index.rut");
        // two use leaves of one name (same-named decls in two
        // packages are legal; the second leaf refuses)
        let math = format!(
            "{}export function mk(n: int32) -> Calc {{ return Calc {{ d: n }}; }}\n",
            rut_new::CALC_MATH
        );
        s.index_file_at(&rut_new::calc("src/math/index.rut"), &math, Some("calc"), "math/index.rut");
        let src = "import { mk } from \"@/m\";\nimport { mk } from \"calc\";\nfunction k() -> int32 { return mk(41).bump(); }\n";
        for (needle, occ) in [("mk(41)", 1), ("{ mk }", 1), ("{ mk }", 2)] {
            let off = if needle == "mk(41)" { 0 } else { 2 };
            let hits = s.def_in(&uri, src, needle, occ, off);
            assert!(hits.is_empty(), "[{needle} #{occ}] a twice-bound name: {hits:?}");
        }
        // an own decl beside a leaf
        let src = "import { mk } from \"@/m\";\nfunction mk(n: int32) -> int32 { return n; }\nfunction k() -> int32 { return mk(41); }\n";
        assert!(
            s.def_in(&uri, src, "mk(41)", 1, 0).is_empty(),
            "an own decl beside a leaf: {:?}",
            s.def_in(&uri, src, "mk(41)", 1, 0)
        );
        let hits = s.def_in(&uri, src, "function mk(", 1, 9);
        assert_eq!(hits.len(), 1, "the decl itself: {hits:?}");
        assert_target(src, &hits[0], "mk", 2, 2, "the decl site is exact");
        // two own decls — a fn and a struct
        let src = "function mk(n: int32) -> int32 { return n; }\nstruct mk {\n    n: int32,\n}\nfunction k() -> int32 { return mk(41); }\n";
        assert!(
            s.def_in(&uri, src, "mk(41)", 1, 0).is_empty(),
            "two own decls: {:?}",
            s.def_in(&uri, src, "mk(41)", 1, 0)
        );
        let hits = s.def_in(&uri, src, "function mk(", 1, 9);
        assert_target(src, &hits[0], "mk", 1, 2, "the fn's own site");
        let hits = s.def_in(&uri, src, "struct mk", 1, 7);
        assert_eq!(hits.len(), 1, "the struct's own site: {hits:?}");
        assert_target(src, &hits[0], "mk", 2, 2, "the struct's own site");
        // a type beside a leaf: the type's own site is itself, a
        // spelling of the name (typeDefinition too) jumps nowhere
        let src = "struct Counter {\n    n: int32,\n}\nimport { Counter } from \"@/m\";\nfunction k(c: Counter) -> int32 { return c.bump(); }\n";
        let hits = s.def_in(&uri, src, "struct Counter", 1, 7);
        assert_eq!(hits.len(), 1, "the type's own site: {hits:?}");
        assert_target(src, &hits[0], "Counter", 1, 7, "the type's own site is exact");
        assert!(s.def_in(&uri, src, "c: Counter", 1, 3).is_empty(), "a use site: ");
        assert!(s.typedef_in(&uri, src, "c: Counter", 1, 3).is_empty(), "typeDefinition never picks either");
        assert!(s.typedef_in(&uri, src, "{ Counter }", 1, 2).is_empty(), "the leaf too");
        let hits = s.typedef_in(&uri, src, "struct Counter", 1, 7);
        assert_target(src, &hits[0], "Counter", 1, 7, "typeDefinition at the type's own site");
    }
}

both_uri_shapes! {
    #[test]
    fn members_are_silent_when_the_annotations_candidates_differ() {
        // an own `struct Counter` beside a `use m::{ Counter }` leaf:
        // the file binds the name twice by DISTINCT declarations, so
        // the annotation's candidates differ — the asking file's own
        // declaration is a candidate like any other, and no member
        // picks between them (hover, definition, completion alike)
        let (mut s, _io) = rut_new::boot();
        let uri = rut_new::at("src/child/index.rut");
        let src = "struct Counter {\n    n: int32,\n}\nimport { Counter } from \"@/m\";\nfunction k(c: Counter) -> int32 { return c.bump(); }\n";
        let hits = s.def_in(&uri, src, "c.bump", 1, 2);
        assert!(hits.is_empty(), "no pick between the candidates: {hits:?}");
        let h = s.hover_in(&uri, src, "c.bump", 1, 2);
        assert!(no_hover(&h), "no member hover: {h}");
        let items = s.complete_at(&uri, src, "c.", 1);
        assert!(
            !offers(&items, "bump"),
            "no member row: {:?}",
            labels(&items)
        );
    }
}

both_uri_shapes! {
    #[test]
    fn the_receiver_family_behind_a_root_declared_edge_jumps() {
        // the annotated, the inferred, the chained, and the field-typed
        // receiver — the member's decl, through the lane
        let (mut s, _io) = rut_new::boot();
        let uri = rut_new::at("src/child/index.rut");
        let m = rut_new::at("src/m/index.rut");
        for src in [
            "import * as m from \"@/m\";\nfunction k() -> int32 { let c: m::Counter = m::mk(41); return c.bump(); }\n",
            "import * as m from \"@/m\";\nfunction k() -> int32 { let c = m::mk(41); return c.bump(); }\n",
            "import * as m from \"@/m\";\nfunction k() -> int32 { return m::mk(41).bump(); }\n",
            "import * as m from \"@/m\";\nstruct Holder { c: m::Counter }\nfunction k() -> int32 { let h = Holder { c: m::mk(1) }; return h.c.bump(); }\n",
        ] {
            assert_jump(&s.def_in(&uri, src, ".bump()", 1, 1), &m, rut_new::M, "public function bump(", 1, "the member");
        }
    }
}

both_uri_shapes! {
    #[test]
    fn a_dep_roots_own_member_jumps_nowhere() {
        // a bare dep name as a path head is S7 (no jump); through the
        // explicit namespace import the tree path answers the decl
        let (mut s, _io) = rut_new::boot();
        let uri = rut_new::at("src/child/index.rut");
        let hits = s.def_in(&uri, "function k() -> int32 { return calc::ctop(); }\n", "calc::ctop", 1, 6);
        assert!(hits.is_empty(), "the dep head needs its import: {hits:?}");
        let hits = s.def_in(
            &uri,
            "import * as calc from \"calc\";\nfunction k() -> int32 { return calc::math::cmk(1).deg(); }\n",
            "calc::math::cmk",
            1,
            12,
        );
        assert_jump(
            &hits,
            &rut_new::calc_uri("src/math/index.rut"),
            rut_new::CALC_MATH,
            "export function cmk(",
            1,
            "the tree path answers",
        );
    }
}

both_uri_shapes! {
    #[test]
    fn a_module_leaf_use_opens_the_module() {
        // `use calc::{ math }` — the leaf names a module: its file top
        let (mut s, _io) = rut_new::boot();
        let uri = rut_new::at("src/child/index.rut");
        let src = "import * as calc from \"calc\";\nfunction k() -> int32 { return calc::math::cmk(1).deg(); }\n";
        let hits = s.def_in(&uri, src, "\"calc\"", 1, 1);
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert_eq!(hits[0]["uri"], rut_new::calc_uri("src/index.rut"), "{hits:?}");
        let hits = s.def_in(&uri, src, "cmk(1)", 1, 0);
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert_eq!(hits[0]["uri"], rut_new::calc_uri("src/math/index.rut"), "{hits:?}");
    }
}

both_uri_shapes! {
    #[test]
    fn two_lanes_mounting_one_file_answer_one_target() {
        // the indexer's stamp and the walk's rooted string are ONE
        // file in the store — a jump is never doubled
        let (mut s, _io) = rut_new::boot();
        let uri = rut_new::at("src/child/index.rut");
        let src = "import * as m from \"@/m\";\nfunction k() -> int32 { return m::mk(41).bump(); }\n";
        assert_jump(
            &s.def_in(&uri, src, "m::mk", 1, 3),
            &rut_new::at("src/m/index.rut"),
            rut_new::M,
            "export function mk(",
            1,
            "one target for the twice-mounted file",
        );
        let src = "import { LIMIT } from \"@\";\nfunction k() -> int32 { return LIMIT; }\n";
        assert_jump(
            &s.def_in(&uri, src, "return LIMIT", 1, 7),
            &rut_new::at("src/index.rut"),
            rut_new::ROOT,
            "export const LIMIT",
            1,
            "the root, once",
        );
    }
}

#[test]
fn definition_at_a_tail_s_end_byte_still_rides_the_tail() {
    // DELTA (Act 4 — the classification probes one node back at the
    // same caret): the byte after a qualified tail's last char sits in
    // the statement's own span, so the base tree's probe answered
    // nothing there (RED on base: `[]`); the caret is still ON the
    // tail — the member law answers it, like every mid-tail byte.
    let mut s = S::boot();
    let uri = "file:///t/main.rut";
    let src =
        "enum Color { Red, Green }\noffer function main() -> nil {\n    let c = Color::Red;\n}\n";
    let hits = s.def_in(uri, src, "Color::Red", 1, 10);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0]["uri"], uri, "{hits:?}");
    // the enum member's own decl site (line 0, `Red` after `{ `)
    assert_eq!(pos_pair(&hits[0]["range"]["start"]), (0, 13), "{hits:?}");
}

#[test]
fn fn_use_caret_past_the_name_still_answers_the_fn() {
    // END-OF-NAME CARET (Act 4 review): the caret one byte past a
    // callee's last character — `helper(|)` — rides the callee: hover
    // renders it, definition jumps to it, references count it. The
    // base probe answered null/[]/[] there (the byte's node was the
    // enclosing stmt).
    let mut s = S::boot();
    let uri = "file:///t/main.rut";
    let src = "function helper() -> int32 {\n    return 1;\n}\noffer function main() -> nil {\n    let x = helper();\n}\n";
    s.analyze(uri, src);
    // the caret past the use-site `helper` (the `(` that follows)
    let (l, c) = S::pos_at_byte(src, byte_of(src, "helper", 2) + 6);
    let md = markdown(s.hover_pos(uri, l, c));
    assert!(
        md.contains("function helper() -> int32") && md.contains("main.rut:1"),
        "{md}"
    );
    let hits = s.def_pos(uri, l, c);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(pos_pair(&hits[0]["range"]["start"]), (0, 9), "{hits:?}");
    let refs = s.refs_pos(uri, (l, c), true);
    assert_eq!(refs.len(), 2, "{refs:?}");
    assert_eq!(pos_pair(&refs[0]["range"]["start"]), (0, 9), "{refs:?}");
    assert_eq!(pos_pair(&refs[1]["range"]["start"]), (4, 12), "{refs:?}");
}

#[test]
fn local_use_caret_past_the_name_still_answers_the_binding() {
    // END-OF-NAME CARET (Act 4 review): the caret one byte past a
    // local's last character — `return n|;` — rides the binding:
    // hover renders the parameter, definition jumps to its decl,
    // references count it. The base probe answered null/[]/[] there.
    let mut s = S::boot();
    let uri = "file:///t/main.rut";
    let src = "function go(n: int32) -> int32 {\n    return n;\n}\n";
    s.analyze(uri, src);
    // the caret past the returned `n` (the `;` that follows)
    let (l, c) = S::pos_at_byte(src, byte_of(src, "return n", 1) + 8);
    let md = markdown(s.hover_pos(uri, l, c));
    assert!(md.contains("n: int32") && md.contains("parameter"), "{md}");
    let hits = s.def_pos(uri, l, c);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(pos_pair(&hits[0]["range"]["start"]), (0, 12), "{hits:?}");
    let refs = s.refs_pos(uri, (l, c), true);
    assert_eq!(refs.len(), 2, "{refs:?}");
    assert_eq!(pos_pair(&refs[0]["range"]["start"]), (0, 12), "{refs:?}");
    assert_eq!(pos_pair(&refs[1]["range"]["start"]), (1, 11), "{refs:?}");
}

#[test]
fn receiver_caret_at_the_dot_answers_the_receiver() {
    // END-OF-NAME CARET (Act 4 review): the dot that ends a receiver
    // sits at the receiver's own end byte — `p.|bump()` — and the
    // caret reads the RECEIVER (the single-segment Name arm carries
    // no position check of its own): hover renders the binding,
    // definition jumps to its decl, references count it,
    // typeDefinition names the receiver's type. The base probe
    // answered null/[]/[]/[] there.
    let mut s = S::boot();
    let uri = "file:///t/main.rut";
    let src = "struct Box2 {\n    n: int32;\n\n    function bump(self) -> int32 { return self.n; }\n}\nfunction go() -> int32 {\n    let p = Box2 { n: 1 };\n    return p.bump();\n}\n";
    s.analyze(uri, src);
    // the caret at `p`'s end byte — the DOT itself
    let (l, c) = S::pos_at_byte(src, byte_of(src, "p.bump", 1) + 1);
    let md = markdown(s.hover_pos(uri, l, c));
    assert!(md.contains("let p: Box2"), "{md}");
    let hits = s.def_pos(uri, l, c);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(pos_pair(&hits[0]["range"]["start"]), (6, 8), "{hits:?}");
    let refs = s.refs_pos(uri, (l, c), true);
    assert_eq!(refs.len(), 2, "{refs:?}");
    assert_eq!(pos_pair(&refs[0]["range"]["start"]), (6, 8), "{refs:?}");
    assert_eq!(pos_pair(&refs[1]["range"]["start"]), (7, 11), "{refs:?}");
    let tys = s.typedef_in(uri, src, "p.bump", 1, 1);
    assert_eq!(tys.len(), 1, "{tys:?}");
    assert_eq!(pos_pair(&tys[0]["range"]["start"]), (0, 7), "{tys:?}");
}

both_uri_shapes! {
#[test]
fn struct_lit_tail_caret_past_the_name_typedefs_the_type() {
    // END-OF-NAME CARET (Act 4 review): the caret one byte past a
    // struct-literal's qualified tail — `gadgets::Widget| { .. }` —
    // rides the tail: typeDefinition names the type. The base probe
    // answered [] there.
    let mut s = S::boot();
    s.index_file_at(WIDGET_URI, WIDGET_SRC, Some("gadgets"), "index.rut");
    let uri = "file:///t/main.rut";
    let src = "import { Widget } from \"gadgets\";\noffer function main() -> nil {\n    let w = gadgets::Widget { id: 1 };\n}\n";
    s.analyze(uri, src);
    // the caret past the literal's tail (the ` {` that follows)
    let (l, c) = S::pos_at_byte(src, byte_of(src, "gadgets::Widget", 1) + 15);
    let tys = s.typedef_pos(uri, l, c);
    assert_eq!(tys.len(), 1, "{tys:?}");
    assert_eq!(tys[0]["uri"], WIDGET_URI, "{tys:?}");
    assert_eq!(pos_pair(&tys[0]["range"]["start"]), (0, 14), "{tys:?}");
}
}

both_uri_shapes! {
#[test]
fn a_re_exported_name_across_packages_jumps_to_the_declaration() {
    // law 3: a `pub use` of a DEPENDENCY name is a surface row of the
    // re-exporter. The consumer's `use mid::{ helper }` binds it, so
    // both the call site and the use leaf jump to the DECLARING
    // package's declaration (the same answer the compiler's binding
    // lands on), flat and through a walked module.
    const UTIL_SRC: &str = "export function helper() -> int32 { return 3; }\n";
    let mut s = S::boot();
    s.index_file_at("file:///deps/util/src/index.rut", UTIL_SRC, Some("util"), "index.rut");
    s.index_file_at("file:///deps/mid/src/index.rut", "export * as sub from \"./sub\";\nexport { helper } from \"util\";\n", Some("mid"), "index.rut");
    s.index_file_at("file:///deps/mid/src/sub/index.rut", "export { helper } from \"util\";\n", Some("mid"), "sub/index.rut");
    let uri = "file:///t/main.rut";
    // the flat leaf: the call site and the leaf both land in util
    let flat = "import { helper } from \"mid\";\nfunction k() -> int32 { return helper(); }\n";
    assert_jump(
        &s.def_in(uri, flat, "return helper", 1, 7),
        "file:///deps/util/src/index.rut",
        UTIL_SRC,
        "export function helper",
        1,
        "the flat leaf's call site",
    );
    assert_jump(
        &s.def_in(uri, flat, "{ helper }", 1, 2),
        "file:///deps/util/src/index.rut",
        UTIL_SRC,
        "export function helper",
        1,
        "the flat leaf's spelling",
    );
    // the walked module's column
    let walked = "import { helper } from \"mid\";\nfunction k() -> int32 { return helper(); }\n";
    assert_jump(
        &s.def_in(uri, walked, "return helper", 1, 7),
        "file:///deps/util/src/index.rut",
        UTIL_SRC,
        "export function helper",
        1,
        "the walked leaf's call site",
    );
}
}

#[test]
fn an_own_module_reexport_of_a_dependency_name_jumps_across() {
    // law 3's own-lane hand-off: `b` (a module of app) re-exports a
    // DEPENDENCY's name; the root's `use b::{ helper }` binds the
    // dependency's surface row, so the jump lands on util's decl — the
    // same answer the compiler's synthetic surface binding lands on.
    const UTIL_SRC: &str = "export function helper() -> int32 { return 3; }\n";
    let mut s = S::boot();
    s.index_file_at(
        "file:///deps/util/src/index.rut",
        UTIL_SRC,
        Some("util"),
        "index.rut",
    );
    let root = "file:///deps/app/index.rut";
    let src = "\nimport { helper } from \"@/b\";\nimport * as b from \"@/b\";\nfunction k() -> int32 { return helper(); }\n";
    s.index_file_at(root, src, Some("app"), "index.rut");
    s.index_file_at(
        "file:///deps/app/b.rut",
        "export { helper } from \"util\";\n",
        Some("app"),
        "b/index.rut",
    );
    assert_jump(
        &s.def_in(root, src, "return helper", 1, 7),
        "file:///deps/util/src/index.rut",
        UTIL_SRC,
        "export function helper",
        1,
        "the own-lane foreign edge's call site",
    );
    assert_jump(
        &s.def_in(root, src, "{ helper }", 1, 2),
        "file:///deps/util/src/index.rut",
        UTIL_SRC,
        "export function helper",
        1,
        "the leaf's spelling",
    );
}

both_uri_shapes! {
#[test]
fn a_package_private_re_export_across_packages_jumps_nowhere() {
    // HIGH 2's mirror: only a full `pub use` crosses a package
    // boundary. A `pub(pkg)` re-export stays inside its package (law
    // 2's edge), so a foreign consumer's leaf binds nothing — the same
    // answer the compiler's must-bind gives ("mark it `pub`").
    const UTIL_SRC: &str = "export function helper() -> int32 { return 3; }\n";
    let mut s = S::boot();
    s.index_file_at("file:///deps/util/src/index.rut", UTIL_SRC, Some("util"), "index.rut");
    s.index_file_at("file:///deps/mid/src/index.rut", "export(pkg) { helper } from \"util\";\n", Some("mid"), "index.rut");
    let uri = "file:///t/main.rut";
    let src = "import { helper } from \"mid\";\nfunction k() -> int32 { return helper(); }\n";
    assert!(
        s.def_in(uri, src, "return helper", 1, 7).is_empty(),
        "a package-private re-export crosses no package boundary"
    );
    assert!(
        s.def_in(uri, src, "{ helper }", 1, 2).is_empty(),
        "the leaf's spelling binds nothing either"
    );
}
}

// ---- phase 6 task A: one declaration or nothing (F40) ----

both_uri_shapes! {
#[test]
fn a_deps_module_const_jumps_nowhere() {
    // law 6 / F40's definition face: the compiler refuses a module const
    // across packages, so go-to-definition lands nowhere —
    // while the same module's `pub` fn (the control) does land
    let (mut s, _io) = rut_new::boot();
    let uri = rut_new::at("src/child/index.rut");
    // a root leaf import of a nested module's const is refused; a
    // namespace path resolves the nested module's exported fn
    let src = "import { CPI } from \"calc\";\nfunction k() -> float64 { return CPI; }\n";
    let hits = s.def_in(&uri, src, "CPI", 2, 0);
    assert!(hits.is_empty(), "a root leaf import of a nested const misses: {hits:?}");
    let src = "import * as calc from \"calc\";\nfunction k() -> int32 { return calc::math::cmk(1).deg(); }\n";
    let hits = s.def_in(&uri, src, "calc::math::cmk", 1, 12);
    assert_eq!(hits.len(), 1, "a dep's export function lands: {hits:?}");
}
}

#[test]
fn a_failed_let_init_still_jumps_to_the_let() {
    // `let x = ;` — the rung keeps its node and its row (whose init IS
    // the Error slot the tree pins); a use after the broken
    // initializer still jumps to the declaring ident
    let mut s = S::boot();
    let src = "function f() -> nil { let x = ; return x; }\n";
    let uri = "file:///t/main.rut";
    let hits = s.def_in(uri, src, "return x", 1, 7);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_target(src, &hits[0], "x = ;", 1, 1, "the rung's declaring ident");
}

#[test]
fn destructured_let_rhs_reads_the_outer_names() {
    // a destructured let is visible only after its initializer: the
    // second tuple's RHS reads the OUTER a and b, the return reads the
    // inner ones
    let mut s = S::boot();
    let src = "function go() -> int32 {\n    let (a, b) = (1, 2);\n    let (a, b) = (a, b);\n    return a + b;\n}\n";
    let uri = "file:///t/main.rut";
    let hits = s.def_in(uri, src, "(a, b)", 3, 1);
    assert_eq!(hits.len(), 1, "the RHS a: {hits:?}");
    assert_target(src, &hits[0], "a, b) = (1", 1, 1, "the outer a");
    let hits = s.def_in(uri, src, "(a, b)", 3, 4);
    assert_eq!(hits.len(), 1, "the RHS b: {hits:?}");
    assert_target(src, &hits[0], "b) = (1, 2)", 1, 1, "the outer b");
    let hits = s.def_in(uri, src, "return a + b", 1, 7);
    assert_eq!(hits.len(), 1, "the return a: {hits:?}");
    assert_target(src, &hits[0], "a, b) = (a", 1, 1, "the inner a");
}

#[test]
fn a_for_c_counter_rules_its_loop() {
    // the counter is invisible in its own initializer, owns cond,
    // update and body, and the outer binding resumes after the loop
    let mut s = S::boot();
    let src = "function go() -> int32 {\n    let i = 10;\n    for (let i = i - 1; i > 0; i -= 1) {\n        let y = i;\n    }\n    return i;\n}\n";
    let uri = "file:///t/main.rut";
    let hits = s.def_in(uri, src, "i - 1", 1, 0);
    assert_eq!(hits.len(), 1, "the init RHS: {hits:?}");
    let outer = byte_of(src, "let i", 1) as usize + 4;
    assert_eq!(
        span_of(src, &hits[0]),
        (outer, outer + 1),
        "the outer let: {hits:?}"
    );
    let want = byte_of(src, "let i", 2) as usize + 4;
    let hits = s.def_in(uri, src, "i > 0", 1, 0);
    assert_eq!(hits.len(), 1, "the cond: {hits:?}");
    assert_eq!(
        span_of(src, &hits[0]),
        (want, want + 1),
        "the counter: {hits:?}"
    );
    let hits = s.def_in(uri, src, "i -= 1", 1, 0);
    assert_eq!(hits.len(), 1, "the update: {hits:?}");
    assert_eq!(
        span_of(src, &hits[0]),
        (want, want + 1),
        "the counter: {hits:?}"
    );
    let hits = s.def_in(uri, src, "let y = i", 1, 8);
    assert_eq!(hits.len(), 1, "the body: {hits:?}");
    assert_eq!(
        span_of(src, &hits[0]),
        (want, want + 1),
        "the counter: {hits:?}"
    );
    let hits = s.def_in(uri, src, "return i", 1, 7);
    assert_eq!(hits.len(), 1, "after the loop: {hits:?}");
    let outer = byte_of(src, "let i", 1) as usize + 4;
    assert_eq!(
        span_of(src, &hits[0]),
        (outer, outer + 1),
        "the outer let: {hits:?}"
    );
}

#[test]
fn old_abbreviations_are_ordinary_identifiers() {
    // `str`/`bool`/`i32` are no one's keywords: an abbreviation binds
    // like any name and its use jumps to its own let
    let mut s = S::boot();
    let src = "function f() -> int32 {\n    let str = 1;\n    let i32 = str;\n    return i32;\n}\n";
    let uri = "file:///t/main.rut";
    let hits = s.def_in(uri, src, "let i32 = str", 1, 10);
    assert_eq!(hits.len(), 1, "the use of `str`: {hits:?}");
    assert_target(src, &hits[0], "str = 1", 1, 3, "the abbreviation's own let");
    let hits = s.def_in(uri, src, "return i32", 1, 7);
    assert_eq!(hits.len(), 1, "the use of `i32`: {hits:?}");
    assert_target(src, &hits[0], "i32 = str", 1, 3, "the numeric-spelled let");
}

#[test]
fn destructured_loop_names_are_bound() {
    // `for (const (k, v) of m)` binds BOTH names — the body's uses
    // jump to their own for-of decl idents
    let mut s = S::boot();
    let src = "function f(m: int32) { for (const (k, v) of m) { let x = k + v; } }\n";
    let uri = "file:///t/main.rut";
    let kv = byte_of(src, "(k, v)", 1) as usize;
    let hits = s.def_in(uri, src, "k + v", 1, 0);
    assert_eq!(hits.len(), 1, "the k use: {hits:?}");
    assert_eq!(
        span_of(src, &hits[0]),
        (kv + 1, kv + 2),
        "the loop's k: {hits:?}"
    );
    let hits = s.def_in(uri, src, "k + v", 1, 4);
    assert_eq!(hits.len(), 1, "the v use: {hits:?}");
    assert_eq!(
        span_of(src, &hits[0]),
        (kv + 4, kv + 5),
        "the loop's v: {hits:?}"
    );
}

#[test]
fn the_source_end_hole_resolves_the_kept_let_at_eof() {
    // the EOF rung's locals law: in a document that ends mid-typing at
    // EOF (the block never closes), a use of `x` at the very end still
    // resolves to the kept `let` — the scopes extend one past the
    // source end, so the caret typing at EOF stays inside them. The
    // rung here is the failed-init twin (`let x = ;`, the shape
    // rut-ast's head_and_let_rung pins in the tree); the bare
    // `let x = <EOF>` doc keeps its row with the zero-width scope the
    // parse produces (carried as-is) and offers no position inside.
    let mut s = S::boot();
    let src = "function f() -> nil { let x = ; return x";
    let uri = "file:///t/main.rut";
    let hits = s.def_in(uri, src, "return x", 1, 11);
    assert_eq!(hits.len(), 1, "the use at EOF: {hits:?}");
    let want = byte_of(src, "let x", 1) as usize + 4;
    assert_eq!(
        span_of(src, &hits[0]),
        (want, want + 1),
        "the EOF use jumps to the kept let's declaring ident: {hits:?}"
    );
    let md = markdown(s.hover_in(uri, src, "return x", 1, 11));
    assert!(md.contains("let x"), "the kept let's row hovers: {md}");
}
