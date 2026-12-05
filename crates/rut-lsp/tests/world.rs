//! The world's seams, pinned through the public door. Each test records the
//! answer the one-world refactor must preserve, or the answer a named act
//! flips (that act keeps the scenario, replaces the assertion, renames the test).
//!
//! Act 1 (one world) flipped five of the Phase 0 pins in place; the other
//! six record answers that survive the act. The cross-package lanes answer
//! by the file's STAMP: a workspace push carries the package name the host
//! knows (the ABI's optional `pkg`), so one answer holds under a project
//! dir that spells the package and under one that hides it — those pins
//! ride `both_uri_shapes!` and record that answer, verbatim.
mod common;
use common::*;

both_uri_shapes! {
#[test]
fn the_check_lane_compiles_every_open_files_live_text() {
    let mut s = S::boot();
    let root = "mod util;\nuse app::util::{ f };\nentry fn main() -> nil {\n    let x: i32 = f();\n}\n";
    let disk = "pub fn f() -> i32 { return 1; }\n";
    let live = "pub fn f() -> str { return \"s\"; }\n";
    let (ru, cu) = ("file:///ws/app/mod.rut", "file:///ws/app/util/mod.rut");
    s.index_mod_at(ru, "app", "", root);
    s.index_mod_at(cu, "app", "util", disk);
    assert!(s.analyze(ru, root)["diags"].as_array().unwrap().is_empty());
    s.analyze(cu, live); // the buffer edit; the child file's stamp stands
    // one world: the check lane compiles the OPEN child's buffer — the
    // diagnostic appears before any re-index
    let d = s.analyze(ru, root)["diags"].as_array().unwrap().clone();
    assert_eq!(d.len(), 1, "{d:?}");
    assert!(d[0]["message"].as_str().unwrap().contains("but the initializer is `str`"), "{d:?}");
    assert_eq!(pos_pair(&d[0]["range"]["start"]), (3, 4));
    // the control: re-indexing (the walk's own lane) answers the same
    s.index_mod_at(cu, "app", "util", live);
    let d = s.analyze(ru, root)["diags"].as_array().unwrap().clone();
    assert_eq!(d.len(), 1, "{d:?}");
    assert!(d[0]["message"].as_str().unwrap().contains("but the initializer is `str`"), "{d:?}");
    assert_eq!(pos_pair(&d[0]["range"]["start"]), (3, 4));
}
}

both_uri_shapes! {
#[test]
fn a_named_push_is_checked_at_the_package_root() {
    // the consequence of the stamp: a file pushed WITH its package name
    // rides the check lane (an unstamped push is parse-only) and files
    // at the package root `""` — the shape a walk-mounted entry file
    // already has.
    let root = "file:///ws/pkg/mod.rut";
    let root_src = "mod kid;\nentry fn main() -> nil {\n    let x: i32 = kid::one();\n}\n";
    let mut s = S::boot();
    s.index_mod_at("file:///ws/pkg/kid/mod.rut", "pkg", "kid", "pub fn one() -> i32 { return 1; }\n");
    s.index_file_as(root, root_src, Some("pkg"));
    let d = s.analyze(root, root_src)["diags"].as_array().unwrap().clone();
    assert!(d.is_empty(), "{d:?}"); // the root's `mod kid;` resolves: the file sits at ""
    // the named push turns the check lane on: a type mismatch publishes
    // (the parse-only lane would stay silent)
    let bad = "mod kid;\nentry fn main() -> nil {\n    let x: i32 = kid::one();\n    let y: i32 = \"s\";\n}\n";
    let d = s.analyze(root, bad)["diags"].as_array().unwrap().clone();
    assert_eq!(d.len(), 1, "{d:?}");
    assert!(d[0]["message"].as_str().unwrap().contains("but the initializer is `str`"), "{d:?}");
    // a parse diagnostic still publishes on the same lane
    let broken = "mod kid;\nentry fn main() -> nil {\n    let x: i32 = ;\n}\n";
    let d = s.analyze(root, broken)["diags"].as_array().unwrap().clone();
    assert!(!d.is_empty(), "the named push publishes its parse diagnostics");
}
}

const A_LIB: &str = "file:///ws/a/lib.rut";
const A_DISK: &str = "pub fn make() -> i32 { return 1; }\n";
const A_LIVE: &str =
    "\n\npub fn make() -> str { return \"s\"; }\npub fn extra() -> i32 { return 2; }\n";
const USE_MAKE: &str = "use a::{ make };\nentry fn main() -> nil {\n    let x = make();\n}\n";
const USE_EXTRA: &str = "use a::{ extra };\nentry fn main() -> nil {\n    let x = extra();\n}\n";

both_uri_shapes! {
#[test]
fn cross_file_navigation_reads_the_live_buffer_of_an_open_file() {
    let mut s = S::boot();
    s.index_file_as(A_LIB, A_DISK, Some("a"));
    s.analyze(A_LIB, A_LIVE); // open and edited: `make` sits on line 2 char 8 and returns str
    // the open file's buffer is the truth — the live signature at its
    // live line
    let md = markdown(s.hover_at("file:///t/one.rut", USE_MAKE, "make()", 1));
    assert!(md.contains("pub fn make() -> str") && md.contains("lib.rut:3"), "{md}");
    let hits = s.def_at("file:///t/one.rut", USE_MAKE, "make()", 1);
    assert_eq!(hits.len(), 1, "{hits:?}");
    // the plan wrote (2, 8) here; the live buffer spells `pub fn `
    // before the name — the declaring ident starts at char 7, the
    // same column the plan's own Before value pinned in the disk
    // text ((0, 7)). Pinned at the tree's answer.
    assert_eq!(pos_pair(&hits[0]["range"]["start"]), (2, 7));
    let md = markdown(s.hover_at("file:///t/two.rut", USE_EXTRA, "extra()", 1));
    assert!(md.contains("pub fn extra() -> i32"), "{md}");
}
}

both_uri_shapes! {
#[test]
fn a_closed_file_keeps_its_last_buffer_text() {
    let mut s = S::boot();
    s.index_file_as(A_LIB, A_DISK, Some("a"));
    s.analyze(A_LIB, A_LIVE);
    s.forget(A_LIB);
    let (l, c) = pos_of(A_LIVE, "make", 1);
    let closed = s.hover_pos(A_LIB, l, c);
    assert!(no_hover(&closed), "{closed:?}"); // stays: a closed uri answers null
    // the file keeps the buffer it held at close — the same three
    // live-buffer answers as when it was open
    let md = markdown(s.hover_at("file:///t/one.rut", USE_MAKE, "make()", 1));
    assert!(md.contains("pub fn make() -> str") && md.contains("lib.rut:3"), "{md}");
    let hits = s.def_at("file:///t/one.rut", USE_MAKE, "make()", 1);
    assert_eq!(pos_pair(&hits[0]["range"]["start"]), (2, 7)); // see the sibling pin: the plan's (2, 8) was a miscount
    let md = markdown(s.hover_at("file:///t/two.rut", USE_EXTRA, "extra()", 1));
    assert!(md.contains("pub fn extra() -> i32"), "{md}");
    assert!(markdown(s.hover_at(A_LIB, A_LIVE, "make", 1)).contains("pub fn make() -> str")); // stays: reopen
}
}

both_uri_shapes! {
#[test]
fn body_over_decl_applies_to_unstamped_surfaces_too() {
    let surface = "pub host fn make() -> i32;\n";
    let body = "pub fn make() -> i32 { return 1; }\n";
    let src = "use pkg::{ make };\nentry fn main() -> nil {\n    let x = make();\n}\n";
    let uri = "file:///t/main.rut";
    let mut s = S::boot();
    s.index_file_as("file:///deps/pkg/pkg.d.rut", surface, Some("pkg"));
    s.index_file_as("file:///deps/pkg/mod.rut", body, Some("pkg"));
    let hits = s.def_in(uri, src, "{ make }", 1, 2);
    // the `.d.rut` surface carries its Decl mode — the body answers, once
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0]["uri"], "file:///deps/pkg/mod.rut");
    assert_eq!(pos_pair(&hits[0]["range"]["start"]), (0, 7));
    let mut s = S::boot();
    s.index_mod_at("file:///deps/pkg/pkg.d.rut", "pkg", "", surface);
    s.index_mod_at("file:///deps/pkg/mod.rut", "pkg", "", body);
    let hits = s.def_in(uri, src, "{ make }", 1, 2);
    assert_eq!(hits.len(), 1, "{hits:?}"); // stays (both shapes): the stamped law
    assert_eq!(hits[0]["uri"], "file:///deps/pkg/mod.rut");
    assert_eq!(pos_pair(&hits[0]["range"]["start"]), (0, 7));
}
}

both_uri_shapes! {
#[test]
fn hover_lists_the_candidates_for_an_ambiguous_module_const() {
    let mut s = S::boot();
    let src = "const A: i32 = 1;\nconst A: i32 = 2;\nfn f() -> i32 {\n    return A;\n}\n";
    let uri = "file:///t/amb.rut";
    let md = markdown(s.hover_in(uri, src, "return A;", 1, 7));
    assert_eq!(
        md,
        "multiple definitions:\n- `const A: i32 = 1;` — module const — file:///t/amb.rut:1\n- `const A: i32 = 2;` — module const — file:///t/amb.rut:2",
        "{md}"
    ); // stays: delta 5 realized by 21332ebe — hover lists the candidates
    // stays (HEAD's law, beyond the plan's After): 21332ebe's
    // `one_name_refused` gate — an ambiguous name jumps NOWHERE (never a
    // pick between the bindings; the hover lists them). The plan's Before
    // was 2 targets; Act 3's unified walk keeps the silence (rule B: the
    // gate rides `definition` at the same logical point).
    let amb = s.def_in(uri, src, "return A;", 1, 7);
    assert!(amb.is_empty(), "{amb:?}");
    let src2 = "fn g() -> i32 { return 1; }\nfn g() -> i32 { return 2; }\nfn f() -> i32 {\n    return g();\n}\n";
    assert!(markdown(s.hover_in(uri, src2, "return g();", 1, 7)).contains("multiple definitions"));
}
}

both_uri_shapes! {
#[test]
fn definition_on_a_middle_path_segment_opens_the_module() {
    let mut s = S::boot();
    let doc = "mod layout;\nentry fn main() -> i32 { return layout::span(); }\n";
    let uri = "file:///ws/app/mod.rut";
    s.index_mod_at("file:///ws/app/layout/mod.rut", "app", "layout", "pub fn span() -> i32 { return 1; }\n");
    let md = markdown(s.hover_in(uri, doc, "layout::span", 1, 2));
    assert!(md.contains("layout/mod.rut") && md.contains("file module"), "{md}"); // stays
    // Act 3: delta 6 — the middle segment opens the module's file top
    let hits = s.def_in(uri, doc, "layout::span", 1, 2);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0]["uri"], "file:///ws/app/layout/mod.rut");
    assert_eq!(pos_pair(&hits[0]["range"]["start"]), (0, 0));
    assert_eq!(s.def_in(uri, doc, "layout::span", 1, 9).len(), 1); // stays
}
}

both_uri_shapes! {
#[test]
fn definition_on_an_unknown_receiver_falls_through_to_the_name_lanes() {
    // Act 3 delta: the unified walk keeps the more informative answer —
    // a member whose receiver resolves to NO type falls through to the
    // bare-name lanes on the member's name (hover always did; definition
    // answered [] — today's two walks disagreed, listed here with a pin)
    let mut s = S::boot();
    let uri = "file:///t/recv.rut";
    // the receiver must resolve to nothing — since the numerics
    // re-spell an i32 receiver RESOLVES (the width declares a body),
    // and a resolved receiver is final: no fall-through
    let src = "fn bump() -> i32 { return 1; }\nentry fn main() -> i32 {\n    let x = mystery();\n    return x.bump();\n}\n";
    let hits = s.def_in(uri, src, "x.bump", 1, 2);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(pos_pair(&hits[0]["range"]["start"]), (0, 3), "{hits:?}");
    // the resolved receiver is final — `bump` is no member of i32 and
    // the bare-name lanes never leak past it
    let src = "fn bump() -> i32 { return 1; }\nentry fn main() -> i32 {\n    let x = 1;\n    return x.bump();\n}\n";
    let hits = s.def_in(uri, src, "x.bump", 1, 2);
    assert!(
        hits.is_empty(),
        "a resolved receiver is final over the name lanes: {hits:?}"
    );
}
}

both_uri_shapes! {
#[test]
fn definition_on_a_surface_fn_decl_site_answers_itself() {
    // Act 3 delta: the classification's decl family covers the whole
    // fn family (the surface rows included — hover always rendered
    // them as decl sites), so definition's self-jump law reaches them
    // too (today's decl-site probe missed the surface node kind: [])
    let mut s = S::boot();
    let surface = "pub host fn sqrt(x: f64) -> f64;\n";
    s.index_file("file:///deps/calc/calc.d.rut", surface);
    let hits = s.def_in("file:///t/main.rut", surface, "fn sqrt", 1, 3);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(pos_pair(&hits[0]["range"]["start"]), (0, 12), "{hits:?}");
}
}

both_uri_shapes! {
#[test]
fn a_flat_packages_own_name_is_not_a_head() {
    let uri = "file:///ws/flat/mod.rut";
    let doc = "pub fn x() -> i32 { return 1; }\nuse flat::{ x };\nentry fn main() -> nil {\n    let a = x();\n}\n";
    let mut s = S::boot();
    s.index_mod_at(uri, "flat", "", "pub fn x() -> i32 { return 1; }\n");
    // delta 7: the compiler's law wins — a flat package (no `mod` rows
    // anywhere) has no tree, and `mod_head`'s own-spec arm refuses a
    // flat tree, so the package's own name is no head: hover and
    // definition answer nothing (the LSP's hand copy had no flat gate)
    assert!(no_hover(&s.hover_in(uri, doc, "use flat::", 1, 4))); // Act 2: was "file module"
    assert!(s.def_in(uri, doc, "use flat::", 1, 4).is_empty()); // Act 2: was 1 hit (0, 0)
    // the leaf, UNCHANGED from HEAD: the one-file flat package has no
    // second file to answer from — the leaf rides use_graph_targets'
    // cross-package sweep, which drops the asking document BY IDENTITY
    // (d9cd1f00; this doc IS the only `flat` file), so nothing answers.
    // (The one-name law is NOT the operative cause: probed with the
    // doc's own fn renamed — nothing doubled — the leaf still answers
    // [].) HEAD answered [] here and answers [] after.
    let leaf = s.def_in(uri, doc, "{ x }", 1, 2);
    assert!(leaf.is_empty(), "{leaf:?}");
    let typing = "pub fn x() -> i32 { return 1; }\nuse flat::\nentry fn main() -> nil {\n}\n";
    let items = s.complete_at(uri, typing, "use flat::", 1);
    // the head the compiler refuses offers nothing — completion's
    // cross use tier included (the one-file mirror of the two-file
    // pin's flip; the same law)
    assert!(labels(&items).is_empty(), "{:?}", labels(&items));
}
}

both_uri_shapes! {
#[test]
fn a_two_file_flat_packages_leaf_still_resolves() {
    // the flat law reaches EVERY file of the package: a flat package
    // may carry a SECOND file — a `.d.rut`-style sibling beside the
    // body, both stamped (pkg, ""). The own lane refuses the package's
    // own name for the in-package asker (mod_head's flat law), and the
    // walk answers nothing for that head: the compiler refuses the
    // whole use line, so hover, definition, references and completion
    // are silent on it. The LEAF rides on: `x` resolves from the
    // sibling (the asking document is dropped from use_graph_targets'
    // sweep by identity — d9cd1f00 — so the sibling answers).
    let sibling_uri = "file:///deps/pkg/extra.d.rut";
    let body_uri = "file:///deps/pkg/mod.rut";
    let sibling = "pub fn x() -> i32;\n";
    let body = "use pkg::{ x };\nentry fn main() -> nil {\n    let a = x();\n}\n";
    let mut s = S::boot();
    s.index_mod_at(sibling_uri, "pkg", "", sibling);
    s.index_mod_at(body_uri, "pkg", "", body);
    // the head: refused by the compiler, answered by nothing — the
    // walk's one decision reaches every feature (hover, definition,
    // references)
    assert!(no_hover(&s.hover_in(body_uri, body, "use pkg::", 1, 4)));
    let head = s.def_in(body_uri, body, "use pkg::", 1, 4);
    assert!(head.is_empty(), "{head:?}");
    let head_refs = s.refs_in(body_uri, body, "use pkg::", 1, 4, false);
    assert!(head_refs.is_empty(), "{head_refs:?}");
    // the leaf: the sibling's row answers through the cross lane
    let leaf = s.def_in(body_uri, body, "{ x }", 1, 2);
    assert_eq!(leaf.len(), 1, "{leaf:?}");
    assert_eq!(leaf[0]["uri"], sibling_uri, "{leaf:?}");
    assert_eq!(pos_pair(&leaf[0]["range"]["start"]), (0, 7), "{leaf:?}");
    let md = markdown(s.hover_in(body_uri, body, "{ x }", 1, 2));
    assert!(md.contains("pub fn x() -> i32") && md.contains("extra.d.rut:1"), "{md}");
    // completion after the head: the cross use tier too — a head the
    // compiler refuses offers nothing
    let typing = "use pkg::\nentry fn main() -> nil {\n}\n";
    let items = s.complete_at(body_uri, typing, "use pkg::", 1);
    assert!(labels(&items).is_empty(), "{:?}", labels(&items));
}
}

both_uri_shapes! {
#[test]
fn references_agree_with_hover_about_an_open_scratch_file() {
    let mut s = S::boot();
    s.index_file("file:///t/main.rut", USE_MAKE); // the importer: indexed, never opened
    s.analyze(A_LIB, A_DISK); // the lib: opened, never mounted (Scratch)
    // a Scratch file is visible only as itself: the reverse edge from
    // its own declaration answers nothing (the scan's candidates and
    // every candidate's resolution stop at the scratch wall)
    let hits = s.refs_in(A_LIB, A_DISK, "make", 1, 0, false);
    assert!(hits.is_empty(), "{hits:?}");
    // ... and the importer's hover agrees — one answer, two queries
    let h = s.hover_at("file:///t/main.rut", USE_MAKE, "make()", 1);
    assert!(no_hover(&h), "{h:?}");
    // the lib rides the workspace scan's lane: the two queries agree
    // on the found answer
    s.index_file_as(A_LIB, A_DISK, Some("a"));
    let hits = s.refs_in(A_LIB, A_DISK, "make", 1, 0, false);
    assert_eq!(hits.len(), 2, "{hits:?}");
    assert!(hits.iter().all(|l| l["uri"] == "file:///t/main.rut"), "{hits:?}");
    let starts: Vec<(i64, i64)> = hits.iter().map(|l| pos_pair(&l["range"]["start"])).collect();
    assert_eq!(starts, [(0, 9), (2, 12)], "{hits:?}");
    let md = markdown(s.hover_at("file:///t/main.rut", USE_MAKE, "make()", 1));
    assert!(md.contains("pub fn make() -> i32"), "{md}");
}
}

both_uri_shapes! {
#[test]
fn an_open_scratch_file_is_invisible_to_other_documents() {
    let (a, b) = ("file:///t/a.rut", "file:///t/b.rut");
    // a free-fn call prices the binding once b is visible to a's
    // inference window (the call_ty resolution lane — a two-seg
    // `Type::new` path types syntactically and would leak)
    let bsrc = "struct Box2 { n: i32; }\npub fn make() -> Box2 { return Box2 { n: 1 }; }\n";
    let asrc = "entry fn main() -> nil {\n    let b = make();\n}\n";
    let mut s = S::boot();
    s.analyze(b, bsrc);
    let md = markdown(s.hover_at(a, asrc, "b =", 1));
    assert!(md.contains("let b\n") && !md.contains("Box2"), "never mounted: {md}");
    s.index_file(b, bsrc);
    assert!(markdown(s.hover_at(a, asrc, "b =", 1)).contains("let b: Box2"));
    s.forget(b);
    assert!(markdown(s.hover_at(a, asrc, "b =", 1)).contains("let b: Box2"), "the index lane's copy stands");
}
}

both_uri_shapes! {
#[test]
fn a_stale_index_push_never_clobbers_an_open_buffer() {
    let uri = "file:///ws/a/lib.rut";
    let mut s = S::boot();
    s.analyze(uri, "pub fn make() -> str { return \"s\"; }\n");
    s.index_file(uri, "pub fn make() -> i32 { return 1; }\n");
    // recorded: the plan's probe hovered the `fn` KEYWORD (0, 4) and
    // expected the decl — but that position answers null at HEAD and
    // answered null at ca434c85 too (the decl-site lanes key on the
    // NAME's position; the pin's own spelling never held). The
    // scenario's intent is pinned at the name (0, 7): the open buffer
    // is the truth after a stale push.
    let kw = s.hover_pos(uri, 0, 4);
    assert!(no_hover(&kw), "{kw:?}");
    let md = markdown(s.hover_pos(uri, 0, 7));
    assert!(md.contains("pub fn make() -> str"), "{md}"); // stays (both shapes)
}
}

both_uri_shapes! {
#[test]
fn self_hovers_the_enclosing_type_and_defines_nothing() {
    let uri = "file:///t/self.rut";
    let doc = "struct P {\n    n: i32,\n\n    fn mk() -> Self {\n        return Self { n: 1 };\n    }\n}\n";
    let mut s = S::boot();
    let md = markdown(s.hover_in(uri, doc, "-> Self", 1, 3));
    assert!(md.contains("struct P {") && md.contains("self.rut:1"), "{md}");
    assert!(s.def_in(uri, doc, "-> Self", 1, 3).is_empty());
}
}

both_uri_shapes! {
#[test]
fn a_used_types_member_value_types_over_the_world_window() {
    // the member value's inference asks the same window the member
    // call does — a used struct's impl fn answers from its own file
    let mut s = S::boot();
    s.index_mod_at(
        "file:///ws/lib/mod.rut",
        "lib",
        "",
        "pub struct Bar {\n    n: i32;\n\n    pub fn g(self, x: str) -> i32 { return self.n; }\n}\n",
    );
    let src = "use lib::{ Bar };\nfn go(b: Bar) -> nil {\n    let y = Bar::g;\n}\n";
    let md = markdown(s.hover_in("file:///t/main.rut", src, "let y", 1, 4));
    assert!(md.contains("let y: fn(Bar, str) -> i32"), "{md}");
}
}

both_uri_shapes! {
#[test]
fn reference_scans_resolve_each_file_under_its_own_package_context() {
    let mut s = S::boot();
    s.index_mod_at("file:///ws/app/mod.rut", "app", "", "mod helper;\nmod x;\n");
    let hsrc = "pub fn two() -> i32 { return 2; }\n";
    s.index_mod_at("file:///ws/app/helper/mod.rut", "app", "helper", hsrc);
    // x imports `two` (so the scan reaches it) AND names it through an own-edge
    // qualified path, which only x's own package context resolves
    s.index_mod_at(
        "file:///ws/app/x/mod.rut",
        "app",
        "x",
        "use app::helper::{ two };\nentry fn main() -> i32 {\n    return helper::two();\n}\n",
    );
    let hits = s.refs_in("file:///ws/app/helper/mod.rut", hsrc, "two", 1, 0, false);
    // stays: delta 9 realized by d9cd1f00 and kept by the one-world store —
    // each scanned file resolves under its own stamp (the plan's Before
    // was one site under a fake "unknown" context; this is Act 1's
    // renamed pin's answer)
    assert_eq!(hits.len(), 2, "{hits:?}");
    assert!(hits.iter().all(|l| l["uri"] == "file:///ws/app/x/mod.rut"), "{hits:?}");
    let starts: Vec<(i64, i64)> = hits.iter().map(|l| pos_pair(&l["range"]["start"])).collect();
    assert_eq!(starts, [(0, 19), (2, 19)], "{hits:?}");
}
}
