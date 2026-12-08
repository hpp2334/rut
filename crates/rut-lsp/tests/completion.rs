//! Completion's gate — every tier through the `complete` envelope:
//! the member tier (impl methods + fields, the foreign-interface and
//! core `pub` gates), the bare tier (keyword table, honest foreign
//! scope, the auto-import offers with their insert edits), the
//! use-path tiers (module names, exports, re-exports, the mod-tree
//! walk, the own-package head), the `::` tiers (enum members, dep
//! statics, associated fns, the static gate), the type tier at
//! annotation boundaries, and the dot guards.

mod common;

use common::*;
use serde_json::Value;
use std::rc::Rc;

/// the gadget dep — a mod-carrying pkg stamped through the scan lane:
/// root (`""`) declaring `pub mod layout;` + `mod secret;`; `layout`
/// a `pub mod grid;` child with a pub struct, a private fn, and a
/// `pub(super)` fn; `layout/grid` and `secret` leaves
fn mount_gadget_dep(s: &mut S) {
    s.index_mod_at(
        "file:///deps/gadgets/mod.rut",
        "gadgets",
        "",
        "pub mod layout;\nmod secret;\npub fn tag() -> i32 { return 1; }\n",
    );
    s.index_mod_at(
        "file:///deps/gadgets/layout/mod.rut",
        "gadgets",
        "layout",
        "pub mod grid;\npub struct Column {\n    w: i32;\n}\nfn internal() -> i32 { return 2; }\npub(super) fn for_parent() -> i32 { return 3; }\n",
    );
    s.index_mod_at(
        "file:///deps/gadgets/layout/grid/mod.rut",
        "gadgets",
        "layout/grid",
        "pub struct Cell {\n    x: i32;\n}\npub fn mk() -> Cell { return Cell { x: 1 }; }\n",
    );
    s.index_mod_at(
        "file:///deps/gadgets/secret.rut",
        "gadgets",
        "secret",
        "pub fn open() -> i32 { return 4; }\nfn hidden() -> i32 { return 5; }\n",
    );
}

/// the re-export fixture: `mid`'s root and its `sub` module each `pub
/// use` names off `util` (and keep a private use — the crossed tier's
/// control)
fn mount_mid_dep(s: &mut S) {
    s.index_mod_at(
        "file:///deps/mid/mod.rut",
        "mid",
        "",
        "pub mod sub;\npub use util::{ helper, Widget };\nuse util::{ secret_root };\n",
    );
    s.index_mod_at(
        "file:///deps/mid/sub/mod.rut",
        "mid",
        "sub",
        "pub use util::{ tag };\nuse util::{ secret_sub };\n",
    );
}

/// the std chain the public lane serves: the ambient prelude (mounted
/// at boot) plus the repo's own std sources as ordinary dep fixtures
/// (nothing about std is special). The names the doc's own manifest
/// declares ride the WALK's seeded set (`declare_direct`).
fn mount_std(s: &mut S) {
    s.index_mod_at(
        "rut/flow/src/mod.rut",
        "flow",
        "",
        include_str!("../../../rut/flow/src/mod.rut"),
    );
    s.index_mod_at(
        "rut/strbuild/src/mod.rut",
        "strbuild",
        "",
        include_str!("../../../rut/strbuild/src/mod.rut"),
    );
    s.index_mod_at(
        "rut/json/src/mod.rut",
        "json",
        "",
        include_str!("../../../rut/json/src/mod.rut"),
    );
    s.index_mod_at(
        "rut/ink/src/mod.rut",
        "ink",
        "",
        include_str!("../../../rut/ink/src/mod.rut"),
    );
}

/// the std chain AS the io world: the repo's real sources laid under
/// `/ws/<name>/` with name-only manifests, the root declaring all
/// four — the walk mounts each named AND seeds the direct-dep set in
/// one move (the auto-import tier's live gate beside its offers)
fn std_io_world() -> (Rc<MemIo>, String) {
    let mut io = MemIo::default();
    let four = ["flow", "strbuild", "json", "ink"];
    let deps = format!(
        "{{{}}}",
        four.iter()
            .map(|n| format!("\"{n}\": {{\"path\": \"/ws/{n}\"}}"))
            .collect::<Vec<_>>()
            .join(",")
    );
    io.put(
        "/ws/proj/rut.jsonc",
        &format!("{{\n  \"name\": \"proj\",\n  \"deps\": {deps}\n}}\n"),
    );
    io.put("/ws/proj/src/mod.rut", "fn main() -> nil {\n}\n");
    let srcs: &[(&str, &str)] = &[
        ("flow", include_str!("../../../rut/flow/src/mod.rut")),
        (
            "strbuild",
            include_str!("../../../rut/strbuild/src/mod.rut"),
        ),
        ("json", include_str!("../../../rut/json/src/mod.rut")),
        ("ink", include_str!("../../../rut/ink/src/mod.rut")),
    ];
    for (n, src) in srcs {
        io.put(
            &format!("/ws/{n}/rut.jsonc"),
            &format!("{{\n  \"name\": \"{n}\"\n}}\n"),
        );
        io.put(&format!("/ws/{n}/src/mod.rut"), src);
    }
    (Rc::new(io), "/ws/proj".to_string())
}

/// the walk's seeded direct-dep set: a root manifest declaring
/// `names` (the auto-import tier's live gate — the compiler's ambient
/// split mirrored). The deps mount through the ordinary dir lane.
fn declare_direct(names: &[&str]) -> (Rc<MemIo>, String) {
    let mut io = MemIo::default();
    let deps = format!(
        "{{{}}}",
        names
            .iter()
            .map(|n| format!("\"{n}\": {{\"path\": \"/ws/{n}\"}}"))
            .collect::<Vec<_>>()
            .join(",")
    );
    io.put(
        "/ws/proj/rut.jsonc",
        &format!("{{\n  \"name\": \"proj\",\n  \"deps\": {deps}\n}}\n"),
    );
    io.put("/ws/proj/src/mod.rut", "fn main() -> nil {\n}\n");
    for n in names {
        io.put(
            &format!("/ws/{n}/rut.jsonc"),
            &format!("{{\n  \"name\": \"{n}\"\n}}\n"),
        );
        io.put(
            &format!("/ws/{n}/src/mod.rut"),
            &format!("pub fn {n}_tag() -> i32 {{\n    return 1;\n}}\n"),
        );
    }
    (Rc::new(io), "/ws/proj".to_string())
}

/// the transitive world — the module-tier twin of the auto-import
/// twin's world: the root declares `http` + `pads` (path deps) while
/// `http`'s OWN manifest declares `http_host` — the walk mounts it
/// (transitive by design; goto-def into http's files needs it), but
/// the root never declared it, so the compiler refuses `use
/// http_host::…` (the D5 diagnostic)
fn transitive_world() -> (Rc<MemIo>, String) {
    let mut io = MemIo::default();
    io.put(
        "/ws/proj/rut.jsonc",
        "{\n  \"name\": \"proj\",\n  \"deps\": {\"http\": {\"path\": \"/ws/http\"}, \"pads\": {\"path\": \"/ws/pads\"}}\n}\n",
    );
    io.put("/ws/proj/src/mod.rut", "fn main() -> nil {\n}\n");
    io.put(
        "/ws/http/rut.jsonc",
        "{\n  \"name\": \"http\",\n  \"deps\": {\"http_host\": {\"path\": \"/ws/http_host\"}}\n}\n",
    );
    io.put(
        "/ws/http/src/mod.rut",
        "pub fn get() -> str {\n    return \"\";\n}\n",
    );
    io.put(
        "/ws/http_host/rut.jsonc",
        "{\n  \"name\": \"http_host\"\n}\n",
    );
    io.put("/ws/http_host/src/mod.rut", "pub fn listen() -> nil {\n}\n");
    io.put("/ws/pads/rut.jsonc", "{\n  \"name\": \"pads\"\n}\n");
    io.put(
        "/ws/pads/src/mod.rut",
        "pub fn pad() -> i32 {\n    return 1;\n}\n",
    );
    (Rc::new(io), "/ws/proj".to_string())
}

#[test]
fn member_completion_lists_body_methods_and_fields() {
    let mut s = S::boot();
    let src = "struct Counter {\nn: i32;\n\nfn bump(self) -> i32 { return self.n; }\nfn reset(self) -> nil { }\n}\nfn use_it(c: Counter) -> i32 {\nreturn c.\n}\n";
    let items = s.complete_at("file:///t/main.rut", src, "c.", 1);
    assert!(offers(&items, "bump"), "{:?}", labels(&items));
    assert!(offers(&items, "reset"));
    assert!(
        offers(&items, "n"),
        "fields complete too: {:?}",
        labels(&items)
    );
}

#[test]
fn member_completion_gates_foreign_interface_members() {
    // the foreign interface's members complete only once the doc
    // uses it; the document's own interface needs no gate
    let mut s = S::boot();
    s.index_file(
        "file:///t/greets.rut",
        "interface Greeter {\nfn greet(self) -> nil;\n}\n",
    );

    let gated = "fn go(g: Greeter) -> nil { g. }\n";
    let items = s.complete_at("file:///t/main.rut", gated, "g.", 1);
    assert!(
        !offers(&items, "greet"),
        "unused foreign interface must not complete: {:?}",
        labels(&items)
    );

    let used = "use greets::{ Greeter };\nfn go(g: Greeter) -> nil { g. }\n";
    let items = s.complete_at("file:///t/main.rut", used, "g.", 1);
    assert!(offers(&items, "greet"), "used interface completes");

    // the document's own interface is in scope natively
    let own = "interface Local {\nfn hi(self) -> nil;\n}\nfn go(l: Local) -> nil { l. }\n";
    let items = s.complete_at("file:///t/own.rut", own, "l.", 1);
    assert!(offers(&items, "hi"), "own interface completes");
}

both_uri_shapes! {
#[test]
fn member_completion_gates_a_foreign_struct_privates() {
    // the repro's shape: a foreign struct with module-private fields
    // and pub impl methods — the compile refuses the fields (Act 1's
    // FieldVis law), so the editor never offers them; the pub rungs
    // stay
    let mut s = S::boot();
    s.index_mod_at(
        "file:///deps/http/mod.rut",
        "http",
        "",
        "pub struct RequestBuilder {\nc: opaque;\nm: str;\nurl: str;\nheaders: str;\nbody: bytes;\n\n\
         pub fn method(self, m: str) -> Self { return self; }\n\
         pub fn header(self, n: str) -> Self { return self; }\n\
         pub fn build(self) -> i32 { return 0; }\n}\n\
         pub fn builder() -> RequestBuilder { return nil; }\n",
    );
    let src = "use http::{ builder };\nfn go() -> nil {\n    let b = builder();\n    b.\n}\n";
    let items = s.complete_at("file:///t/main.rut", src, "b.", 1);
    let ls = labels(&items);
    for want in ["method", "header", "build"] {
        assert!(ls.contains(&want), "pub `{want}` completes: {ls:?}");
    }
    for hidden in ["headers", "body", "m", "url", "c"] {
        assert!(
            !ls.contains(&hidden),
            "private `{hidden}` never completes: {ls:?}"
        );
    }
}
}

both_uri_shapes! {
#[test]
fn member_completion_keeps_a_foreign_struct_fields() {
    // the struct exemption (the TyForm key — the field law has no dial
    // for structs): a foreign struct's unannotated fields still offer
    let mut s = S::boot();
    s.index_mod_at(
        "file:///deps/boxes/mod.rut",
        "boxes",
        "",
        "pub struct Slot {\npub x: i32;\n}\npub fn slot() -> Slot { return Slot { x: 1 }; }\n",
    );
    let src = "use boxes::{ slot };\nfn go() -> nil {\n    let sl = slot();\n    sl.\n}\n";
    let items = s.complete_at("file:///t/main.rut", src, "sl.", 1);
    assert!(
        offers(&items, "x"),
        "a public struct field never gates: {:?}",
        labels(&items)
    );
}
}

both_uri_shapes! {
#[test]
fn member_completion_gates_a_foreign_struct_private_methods() {
    // a struct's body members take the visibility dial — the compiler
    // refuses a private one cross-module, so completion never offers it
    let mut s = S::boot();
    s.index_mod_at(
        "file:///deps/boxes/mod.rut",
        "boxes",
        "",
        "pub struct Counter {\n    pub n: i32;\n\n    pub fn bump(self) -> i32 { return self.n + 1; }\n    fn secret(self) -> i32 { return self.n; }\n}\npub fn mk() -> Counter { return Counter { n: 1 }; }\n",
    );
    let src = "use boxes::{ mk };\nfn go() -> nil {\n    let c = mk();\n    c.\n}\n";
    let items = s.complete_at("file:///t/main.rut", src, "c.", 1);
    let ls = labels(&items);
    assert!(ls.contains(&"bump"), "the pub method stays: {ls:?}");
    assert!(!ls.contains(&"secret"), "the private method hides: {ls:?}");
    assert!(ls.contains(&"n"), "the public field stays offered: {ls:?}");
}
}

#[test]
fn member_completion_keeps_the_doc_own_struct_privates() {
    // the doc's own struct: module-private members stay offered — the
    // declaring file IS the site, so the dial passes
    let mut s = S::boot();
    let src = "struct C {\nhidden: i32;\n\nfn tap(self) -> i32 { return self.hidden; }\n}\n\
               fn mk() -> C { return nil; }\nfn go() -> nil {\n    let c = mk();\n    c.\n}\n";
    let items = s.complete_at("file:///t/main.rut", src, "c.", 1);
    let ls = labels(&items);
    assert!(ls.contains(&"hidden"), "own private field stays: {ls:?}");
    assert!(ls.contains(&"tap"), "own private method stays: {ls:?}");
}

/// the labels of one probe — owned (the answer array is a temporary)
fn probe_token_from(s: &mut S, uri: &str, path: &str, src: &str) -> Vec<String> {
    s.index_mod_at(uri, "proj", path, src);
    let items = s.complete_at(uri, src, "t.", 1);
    labels(&items).into_iter().map(String::from).collect()
}

fn has(ls: &[String], name: &str) -> bool {
    ls.iter().any(|l| l == name)
}

both_uri_shapes! {
#[test]
fn member_completion_gates_by_the_same_package_dial() {
    // the position-path predicate on member rows: private reaches the
    // declaring module + descendants, pub(super) the parent's subtree,
    // pub(pkg) the package, pub everywhere
    let mut s = S::boot();
    s.index_mod_at("file:///ws/proj/mod.rut", "proj", "", "pub mod imp;\n");
    s.index_mod_at(
        "file:///ws/proj/imp/mod.rut",
        "proj",
        "imp",
        "pub mod deep;\npub mod api;\n",
    );
    s.index_mod_at(
        "file:///ws/proj/imp/deep/mod.rut",
        "proj",
        "imp/deep",
        "pub mod leaf;\npub struct Token {\nsecret: i32;\npub pkg_wide: i32;\npub(super) tree: i32;\npub open: i32;\n\n\
         pub fn tap(self) -> i32 { return 0; }\nfn quiet(self) -> i32 { return 1; }\n}\n\
         pub fn mk() -> Token { return nil; }\n",
    );
    let leaf = "entry fn main() -> nil {\n}\n";

    // the root (outside `imp`'s subtree): the private and pub(super)
    // rows hide, pub + pub(pkg) pass
    let ls = probe_token_from(
        &mut s,
        "file:///ws/proj/root.rut",
        "",
        "use proj::imp::deep::{ mk };\nfn go() -> nil {\n    let t = mk();\n    t.\n}\n",
    );
    assert!(has(&ls, "open") && has(&ls, "pkg_wide"), "{ls:?}");
    assert!(has(&ls, "tap"), "a pub impl fn passes: {ls:?}");
    assert!(!has(&ls, "secret"), "a private hides at the root: {ls:?}");
    assert!(
        !has(&ls, "tree"),
        "pub(super) hides outside the parent's subtree: {ls:?}"
    );
    assert!(!has(&ls, "quiet"), "{ls:?}");

    // the cousin module `imp/api` (inside `imp`'s subtree): pub(super)
    // passes now, the private still hides
    let ls = probe_token_from(
        &mut s,
        "file:///ws/proj/imp/api/mod.rut",
        "imp/api",
        "use proj::imp::deep::{ mk };\nfn go() -> nil {\n    let t = mk();\n    t.\n}\n",
    );
    assert!(
        has(&ls, "tree"),
        "pub(super) reaches the parent's subtree: {ls:?}"
    );
    assert!(!has(&ls, "secret"), "a private hides from a cousin: {ls:?}");
    assert!(!has(&ls, "quiet"), "{ls:?}");

    // the declaring module itself + its child: the private rows pass
    let doc = "use proj::imp::deep::{ mk };\nfn go() -> nil {\n    let t = mk();\n    t.\n}\n";
    let ls = probe_token_from(&mut s, "file:///ws/proj/imp/deep/here.rut", "imp/deep", doc);
    for want in ["secret", "tree", "pkg_wide", "open", "tap", "quiet"] {
        assert!(has(&ls, want), "the declaring module sees `{want}`: {ls:?}");
    }
    let ls = probe_token_from(
        &mut s,
        "file:///ws/proj/imp/deep/leaf/mod.rut",
        "imp/deep/leaf",
        &format!("use proj::imp::deep::{{ mk }};\n{leaf}fn go() -> nil {{\n    let t = mk();\n    t.\n}}\n"),
    );
    for want in ["secret", "tree"] {
        assert!(has(&ls, want), "a descendant sees `{want}`: {ls:?}");
    }
}
}

both_uri_shapes! {
#[test]
fn type_head_completion_gates_foreign_statics_and_assoc_fns() {
    // `Registry::⏐` — the `::` lane's statics + associated fns gate by
    // the same law: a private static and a private associated fn never
    // complete cross-package; the pub rows stay
    let mut s = S::boot();
    s.index_mod_at(
        "file:///deps/reg/mod.rut",
        "reg",
        "",
        "pub struct Registry {\npub static count: i32;\nstatic secret: i32;\n\n\
         pub fn make() -> Registry { return nil; }\nstatic fn buried() -> Registry { return nil; }\n}\n",
    );
    let src = "use reg::{ Registry };\nfn go() -> nil {\n    let r = Registry::\n}\n";
    let items = s.complete_at("file:///t/main.rut", src, "Registry::", 1);
    let ls = labels(&items);
    assert!(ls.contains(&"count"), "a pub static completes: {ls:?}");
    assert!(
        ls.contains(&"make"),
        "a pub associated fn completes: {ls:?}"
    );
    assert!(
        !ls.contains(&"secret"),
        "a private static never completes: {ls:?}"
    );
    assert!(
        !ls.contains(&"buried"),
        "a private associated fn never completes: {ls:?}"
    );
}
}

both_uri_shapes! {
#[test]
fn type_head_completion_keeps_enum_variants_and_own_statics() {
    // the exemptions on the `::` lane: a foreign enum's variants still
    // offer (the enum lane's rows never gate) and the doc's own
    // private static stays — one probe per stamp
    let mut s = S::boot();
    s.index_mod_at(
        "file:///deps/paint/mod.rut",
        "paint",
        "",
        "pub enum Hue { Red, Blue }\n",
    );
    let src = "use paint::{ Hue };\nentry fn main() -> nil {\n    let h = Hue::\n}\n";
    let items = s.complete_at("file:///t/main.rut", src, "Hue::", 1);
    let ls = labels(&items);
    assert!(ls.contains(&"Red") && ls.contains(&"Blue"), "{ls:?}");
    let src = "struct K {\nstatic inner: i32;\n}\nentry fn main() -> nil {\n    let k = K::\n}\n";
    let items = s.complete_at("file:///t/main.rut", src, "K::", 1);
    assert!(
        offers(&items, "inner"),
        "the doc's own static stays: {:?}",
        labels(&items)
    );
}
}

#[test]
fn bare_completion_has_the_keyword_table_and_decls() {
    let mut s = S::boot();
    let src = "interface Shape {\nfn area(self) -> f64;\n}\nentry fn main() -> nil { }\n";
    let items = s.complete_at("file:///t/main.rut", src, "entry fn main() -> nil { }", 1);
    let ls = labels(&items);
    // the final keyword table — the current spellings, no retired ones
    for kw in ["interface", "async", "use", "let", "fn"] {
        assert!(ls.contains(&kw), "keyword `{kw}` completes: {ls:?}");
    }
    // `impl` retired from the keyword table — the word is an ordinary
    // identifier now
    assert!(
        !ls.contains(&"impl"),
        "the retired spelling must not complete: {ls:?}"
    );
    // `trait` retired to an ordinary identifier — the keyword table
    // must not offer it
    assert!(
        !ls.contains(&"trait"),
        "the retired spelling must not complete: {ls:?}"
    );
    assert!(!ls
        .iter()
        .any(|l| matches!(*l, "import" | "suspend" | "from" | "dyn")));
    // decls: the document's interface (as an interface) and fn
    let shape = item(&items, "Shape");
    assert_eq!(shape["kind"], k::INTERFACE, "{}", shape);
    assert!(ls.contains(&"main"), "{ls:?}");
    // methods are reached through a receiver, not named bare
    assert!(!ls.contains(&"area"), "{ls:?}");
}

both_uri_shapes! {
#[test]
fn bare_completion_gates_core_pub_names() {
    // core's `pub` surface (structs and fns) completes only when the
    // doc's `use` names it — the compiler's ambient split, mirrored so
    // a completion never offers a name the compile rejects. The
    // primitive items are ambient by kind and stay ungated.
    let mut s = S::boot();

    let bare = "entry fn main() -> nil { }\n";
    let items = s.complete_at("file:///t/main.rut", bare, "entry fn main() -> nil { }", 1);
    let ls = labels(&items);
    for absent in ["StackTrace", "DisposalContext", "Weak", "RunContext", "panic"] {
        assert!(
            !ls.contains(&absent),
            "the gated core name `{absent}` must not complete: {ls:?}"
        );
    }
    assert!(
        ls.contains(&"str"),
        "the ambient primitive still completes: {ls:?}"
    );

    let imported = "use builtin::{ StackTrace, DisposalContext, Weak, RunContext, panic };\nfn main() -> nil { }\n";
    let items = s.complete_at("file:///t/main.rut", imported, "fn main() -> nil { }", 1);
    let ls = labels(&items);
    for want in ["StackTrace", "DisposalContext", "Weak", "RunContext", "panic"] {
        assert!(
            ls.contains(&want),
            "the imported `{want}` completes: {ls:?}"
        );
    }
}
}

// ---- the honest bare scope (A2) ----

both_uri_shapes! {
#[test]
fn a_foreign_dep_fn_rides_only_the_import_tier_until_used() {
    // the dep mounts AND the doc's manifest declares it (the walk's
    // seeded set): bare doc — `tag` is NOT a plain bare item, the
    // only offer is the auto-import one (the `use gadgets::tag;`
    // edit rides it). After the `use`, `tag` IS a plain bare item —
    // and the auto-import tier never re-offers it.
    let (io, root) = declare_direct(&["gadgets"]);
    let mut s = S::with_io(&io);
    s.resolve(&[&root]);
    s.index_mod_at(
        "file:///deps/gadgets/lib.rut",
        "gadgets",
        "",
        "pub struct Widget {\nid: i32;\n}\npub fn tag() -> i32 { return 1; }\n",
    );
    let uri = "file:///t/main.rut";
    let items = s.complete_at(
        uri,
        "entry fn main() -> nil { }\n",
        "entry fn main() -> nil { }",
        1,
    );
    assert!(
        items
            .iter()
            .all(|c| c["label"] != "tag" || c["additionalTextEdits"].is_array()),
        "the dep fn must not complete plain: {:?}",
        labels(&items)
    );
    let imp = import_offer(&items, "tag").expect("the direct dep's fn auto-imports");
    assert_eq!(imp["detail"], "gadgets::tag — import", "{}", imp);

    // after the `use`: a plain bare item, no re-offer
    let items = s.complete_at(
        uri,
        "use gadgets::{ tag };\nentry fn main() -> nil { }\n",
        "entry fn main() -> nil { }",
        1,
    );
    let plain = item(&items, "tag");
    assert!(
        plain["additionalTextEdits"].is_null(),
        "the imported fn completes plain, no insert: {plain}"
    );
    assert!(
        import_offer(&items, "tag").is_none(),
        "never re-offered: {:?}",
        labels(&items)
    );
}
}

both_uri_shapes! {
#[test]
fn a_transitive_only_dep_never_auto_imports() {
    // the compiler's closure check refuses `use` of a mounted-but-
    // undeclared package — the auto-import tier mirrors it: a module
    // NOT in the doc's seeded dep set never rides the tier
    let (io, root) = declare_direct(&[]); // the root declares nothing
    let mut s = S::with_io(&io);
    s.resolve(&[&root]);
    s.index_mod_at(
        "file:///deps/gadgets/lib.rut",
        "gadgets",
        "",
        "pub struct Widget {\nid: i32;\n}\npub fn tag() -> i32 { return 1; }\n",
    );
    let items = s.complete_at(
        "file:///t/main.rut",
        "entry fn main() -> nil { }\n",
        "entry fn main() -> nil { }",
        1,
    );
    assert!(
        import_offer(&items, "tag").is_none(),
        "a transitive-only dep's fn must not auto-import: {:?}",
        labels(&items)
    );
    assert!(
        !offers(&items, "tag"),
        "and no plain offer either: {:?}",
        labels(&items)
    );
}
}

#[test]
fn a_transitive_only_dep_never_rides_the_use_module_tier() {
    // the module-name tier's twin of `a_transitive_only_dep_never_auto_imports`:
    // `use <cursor>` competes on the SAME direct-dep gate — `http`'s
    // own dep `http_host` mounts into the chain (transitive by
    // design), but the compiler refuses `use http_host::…`
    // (nameability is declaration-scoped, the D5 diagnostic), so the
    // tier never OFFERS it — a plain offer the compile would reject
    // is a trap. The declared `pads` is the positive control.
    let (io, root) = transitive_world();
    let mut s = S::with_io(&io);
    s.resolve(&[&root]);
    let uri = "file:///t/main.rut";
    // `use ⏐` — the nameable set: the two declared deps + ambient core
    let items = s.complete_pos(uri, "use ", 0, 4);
    let ls = labels(&items);
    assert!(ls.contains(&"http"), "the declared dep offers: {ls:?}");
    assert!(
        ls.contains(&"pads"),
        "the second declared dep offers: {ls:?}"
    );
    assert!(
        ls.contains(&"builtin"),
        "the ambient prelude rides its origin: {ls:?}"
    );
    assert!(
        !ls.contains(&"http_host"),
        "a transitive-only dep never offers on the module tier: {ls:?}"
    );
    // `use h⏐` — the prefix filters through the gate
    let items = s.complete_pos(uri, "use h", 0, 5);
    let ls = labels(&items);
    assert!(ls.contains(&"http"), "{ls:?}");
    assert!(!ls.contains(&"http_host"), "{ls:?}");
    // typing the transitive name in full still never offers
    let items = s.complete_pos(uri, "use http_host", 0, 13);
    assert!(
        !offers(&items, "http_host"),
        "the mounted-but-undeclared module stays off: {:?}",
        labels(&items)
    );
    // the positive control: the second declared dep still offers
    let items = s.complete_pos(uri, "use p", 0, 5);
    assert!(
        offers(&items, "pads"),
        "a declared dep still offers: {:?}",
        labels(&items)
    );
}

both_uri_shapes! {
#[test]
fn a_name_reachable_two_ways_offers_exactly_one_item() {
    // A4: `tag` completes bare (the doc's `use` names it) AND the
    // auto-import tier would offer it — the merged list retains the
    // plain one, exactly one item by the label
    let (io, root) = declare_direct(&["gadgets"]);
    let mut s = S::with_io(&io);
    s.resolve(&[&root]);
    s.index_mod_at(
        "file:///deps/gadgets/lib.rut",
        "gadgets",
        "",
        "pub struct Widget {\nid: i32;\n}\npub fn tag() -> i32 { return 1; }\n",
    );
    let items = s.complete_at(
        "file:///t/main.rut",
        "use gadgets::{ tag };\nentry fn main() -> nil { }\n",
        "entry fn main() -> nil { }",
        1,
    );
    let hits: Vec<&Value> = items.iter().filter(|c| c["label"] == "tag").collect();
    assert_eq!(hits.len(), 1, "one `tag` item: {:?}", labels(&items));
    assert!(
        hits[0]["additionalTextEdits"].is_null(),
        "the plain (bare) item wins: {}",
        hits[0]
    );
}
}

// ---- the brace-form use-path shapes (A6 regression pins) ----

both_uri_shapes! {
#[test]
fn the_brace_form_rides_the_names_tier() {
    // `use gadgets::{⏐` — exports; the comma form too; the prefix
    // filters; an unmounted head stays an honest empty. The dep is
    // the FLAT shape (Widget + tag at the root).
    let mut s = S::boot();
    s.index_mod_at(
        "file:///deps/gadgets/lib.rut",
        "gadgets",
        "",
        "pub struct Widget {\nid: i32;\n}\npub fn tag() -> i32 { return 1; }\n",
    );
    let uri = "file:///t/main.rut";
    for doc in ["use gadgets::{", "use gadgets::{ tag, "] {
        let items = s.complete_pos(uri, doc, 0, doc.len() as u32);
        let ls = labels(&items);
        assert!(
            ls.contains(&"Widget"),
            "exports complete in `{doc}`: {ls:?}"
        );
        assert!(ls.contains(&"tag"), "{ls:?}");
    }
    // `use gadgets::{ Widget, ⏐` — still the full exports
    let items = s.complete_pos(uri, "use gadgets::{ Widget, ", 0, 25);
    assert!(offers(&items, "tag"), "{:?}", labels(&items));
    // `use gadgets::{ Widget, ta⏐` — the prefix filters
    let items = s.complete_pos(uri, "use gadgets::{ Widget, ta", 0, 25);
    let ls = labels(&items);
    assert!(ls.contains(&"tag"), "{ls:?}");
    assert!(
        !ls.contains(&"Widget"),
        "the prefix filters the brace form: {ls:?}"
    );
    // an unmounted head stays an honest empty
    let items = s.complete_pos(uri, "use ghost::{", 0, 12);
    assert!(items.is_empty(), "{:?}", labels(&items));
}
}

#[test]
fn string_receiver_completes_str_surface() {
    // the embedded core's `primitive str` contract supplies the member
    // list
    let mut s = S::boot();
    let src = "fn f(s: str) -> i32 { return s. }\n";
    let items = s.complete_at("file:///t/main.rut", src, "s.", 1);
    assert!(offers(&items, "len"), "{:?}", labels(&items));
}

#[test]
fn str_type_methods_complete_after_colon_colon_only() {
    // `str::` offers the primitive's type-methods (no `self`); the
    // receiver `s.` does NOT — a type-method is not a member call
    let mut s = S::boot();
    let uri = "file:///t/main.rut";
    let src = "fn f(s: str) -> nil {\n    let a = str::jo;\n    let b = s.le;\n}\n";
    let items = s.complete_at(uri, src, "str::", 1);
    let ls = labels(&items);
    assert!(ls.contains(&"join"), "str:: offers join: {ls:?}");
    assert!(ls.contains(&"from_code"), "str:: offers from_code: {ls:?}");
    let items = s.complete_at(uri, src, "s.", 1);
    let ls = labels(&items);
    assert!(ls.contains(&"len"), "the receiver still completes: {ls:?}");
    assert!(!ls.contains(&"join"), "s. never offers join: {ls:?}");
    assert!(
        !ls.contains(&"from_code"),
        "s. never offers from_code: {ls:?}"
    );
}

#[test]
fn float_receiver_completes_the_math_surface() {
    // the embedded core's `primitive f64`/`f32` bodies supply the
    // member list — the receiver tier offers every float math member;
    // all take `self`, so `f64::` offers NOTHING (the `::` tier's
    // takes_self skip — no type-method exists on the floats)
    let mut s = S::boot();
    let src = "fn f(x: f64) -> f64 { return x.sq; }\n";
    let items = s.complete_at("file:///t/main.rut", src, "x.sq", 1);
    let ls = labels(&items);
    assert!(ls.contains(&"sqrt"), "the f64 receiver offers sqrt: {ls:?}");
    // the full surface rides the receiver tier — sqrt..signum, 27 rows
    let src = "fn f(x: f64) -> f64 { return x. }\n";
    let items = s.complete_at("file:///t/main.rut", src, "x.", 1);
    let ls = labels(&items);
    for want in [
        "sqrt", "floor", "ceil", "round", "trunc", "exp", "ln", "log2", "log10", "sin", "cos",
        "tan", "asin", "acos", "atan", "sinh", "cosh", "tanh", "pow", "atan2", "hypot", "copysign",
        "fma", "abs", "min", "max", "signum",
    ] {
        assert!(
            ls.contains(&want),
            "the receiver tier offers `{want}`: {ls:?}"
        );
    }
    // the f32 twin: the same shape, the width the receiver's
    let src = "fn f(x: f32) -> f32 { return x.h; }\n";
    let items = s.complete_at("file:///t/main.rut", src, "x.h", 1);
    let ls = labels(&items);
    assert!(
        ls.contains(&"hypot"),
        "the f32 receiver offers hypot: {ls:?}"
    );
    // `f64::` offers nothing — every member takes `self`
    let src = "fn f() -> f64 { let a = f64::; return a; }\n";
    let items = s.complete_at("file:///t/main.rut", src, "f64::", 1);
    assert!(
        items.is_empty(),
        "`f64::` offers nothing (all members take self): {:?}",
        labels(&items)
    );
}

// ---- the use-path tiers ----

#[test]
fn use_path_completion_lists_the_chain_module_names() {
    // `use ⏐` — module names from the chain's NAMEABLE indexes: the
    // root manifest's own rows (the walk seeded the direct set — std
    // is not special; no hardcoded table) plus the ambient prelude
    let (io, root) = std_io_world();
    let mut s = S::with_io(&io);
    s.resolve(&[&root]);
    let uri = "file:///t/main.rut";
    let items = s.complete_pos(uri, "use ", 0, 4);
    let ls = labels(&items);
    for want in ["flow", "builtin", "strbuild", "json"] {
        assert!(ls.contains(&want), "module `{want}` completes: {ls:?}");
    }
    let flow = item(&items, "flow");
    assert_eq!(flow["kind"], k::MODULE, "{}", flow);
    // the partial prefix filters
    let items = s.complete_pos(uri, "use fl", 0, 6);
    let ls = labels(&items);
    assert!(ls.contains(&"flow"), "{ls:?}");
    assert!(!ls.contains(&"builtin"), "{ls:?}");
    // and the keyword tier stays OUT of the use path
    assert!(!ls.contains(&"fn"), "{ls:?}");
}

#[test]
fn use_path_completion_lists_the_modules_exports() {
    // `use flow::F⏐` — the module's public names; the brace form
    // rides the same tier; the pub-less internals never offer
    let mut s = S::boot();
    mount_std(&mut s);
    let uri = "file:///t/main.rut";
    let items = s.complete_pos(uri, "use flow::F", 0, 11);
    assert!(offers(&items, "Flow"), "{:?}", labels(&items));
    let items = s.complete_pos(uri, "use flow::{F", 0, 12);
    assert!(offers(&items, "Flow"), "{:?}", labels(&items));
    // json's pub names
    let items = s.complete_pos(uri, "use json::Json", 0, 14);
    let ls = labels(&items);
    assert!(ls.contains(&"JsonWriter"), "{ls:?}");
    assert!(ls.contains(&"JsonReader"), "{ls:?}");
}

both_uri_shapes! {
#[test]
fn use_path_completion_lists_the_dep_fns_and_mods() {
    // a dep index (the host-surface shape: `pub host fn` rows — a
    // host surface carries no consts, the host-const lane died with
    // calc_host) + a mod-carrying dep: the names tier offers the fns
    // and the dep's `pub mod` children
    let mut s = S::boot();
    s.index_mod_at(
        "file:///deps/strbuild_host.d.rut",
        "strbuild_host",
        "",
        "pub host fn append(b: str) -> str;\n",
    );
    s.index_mod_at("file:///deps/gadgets/mod.rut", "gadgets", "", "pub mod math;\n");
    s.index_mod_at(
        "file:///deps/gadgets/math.rut",
        "gadgets",
        "math",
        "pub fn deg(x: i32) -> i32 { return x; }\n",
    );
    let uri = "file:///t/main.rut";
    let items = s.complete_pos(uri, "use strbuild_host::", 0, 18);
    let ls = labels(&items);
    assert!(ls.contains(&"append"), "the module's fns complete: {ls:?}");
    assert!(
        !ls.contains(&"LIMIT"),
        "no invented consts (the host-const lane is gone): {ls:?}"
    );
    // the dep's mod tree walks: `use gadgets::` offers the `pub mod` child
    let items = s.complete_pos(uri, "use gadgets::", 0, 13);
    assert!(
        offers(&items, "math"),
        "the pub mod child completes: {:?}",
        labels(&items)
    );
}
}

// ---- the file-module walk (use-path + position tiers) ----

#[test]
fn use_path_completion_walks_the_dep_mod_tree() {
    // `use gadgets::⏐` — the root's exports PLUS its pub mod
    // children; the private `secret` edge never offers; the child's
    // members live under their path (no Column leak)
    let mut s = S::boot();
    mount_gadget_dep(&mut s);
    let uri = "file:///t/main.rut";
    let items = s.complete_pos(uri, "use gadgets::", 0, 13);
    let ls = labels(&items);
    assert!(
        ls.contains(&"layout"),
        "the pub mod child completes: {ls:?}"
    );
    assert!(ls.contains(&"tag"), "the root's fn completes: {ls:?}");
    assert!(
        !ls.contains(&"secret"),
        "a bare `mod` edge never crosses: {ls:?}"
    );
    assert!(
        !ls.contains(&"Column"),
        "child members stay under their path: {ls:?}"
    );
    let layout = item(&items, "layout");
    assert_eq!(layout["kind"], k::MODULE, "{}", layout);
    assert!(
        layout["detail"]
            .as_str()
            .unwrap()
            .contains("layout/mod.rut"),
        "{}",
        layout
    );

    // the prefix filters the tier
    let items = s.complete_pos(uri, "use gadgets::la", 0, 15);
    let ls = labels(&items);
    assert!(ls.contains(&"layout"), "{ls:?}");
    assert!(!ls.contains(&"tag"), "{ls:?}");

    // `use gadgets::layout::⏐` — the walked module's exports, the
    // pub gate on fns now binding (crossed), plus its pub mod children
    let items = s.complete_pos(uri, "use gadgets::layout::", 0, 21);
    let ls = labels(&items);
    assert!(ls.contains(&"Column"), "{ls:?}");
    assert!(ls.contains(&"grid"), "the nested pub mod completes: {ls:?}");
    assert!(
        !ls.contains(&"for_parent"),
        "only `pub` leaf names cross packages: {ls:?}"
    );
    assert!(
        !ls.contains(&"internal"),
        "a private fn never crosses: {ls:?}"
    );

    // deeper: `use gadgets::layout::grid::⏐`
    let items = s.complete_pos(uri, "use gadgets::layout::grid::", 0, 27);
    let ls = labels(&items);
    assert!(ls.contains(&"Cell"), "{ls:?}");
    assert!(ls.contains(&"mk"), "{ls:?}");

    // the brace form rides the same walk
    let items = s.complete_pos(uri, "use gadgets::layout::{C", 0, 23);
    assert!(offers(&items, "Column"), "{:?}", labels(&items));

    // a private edge is a dead end; a ghost is a miss — both empty
    let items = s.complete_pos(uri, "use gadgets::secret::", 0, 21);
    assert!(items.is_empty(), "{:?}", labels(&items));
    let items = s.complete_pos(uri, "use gadgets::ghost::", 0, 20);
    assert!(items.is_empty(), "{:?}", labels(&items));
}

both_uri_shapes! {
#[test]
fn position_path_completion_offers_the_module_members_by_tier() {
    // the open document IS the gadgets root (stamped through the scan
    // lane): `mod layout;` + `mod secret;` declared in it. Positions
    // qualify with `.` (`let c: layout.Column`) — the real spelling
    let mut s = S::boot();
    mount_gadget_dep(&mut s);
    let uri = "file:///deps/gadgets/main.rut";
    let stamp = |s: &mut S, src: &str| {
        s.index_mod_at(uri, "gadgets", "", src);
    };

    let doc = "mod layout;\nmod secret;\nentry fn main() -> nil {\n    let c: layout.\n}\n";
    stamp(&mut s, doc);
    let items = s.complete_at(uri, doc, "let c: layout.", 1);
    let ls = labels(&items);
    assert!(ls.contains(&"Column"), "the pub type completes: {ls:?}");
    assert!(
        ls.contains(&"grid"),
        "any declared edge walks intra-package: {ls:?}"
    );
    assert!(
        ls.contains(&"for_parent"),
        "pub(super) reaches the parent (the root): {ls:?}"
    );
    assert!(
        !ls.contains(&"internal"),
        "a private fn of a child stays hidden: {ls:?}"
    );

    // the `::` spelling rides the same tier (the plan's letter)
    let doc = "mod layout;\nmod secret;\nentry fn main() -> nil {\n    let c: layout::\n}\n";
    stamp(&mut s, doc);
    let items = s.complete_at(uri, doc, "let c: layout::", 1);
    assert!(offers(&items, "Column"), "{:?}", labels(&items));

    // a child module's own file: `secret`'s members from the root —
    // pub yes, private no
    let doc = "mod layout;\nmod secret;\nentry fn main() -> nil {\n    let f: secret.\n}\n";
    stamp(&mut s, doc);
    let items = s.complete_at(uri, doc, "let f: secret.", 1);
    let ls = labels(&items);
    assert!(ls.contains(&"open"), "{ls:?}");
    assert!(
        !ls.contains(&"hidden"),
        "a private fn of a sibling is not visible: {ls:?}"
    );

    // the own-pkg head names the root module: `gadgets.` from the
    // root offers the root's own surface + children
    let doc = "mod layout;\nmod secret;\npub fn root_fn() -> i32 { return 9; }\nentry fn main() -> nil {\n    let t: gadgets.\n}\n";
    stamp(&mut s, doc);
    let items = s.complete_at(uri, doc, "let t: gadgets.", 1);
    let ls = labels(&items);
    assert!(ls.contains(&"root_fn"), "{ls:?}");
    assert!(ls.contains(&"layout"), "{ls:?}");

    // a deeper doc (layout/grid), stamped at its own uri beside the
    // mounted tree: a sibling via the parent scope, the pkg head
    // reaching the root's decls
    let grid_uri = "file:///t/grid.rut";
    let grid_doc = "pub struct Cell {\n    x: i32;\n}\nentry fn main() -> nil {\n    let c: layout.Column\n}\n";
    s.index_mod_at(grid_uri, "gadgets", "layout/grid", grid_doc);
    let items = s.complete_at(grid_uri, grid_doc, "let c: layout.", 1);
    let ls = labels(&items);
    assert!(
        ls.contains(&"Column"),
        "the sibling-of-parent resolves: {ls:?}"
    );
    // grid is a descendant of layout: layout's PRIVATES are visible
    // (the declaring module + descendants law)
    let grid_doc = "pub struct Cell {\n    x: i32;\n}\nentry fn main() -> nil {\n    let f: layout.internal\n}\n";
    s.index_mod_at(grid_uri, "gadgets", "layout/grid", grid_doc);
    let items = s.complete_at(grid_uri, grid_doc, "let f: layout.", 1);
    let ls = labels(&items);
    assert!(
        ls.contains(&"internal"),
        "a descendant reads the parent's privates: {ls:?}"
    );

    // no doc mods (unknown provenance): the position tier stays off —
    // a plain type receiver falls through to the member tier (empty
    // for an unknown receiver — never wrong names)
    let flat_uri = "file:///t/flat.rut";
    let flat = "mod layout;\nmod secret;\nentry fn main() -> nil {\n    let c: layout.\n}\n";
    let items = s.complete_at(flat_uri, flat, "let c: layout.", 1);
    let ls = labels(&items);
    assert!(!ls.contains(&"Column"), "no doc mods, no mod tier: {ls:?}");
}
}

both_uri_shapes! {
#[test]
fn the_use_path_tier_answers_an_own_package_head() {
    // the open document IS the gadgets root (the index lane's stamp
    // names it the ONE root in the world): `use gadgets::layout::⏐` rides the own
    // lane — the position machinery's visible-members gate, so
    // `pub(super)` reaches the root where the cross-package tier's
    // pub-crossing law stays shut
    let mut s = S::boot();
    let uri = "file:///deps/gadgets/main.rut";
    s.index_mod_at(
        "file:///deps/gadgets/layout/mod.rut",
        "gadgets",
        "layout",
        "pub mod grid;\npub struct Column {\n    w: i32;\n}\nfn internal() -> i32 { return 2; }\npub(super) fn for_parent() -> i32 { return 3; }\n",
    );
    // the open document IS the gadgets root (the stamp the index lane
    // laid down keys the own lane; the doc carries the use it types)
    let doc =
        "pub mod layout;\npub mod secret;\nuse gadgets::layout::\nentry fn main() -> nil {\n}\n";
    s.index_mod_at(uri, "gadgets", "", doc);
    let items = s.complete_at(uri, doc, "use gadgets::layout::", 1);
    let ls = labels(&items);
    assert!(ls.contains(&"Column"), "{ls:?}");
    assert!(
        ls.contains(&"for_parent"),
        "the own lane gates by visibility, not the pub-crossing law: {ls:?}"
    );
    assert!(ls.contains(&"grid"), "the walked child rides too: {ls:?}");
    assert!(
        !ls.contains(&"internal"),
        "a private fn stays hidden: {ls:?}"
    );

    // the bare own-pkg head: the doc's own rows are the scope (the
    // freshness law) — the declared children offer
    let doc = "pub mod layout;\npub mod secret;\nuse gadgets::\nentry fn main() -> nil {\n}\n";
    s.index_mod_at(uri, "gadgets", "", doc);
    let items = s.complete_at(uri, doc, "use gadgets::", 1);
    let ls = labels(&items);
    assert!(ls.contains(&"layout"), "the own root's edges offer: {ls:?}");
    assert!(ls.contains(&"secret"), "{ls:?}");

    // an own mod edge head — `use layout::⏐` from the root walks the
    // ancestor spelling to the same tier
    let doc = "pub mod layout;\nuse layout::\nentry fn main() -> nil {\n}\n";
    s.index_mod_at(uri, "gadgets", "", doc);
    let items = s.complete_at(uri, doc, "use layout::", 1);
    let ls = labels(&items);
    assert!(
        ls.contains(&"Column"),
        "the own mod edge head rides the same tier: {ls:?}"
    );
    assert!(ls.contains(&"grid"), "{ls:?}");
}
}

// ---- the `pub use` re-export tier ----

#[test]
fn use_path_completion_offers_the_reexported_names() {
    // `use mid::{ ⏐` — the `pub use`'s names joined the module's
    // surface: they offer like any export, the detail naming the edge
    // (`re-export of util::..`); the cap law picks the icon. A
    // private use's name never offers — the crossing law speaks on
    // flat and walked paths alike.
    let mut s = S::boot();
    mount_mid_dep(&mut s);
    let uri = "file:///t/main.rut";
    let items = s.complete_pos(uri, "use mid::{", 0, 10);
    let ls = labels(&items);
    assert!(ls.contains(&"helper"), "the fn-shaped re-export: {ls:?}");
    assert!(ls.contains(&"Widget"), "the type-shaped re-export: {ls:?}");
    let helper = item(&items, "helper");
    assert!(
        helper["detail"]
            .as_str()
            .unwrap()
            .contains("re-export of util::helper"),
        "{}",
        helper
    );
    assert_eq!(helper["kind"], k::FUNCTION, "{}", helper);
    let widget = item(&items, "Widget");
    assert_eq!(widget["kind"], k::CLASS, "{}", widget);
    assert!(!ls.contains(&"secret_root"), "{ls:?}");
}

#[test]
fn a_walked_module_offers_only_pub_reexports() {
    // `use mid::sub::{ ⏐` — a crossed path: only `pub` re-export
    // edges cross packages, exactly the fns/lets gate
    let mut s = S::boot();
    mount_mid_dep(&mut s);
    let items = s.complete_pos("file:///t/main.rut", "use mid::sub::{", 0, 15);
    let ls = labels(&items);
    assert!(ls.contains(&"tag"), "the pub re-export crosses: {ls:?}");
    assert!(
        !ls.contains(&"secret_sub"),
        "a private use's name never crosses: {ls:?}"
    );
}

// ---- the type-head tier (after `Type::`) ----

#[test]
fn colon2_completion_lists_the_enum_members() {
    // `Color::⏐` — the enum head's member list rides name resolution,
    // not a receiver dot; the typed prefix filters the member list
    let mut s = S::boot();
    let uri = "file:///t/main.rut";
    let src = "enum Color { Red, Green }\nentry fn main() -> nil {\n    let c = Color::\n}\n";
    let items = s.complete_at(uri, src, "Color::", 1);
    let ls = labels(&items);
    assert!(ls.contains(&"Red"), "{ls:?}");
    assert!(ls.contains(&"Green"), "{ls:?}");
    let red = item(&items, "Red");
    assert_eq!(red["kind"], k::ENUM_MEMBER, "{}", red);
    let src = "enum Color { Red, Green }\nentry fn main() -> nil {\n    let c = Color::R\n}\n";
    let items = s.complete_at(uri, src, "Color::R", 1);
    let ls = labels(&items);
    assert!(ls.contains(&"Red"), "{ls:?}");
    assert!(!ls.contains(&"Green"), "{ls:?}");
}

both_uri_shapes! {
#[test]
fn colon2_completion_lists_the_dep_module_statics() {
    // `math::⏐` over a dep's stamped module index — the
    // module's pub fns and its re-exported consts
    let mut s = S::boot();
    s.index_mod_at("file:///deps/gadgets/mod.rut", "gadgets", "", "pub mod math;\n");
    s.index_mod_at(
        "file:///deps/gadgets/math.rut",
        "gadgets",
        "math",
        "pub use strbuild_host::{ LIMIT };\npub fn deg(x: f64) -> f64 { return x; }\n",
    );
    let uri = "file:///t/main.rut";
    let src = "use gadgets::{ math };\nentry fn main() -> nil {\n    let x = math::\n}\n";
    let items = s.complete_at(uri, src, "math::", 1);
    let ls = labels(&items);
    assert!(ls.contains(&"deg"), "the module's fns complete: {ls:?}");
    assert!(
        ls.contains(&"LIMIT"),
        "the pub use's re-exported names complete: {ls:?}"
    );
    let sqrt = item(&items, "deg");
    assert_eq!(sqrt["kind"], k::FUNCTION, "{}", sqrt);
    let pi = item(&items, "LIMIT");
    assert_eq!(
        pi["kind"],
        k::CLASS,
        "the cap law picks the icon until real resolution: {}",
        pi
    );
}
}

#[test]
fn colon2_completion_lists_the_type_head_associated_fns() {
    // `Counter::⏐` — the statics + the inherent impl block's fns
    // (the owner string IS the type's name); instance fields stay
    // OFF — they ride a receiver dot, never `::`
    let mut s = S::boot();
    let src = "struct Counter {\nn: i32;\npub static COUNT: i32;\n\nfn bump(self) -> i32 { return self.n; }\nfn mk() -> Counter { return Counter { n: 0 }; }\n}\nentry fn main() -> nil {\n    let c = Counter::\n}\n";
    let items = s.complete_at("file:///t/main.rut", src, "Counter::", 1);
    let ls = labels(&items);
    assert!(ls.contains(&"bump"), "{ls:?}");
    assert!(ls.contains(&"mk"), "{ls:?}");
    assert!(ls.contains(&"COUNT"), "the static rides the head: {ls:?}");
    let count = item(&items, "COUNT");
    assert_eq!(count["kind"], k::FIELD, "{}", count);
    assert!(
        !ls.contains(&"n"),
        "instance fields ride a receiver: {ls:?}"
    );
}

#[test]
fn colon2_static_gate_rides_the_modifier_flag_not_the_render() {
    // the static gate reads the field's own modifier flags, never a
    // prefix string-match on the rendered slice — an odd spelling can
    // no longer hide a static
    let mut s = S::boot();
    let src = "struct Counter {\npub  static COUNT: i32;\nstatic OTHER: i32;\n}\nentry fn main() -> nil {\n    let c = Counter::\n}\n";
    let items = s.complete_at("file:///t/main.rut", src, "Counter::", 1);
    let ls = labels(&items);
    assert!(
        ls.contains(&"COUNT"),
        "the oddly-spelled static rides the flag: {ls:?}"
    );
    assert!(
        ls.contains(&"OTHER"),
        "the bare static rides the flag: {ls:?}"
    );
}

#[test]
fn colon2_interface_head_and_deeper_walks_offer_nothing() {
    // an interface head: its signatures ride receivers, never `::` —
    // the known head is FINAL (empty), never the bare tier; a known
    // head with a non-matching prefix: filtered empty; a type head is
    // not a namespace: nothing descends past a member
    let mut s = S::boot();
    let uri = "file:///t/main.rut";
    let src = "interface Greeter {\nfn greet(self) -> nil;\n}\nentry fn main() -> nil {\n    let g = Greeter::\n}\n";
    let items = s.complete_at(uri, src, "Greeter::", 1);
    assert!(items.is_empty(), "{:?}", labels(&items));
    let src = "enum Color { Red, Green }\nentry fn main() -> nil {\n    let c = Color::X\n}\n";
    let items = s.complete_at(uri, src, "Color::X", 1);
    assert!(items.is_empty(), "{:?}", labels(&items));
    let src = "enum Color { Red, Green }\nentry fn main() -> nil {\n    let c = Color::Red::\n}\n";
    let items = s.complete_at(uri, src, "Color::Red::", 1);
    assert!(items.is_empty(), "{:?}", labels(&items));
}

// ---- the type tier at annotation boundaries (A3) ----

#[test]
fn the_type_tier_answers_a_struct_field_annotation() {
    // `id: u⏐` — the primitive table rides the prefix filter; the
    // keyword table, the doc's fns, and the fn-locals stay OFF
    // (values never ride a type position)
    let mut s = S::boot();
    let src =
        "struct Slot {\nid: u\n}\nfn go(ready: bool) -> nil {\n    let count = 1;\n    count\n}\n";
    let items = s.complete_at("file:///t/main.rut", src, "id: u", 1);
    let ls = labels(&items);
    for want in ["u8", "u16", "u32", "u64"] {
        assert!(
            ls.contains(&want),
            "primitive `{want}` completes at the annotation: {ls:?}"
        );
    }
    assert!(!ls.contains(&"i32"), "the prefix filters the tier: {ls:?}");
    assert!(
        !ls.contains(&"use"),
        "no keyword tier at a type position: {ls:?}"
    );
    assert!(!ls.contains(&"fn") && !ls.contains(&"let"), "{ls:?}");
    assert!(!ls.contains(&"go"), "no fns at a type position: {ls:?}");
    assert!(
        !ls.contains(&"ready") && !ls.contains(&"count"),
        "no locals at a type position: {ls:?}"
    );
    let u32 = item(&items, "u32");
    assert_eq!(u32["kind"], k::CLASS, "{}", u32);
}

#[test]
fn the_type_tier_answers_the_bare_colon_boundary() {
    // `let c: ⏐` — the lone colon: the full tier, the doc's own types
    // included, never keywords or fns
    let mut s = S::boot();
    let src = "enum Color { Red }\nentry fn main() -> nil {\n    let c: \n}\n";
    let items = s.complete_at("file:///t/main.rut", src, "let c:", 1);
    let ls = labels(&items);
    for want in ["bool", "str", "f64", "i32", "nil"] {
        assert!(ls.contains(&want), "primitive `{want}` completes: {ls:?}");
    }
    let color = item(&items, "Color");
    assert_eq!(color["kind"], k::CLASS, "{}", color);
    assert!(
        !ls.contains(&"fn") && !ls.contains(&"let"),
        "no keywords: {ls:?}"
    );
    assert!(!ls.contains(&"main"), "no fns: {ls:?}");
}

#[test]
fn type_completion_details_are_the_verbatim_heads() {
    // the detail label rides the row's verbatim `head` — the keyword,
    // the spelled modifiers and the generics exactly as written
    let mut s = S::boot();
    let src = "pub struct Stack<T> {\nitems: [T];\n}\nenum Color { Red, Green }\nentry fn main() -> nil { let s: \n}\n";
    let items = s.complete_at("file:///t/main.rut", src, "let s:", 1);
    let stack = item(&items, "Stack");
    assert_eq!(stack["detail"], "pub struct Stack<T>", "{}", stack);
    let color = item(&items, "Color");
    assert_eq!(color["detail"], "enum Color", "{}", color);
}

#[test]
fn the_type_tier_answers_the_arrow_boundary() {
    // `fn f() -> ⏐` — the return annotation rides the same tier …
    // with the partial ident prefix-filtering
    let mut s = S::boot();
    let uri = "file:///t/main.rut";
    let src = "struct Thing {\nx: i32;\n}\nfn f() -> \n";
    let items = s.complete_at(uri, src, "-> ", 1);
    let ls = labels(&items);
    assert!(ls.contains(&"i32") && ls.contains(&"Thing"), "{ls:?}");
    assert!(
        !ls.contains(&"fn") && !ls.contains(&"f"),
        "no keywords, no fns: {ls:?}"
    );
    let src = "struct Thing {\nx: i32;\n}\nfn f() -> T\n";
    let items = s.complete_at(uri, src, "-> T", 1);
    let ls = labels(&items);
    assert!(ls.contains(&"Thing"), "{ls:?}");
    assert!(
        !ls.contains(&"i32"),
        "the prefix filters the primitives: {ls:?}"
    );
}

#[test]
fn the_type_tier_answers_a_param_annotation() {
    // `fn f(x: u⏐` — parameter annotations are type positions too
    let mut s = S::boot();
    let src = "fn f(x: u) -> nil { }\n";
    let items = s.complete_at("file:///t/main.rut", src, "x: u", 1);
    let ls = labels(&items);
    assert!(ls.contains(&"u32") && ls.contains(&"u64"), "{ls:?}");
    assert!(!ls.contains(&"fn"), "{ls:?}");
}

#[test]
fn the_type_tier_enumerates_exactly_the_primitive_table() {
    // the tier's primitive rows ARE the parser's one PRIMITIVE_TYS
    // table — never a duplicated, drifting list
    let mut s = S::boot();
    let src = "entry fn main() -> nil {\n    let c: \n}\n";
    let items = s.complete_at("file:///t/main.rut", src, "let c:", 1);
    let mut got: Vec<&str> = labels(&items)
        .into_iter()
        .filter(|l| rut_ast::parser::is_primitive_ty(l))
        .collect();
    got.sort_unstable();
    let mut want = rut_ast::parser::PRIMITIVE_TYS.to_vec();
    want.sort_unstable();
    assert_eq!(got, want, "the tier's primitives are exactly PRIMITIVE_TYS");
}

both_uri_shapes! {
#[test]
fn the_type_tier_offers_the_ambient_and_imported_foreign_types() {
    // the type tier always carries the primitive table (ambient by
    // kind); core's `pub` struct completes only once the document's
    // `use` names it
    let mut s = S::boot();
    let uri = "file:///t/main.rut";
    let bare = "entry fn main() -> nil {\n    let e: \n}\n";
    let items = s.complete_at(uri, bare, "let e:", 1);
    let ls = labels(&items);
    assert!(
        ls.contains(&"str"),
        "the ambient primitive type completes: {ls:?}"
    );
    assert!(
        !ls.contains(&"Weak"),
        "the gated core type stays off: {ls:?}"
    );
    let used = "use builtin::{ Weak };\nentry fn main() -> nil {\n    let e: \n}\n";
    let items = s.complete_at(uri, used, "let e:", 1);
    assert!(
        offers(&items, "Weak"),
        "the imported core type completes: {:?}",
        labels(&items)
    );
}
}

// ---- the auto-import tier ----

#[test]
fn auto_import_offers_foreign_names_with_the_insert_edit() {
    let (io, root) = std_io_world();
    let mut s = S::with_io(&io);
    s.resolve(&[&root]);
    let uri = "file:///t/main.rut";
    let src = "entry fn main() -> nil {\n    let v = Fl\n}\n";
    let items = s.complete_at(uri, src, "Fl", 1);
    let imp = import_offer(&items, "Flow").expect("Flow auto-imports from flow");
    assert_eq!(imp["detail"], "flow::Flow — import", "{}", imp);
    assert_eq!(
        imp["sortText"], "~Flow",
        "the tier sorts after the locals: {}",
        imp
    );
    // the insert: no uses, no leading comments → top of the body, a
    // fresh line, over the SAME normalized coordinates
    let edits = imp["additionalTextEdits"].as_array().unwrap();
    assert_eq!(edits.len(), 1);
    let range = &edits[0]["range"];
    assert_eq!(pos_pair(&range["start"]), (0, 0));
    assert_eq!(range["start"], range["end"], "an insertion");
    assert_eq!(edits[0]["newText"], "use flow::Flow;\n");
}

#[test]
fn auto_import_lands_after_the_last_leading_use() {
    let (io, root) = std_io_world();
    let mut s = S::with_io(&io);
    s.resolve(&[&root]);
    let uri = "file:///t/main.rut";
    let src = "use builtin::{ NAN };\n\nentry fn main() -> nil {\n    let v = Fl\n}\n";
    let items = s.complete_at(uri, src, "Fl", 1);
    let imp = import_offer(&items, "Flow").expect("Flow auto-imports");
    let edits = imp["additionalTextEdits"].as_array().unwrap();
    // right after the leading use's `;` — column 21 of line 0 — with
    // the fresh use on the next line
    assert_eq!(pos_pair(&edits[0]["range"]["start"]), (0, 21));
    assert_eq!(edits[0]["newText"], "\nuse flow::Flow;");
}

#[test]
fn auto_import_skips_leading_comments() {
    let (io, root) = std_io_world();
    let mut s = S::with_io(&io);
    s.resolve(&[&root]);
    let uri = "file:///t/main.rut";
    let src = "// the header prose\n\nentry fn main() -> nil {\n    let v = Fl\n}\n";
    let items = s.complete_at(uri, src, "Fl", 1);
    let imp = import_offer(&items, "Flow").expect("Flow auto-imports");
    let edits = imp["additionalTextEdits"].as_array().unwrap();
    // top of the file BODY — after the comment block and the blank
    assert_eq!(pos_pair(&edits[0]["range"]["start"]), (2, 0));
    assert_eq!(edits[0]["newText"], "use flow::Flow;\n");
}

#[test]
fn already_imported_names_are_not_re_offered() {
    let (io, root) = std_io_world();
    let mut s = S::with_io(&io);
    s.resolve(&[&root]);
    let uri = "file:///t/main.rut";
    let src = "use flow::{ Flow };\nentry fn main() -> nil {\n    let v = Fl\n}\n";
    let items = s.complete_at(uri, src, "Fl", 1);
    // the name still completes (the bare tier), but NO import edit
    // rides it — the document already imports it
    assert!(
        import_offer(&items, "Flow").is_none(),
        "the already-imported name must not re-offer: {:?}",
        labels(&items)
    );
}

// ---- the type slot offers the import (the unbound-name law) ----

both_uri_shapes! {
#[test]
fn a_type_slot_offers_the_auto_import() {
    // the law: an unbound name offers the use line that binds it — a
    // TYPE slot included. The four annotation shapes (param, return,
    // let annotation, struct field) each merge the auto-import tier's
    // Type rows beside the type tier, with the same insert the bare
    // tier carries.
    let (io, root) = std_io_world();
    let mut s = S::with_io(&io);
    s.resolve(&[&root]);
    let uri = "file:///t/main.rut";
    for (src, needle) in [
        ("fn f(x: Fl) -> nil {\n}\n", "x: Fl"),
        ("fn f() -> Fl {\n    return nil;\n}\n", "-> Fl"),
        ("entry fn main() -> nil {\n    let c: Fl\n}\n", ": Fl"),
        ("struct S {\n    inner: Fl\n}\n", ": Fl"),
    ] {
        let items = s.complete_at(uri, src, needle, 1);
        let imp = import_offer(&items, "Flow").unwrap_or_else(|| {
            panic!(
                "no `Flow` import offer at `{needle}`: {:?}",
                labels(&items)
            )
        });
        assert_eq!(
            imp["detail"], "flow::Flow — import",
            "at `{needle}`"
        );
        assert_eq!(
            imp["sortText"], "~Flow",
            "the tier sorts after the locals at `{needle}`",
        );
        let edits = imp["additionalTextEdits"].as_array().unwrap();
        assert_eq!(edits.len(), 1, "exactly one edit at `{needle}`");
        // no leading uses, no leading comments → top of the body
        assert_eq!(pos_pair(&edits[0]["range"]["start"]), (0, 0), "at `{needle}`");
        assert_eq!(
            edits[0]["newText"], "use flow::Flow;\n",
            "at `{needle}`"
        );
    }
}
}

#[test]
fn a_type_slot_offers_no_value_import() {
    // the slot is the compiler's cut: json's pub fn `decode_json`
    // never rides a type slot — the Type ask filters the tier to
    // types, and the answered labels stay types
    let (io, root) = std_io_world();
    let mut s = S::with_io(&io);
    s.resolve(&[&root]);
    let uri = "file:///t/main.rut";
    let src = "entry fn main() -> nil {\n    let e: decodeJso\n}\n";
    let items = s.complete_at(uri, src, ": decodeJso", 1);
    assert!(
        import_offer(&items, "decode_json").is_none(),
        "a fn never rides a type slot: {:?}",
        labels(&items)
    );
    for it in &items {
        let kind = it["kind"].as_i64().expect("every item spells a kind");
        assert!(
            kind == k::CLASS || kind == k::INTERFACE,
            "a value row leaked onto a type slot: {}",
            it
        );
    }
}

#[test]
fn the_empty_type_slot_offers_the_import() {
    // `let v: ⏐` — the empty prefix matches everything: the foreign
    // pub types ride beside the primitives, inserts and all
    let (io, root) = std_io_world();
    let mut s = S::with_io(&io);
    s.resolve(&[&root]);
    let uri = "file:///t/main.rut";
    let src = "entry fn main() -> nil {\n    let v: \n}\n";
    let items = s.complete_at(uri, src, "let v:", 1);
    assert!(
        offers(&items, "u32"),
        "the primitives stay: {:?}",
        labels(&items)
    );
    let imp = import_offer(&items, "Flow").expect("the empty slot offers the import");
    assert_eq!(imp["detail"], "flow::Flow — import", "{}", imp);
}

// ---- construction-call inference + the dot guard ----

#[test]
fn ctor_member_call_binding_completes_the_ink_surface() {
    // `let log = Logger::new("h")` — the construction member call
    // types the binding from the indexed struct (v31: `Logger(..)` is
    // the newtype's mint only — a braced struct constructs through its
    // member), so `log.` lists the impl methods
    // (new/debug/info/warn/error)
    let (io, root) = std_io_world();
    let mut s = S::with_io(&io);
    s.resolve(&[&root]);
    let doc = "fn go() -> nil {\n    let log = Logger::new(\"h\");\n    log.\n}\n";
    let items = s.complete_at("file:///t/main.rut", doc, "log.", 1);
    let ls = labels(&items);
    for want in ["new", "debug", "info", "warn", "error"] {
        assert!(
            ls.contains(&want),
            "`{want}` completes through the member-call binding: {ls:?}"
        );
    }
    // the bare tier's free fns never dump into a member position
    // (the strbuild dep's fns ride the same fixture chain)
    assert!(!ls.contains(&"abs"), "no free-fn dump after a dot: {ls:?}");
}

#[test]
fn dot_guard_unknown_receiver_is_empty() {
    // `someUnknown.` — the receiver resolves to nothing: an EMPTY
    // list, never the keyword/host-fn dump (a miss is an empty list)
    let mut s = S::boot();
    mount_std(&mut s);
    let doc = "fn go() -> nil {\n    someUnknown.\n}\n";
    let items = s.complete_at("file:///t/main.rut", doc, "someUnknown.", 1);
    assert!(
        items.is_empty(),
        "an unresolved receiver completes nothing: {:?}",
        labels(&items)
    );
}

#[test]
fn dot_guard_non_name_receiver_is_empty() {
    // `probe().` — the token before the dot is not a name the tiers
    // understand; the text-backed dot guard keeps the bare tier out
    let mut s = S::boot();
    let doc = "fn go() -> nil {\n    let x = probe().\n}\n";
    let items = s.complete_at("file:///t/main.rut", doc, "probe().", 1);
    assert!(items.is_empty(), "{:?}", labels(&items));
}

// ---- the locals tier (plan3 phase 1, A1) ----

#[test]
fn locals_complete_at_a_bare_position_ahead_of_the_keywords() {
    // `che⏐` mid-block: the fn-local `checked` and the param `ready`
    // ride their own kinds, ahead of the keyword table
    let mut s = S::boot();
    let src = "fn go(ready: bool) -> nil {\n    let checked: str = \" \";\n    che\n}\n";
    let items = s.complete_at("file:///t/main.rut", src, "    che", 1);
    let ls = labels(&items);
    assert!(ls.contains(&"checked"), "the local completes: {ls:?}");
    assert!(ls.contains(&"ready"), "the param completes: {ls:?}");
    let checked = item(&items, "checked");
    assert_eq!(checked["kind"], k::VARIABLE, "{}", checked);
    let detail = checked["detail"].as_str().unwrap();
    assert!(
        detail.contains("let binding") && detail.contains("str"),
        "{detail}"
    );
    let ready = item(&items, "ready");
    assert_eq!(
        ready["kind"],
        k::VARIABLE,
        "the parameter rides the variable icon: {}",
        ready
    );
    // ahead of the keyword table
    let checked_at = items.iter().position(|c| c["label"] == "checked").unwrap();
    let let_kw_at = items.iter().position(|c| c["label"] == "let").unwrap();
    assert!(checked_at < let_kw_at, "locals ride ahead of the keywords");
}

#[test]
fn locals_offer_loop_variables_where_their_scope_reaches() {
    // the for-of var inside its body; the for-c counter inside the
    // cond/update too (its scope is the whole loop statement)
    let mut s = S::boot();
    let uri = "file:///t/main.rut";
    let src = "fn go(xs: [i32]) -> nil {\n    for (let v of xs) {\n        vv\n    }\n}\n";
    let items = s.complete_at(uri, src, "        vv", 1);
    let v = item(&items, "v");
    assert_eq!(v["kind"], k::VARIABLE, "{}", v);
    assert!(
        v["detail"].as_str().unwrap().contains("loop variable"),
        "{}",
        v
    );

    let src = "fn go(n: i32) -> nil {\n    let sum = 0;\n    for (let i = 0; i < n; i += su) {\n        sum += i;\n    }\n}\n";
    // `su` inside the UPDATE — the counter `i` and the outer `sum`
    // both still in scope
    let items = s.complete_at(uri, src, "i += su", 1);
    let ls = labels(&items);
    assert!(
        ls.contains(&"i"),
        "the counter completes in the update: {ls:?}"
    );
    assert!(ls.contains(&"sum"), "{ls:?}");
    assert!(ls.contains(&"n"), "the param reaches the loop: {ls:?}");
    let i = item(&items, "i");
    assert!(i["detail"].as_str().unwrap().contains("i32"), "{}", i);
}

#[test]
fn locals_shadow_inside_and_exit_their_scope() {
    // inside the if-block the INNER `flag` wins (one entry per name,
    // the innermost in-scope declaration rides); a binding declared
    // INSIDE the block is gone past it, while the fn-wide param rides
    let mut s = S::boot();
    let uri = "file:///t/main.rut";
    let src = "fn go(ready: bool) -> nil {\n    let flag: str = \"a\";\n    if (ready) {\n        let flag: i32 = 1;\n        fl\n    }\n    fl\n}\n";
    let items = s.complete_at(uri, src, "        fl", 1);
    let flag = item(&items, "flag");
    assert!(
        flag["detail"].as_str().unwrap().contains("i32"),
        "the inner shadow wins inside its scope: {}",
        flag
    );
    let src = "fn go(ready: bool) -> nil {\n    if (ready) {\n        let tmp: i32 = 1;\n        tm\n    }\n    tm\n}\n";
    let items = s.complete_at(uri, src, "        tm", 1);
    assert!(
        offers(&items, "tmp"),
        "inside its block the local completes"
    );
    let items = s.complete_at(uri, src, "    tm", 2);
    let ls = labels(&items);
    assert!(
        !ls.contains(&"tmp"),
        "the binding does not leak past its block: {ls:?}"
    );
    assert!(
        ls.contains(&"ready"),
        "the fn-wide param rides past the block: {ls:?}"
    );
}

#[test]
fn locals_skip_their_own_declaration_ident() {
    // the cursor inside the declaring ident — `let ch⏐e` — never
    // offers the name being typed; a use after the decl does
    let mut s = S::boot();
    let uri = "file:///t/main.rut";
    let src = "fn go() -> nil {\n    let che = 1;\n}\n";
    let items = s.complete_at(uri, src, "let ch", 1);
    let ls = labels(&items);
    assert!(
        !ls.contains(&"che"),
        "the declaration's own ident stays off"
    );
    assert!(!ls.contains(&"ch"), "the half-typed name stays off: {ls:?}");
    let src = "fn go() -> nil {\n    let che = 1;\n    che\n}\n";
    let items = s.complete_at(uri, src, "    che", 1);
    assert!(offers(&items, "che"), "{:?}", labels(&items));
}

// ---- the end-of-buffer scope fix (plan3 phase 1, A7) ----

/// the List probe doc's head — a type with a field and an impl
/// method for the member tier to answer with
const EOF_LIST_HEAD: &str = "\
struct List {
    items: i32;

    fn count(self) -> i32 { return 0; }
}
";

#[test]
fn member_completion_survives_the_end_of_buffer() {
    // THE regression: the text ends EXACTLY at the incomplete stmt
    let mut s = S::boot();
    let uri = "file:///t/main.rut";
    let src = format!("{EOF_LIST_HEAD}fn go() -> nil {{\n    let list = List.new();\n    list.");
    let items = s.complete_at(uri, &src, "    list.", 1);
    let ls = labels(&items);
    assert!(ls.contains(&"items"), "the field completes at EOF: {ls:?}");
    assert!(ls.contains(&"count"), "the method completes at EOF: {ls:?}");
    assert!(!ls.contains(&"fn"), "no keyword dump after a dot: {ls:?}");

    // one trailing newline — the same hole (the block span still
    // ends at the EOF token)
    let src = format!("{EOF_LIST_HEAD}fn go() -> nil {{\n    let list = List.new();\n    list.\n");
    let items = s.complete_at(uri, &src, "    list.", 1);
    let ls = labels(&items);
    assert!(
        ls.contains(&"items") && ls.contains(&"count"),
        "the member list survives the newline: {ls:?}"
    );

    // last stmt before `}` — the closed-block shape guards today's
    // behavior behind the fix
    let src =
        format!("{EOF_LIST_HEAD}fn go() -> nil {{\n    let list = List.new();\n    list.\n}}\n");
    let items = s.complete_at(uri, &src, "    list.", 1);
    let ls = labels(&items);
    assert!(ls.contains(&"items") && ls.contains(&"count"), "{ls:?}");
}

#[test]
fn locals_complete_at_the_end_of_buffer() {
    // A1 at EOF (post-A7): the doc ends mid-statement
    let mut s = S::boot();
    let uri = "file:///t/main.rut";
    let src = "fn go() -> nil {\n    let checked: str = \" \";\n    che";
    let items = s.complete_at(uri, src, "    che", 1);
    let ls = labels(&items);
    assert!(
        ls.contains(&"checked"),
        "the local completes at EOF: {ls:?}"
    );

    // the receiver itself still resolves for member completion when
    // the receiver is the LAST thing before the cursor
    let src = format!("{EOF_LIST_HEAD}fn go() -> nil {{\n    let list = List.new();\n    li");
    let items = s.complete_at(uri, &src, "    li", 1);
    assert!(
        offers(&items, "list"),
        "the local completes at EOF: {:?}",
        labels(&items)
    );
}

#[test]
fn the_end_of_buffer_extension_never_leaks_a_closed_block() {
    // a REAL `}` ends the scope exactly as before: the cursor past it
    // (at the source end) sees no fn-local — no leak out of the
    // closed block, with or without a trailing newline
    let mut s = S::boot();
    let uri = "file:///t/main.rut";
    for (src, needle, occ) in [
        (
            "fn go() -> nil {\n    let checked: str = \" \";\n}\n",
            "}\n",
            1usize,
        ),
        ("fn go() -> nil {\n    let checked: str = \" \";\n}", "}", 1),
    ] {
        let items = s.complete_at(uri, src, needle, occ);
        let ls = labels(&items);
        assert!(
            !ls.contains(&"checked"),
            "no leak past a closed block ({src:?}): {ls:?}"
        );
    }
    // and a closed first fn never leaks into an unterminated second
    let src = "fn a() -> nil {\n    let alpha: i32 = 1;\n}\nfn b() -> nil {\n    let beta: i32 = 2;\n    be";
    let items = s.complete_at(uri, src, "    be", 1);
    let ls = labels(&items);
    assert!(
        ls.contains(&"beta"),
        "the unterminated fn's local completes: {ls:?}"
    );
    assert!(
        !ls.contains(&"alpha"),
        "the closed fn's local stays in: {ls:?}"
    );
}

// ---- the mid-typing edge: the trailing dot at end-of-line, the
//      follower statement below (the member law, phase 2) ----

/// the mid-typing edge's head — a `Response` face with a field and
/// two impl methods for the member tier to enumerate
const RESP_HEAD: &str = "\
struct Response {
    n: i32;

    pub fn status(self) -> i32 { return 200; }
    pub fn ok(self) -> bool { return true; }
}
";

#[test]
fn member_completion_survives_the_next_statement() {
    // THE regression: the dot keystroke lands at END-OF-LINE with the
    // follower statement below. The old grammar ate the follower's
    // head token as the member name — the member span moved BELOW the
    // cursor, `member_pos` refused, and the one broken query in a
    // mounted world answered empty. The member law now materializes
    // the rung (`member: None`), the follower parses whole, and the
    // full member list answers at the cursor.
    let mut s = S::boot();
    let uri = "file:///t/main.rut";

    // the verbatim user shape: a reserved-led follower (`const`) —
    // the shape that used to steal `const` into the tree
    let src = format!(
        "{RESP_HEAD}fn go() -> nil {{\n    const resp: Response = Response {{ n: 1 }};\n\n    const x = resp.\n    const s = resp.status();\n}}\n"
    );
    let a = s.analyze(uri, &src);
    let msgs: Vec<&str> = a["diags"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["message"].as_str().unwrap())
        .collect();
    assert_eq!(
        msgs.len(),
        2,
        "the member law + the honest `;` gap — the swallow's noise stays gone: {msgs:?}"
    );
    assert!(
        msgs[0].contains("expected a member name"),
        "the member law's diag rides the envelope: {msgs:?}"
    );
    assert!(
        msgs[1].contains("expected `;`"),
        "the honest `;` gap of the statement being typed: {msgs:?}"
    );
    let items = s.complete_at(uri, &src, "const x = resp.", 1);
    let ls = labels(&items);
    assert!(
        ls.contains(&"status"),
        "the member list answers at the mid-typing dot: {ls:?}"
    );
    assert!(
        ls.contains(&"ok"),
        "the full surface answers, not a filtered guess: {ls:?}"
    );
    assert!(!ls.contains(&"fn"), "no keyword dump after a dot: {ls:?}");

    // the ident-led follower (`log.info(..);`) — the shape that used
    // to swallow into a CLEAN parse (`resp.log.info(..)`): zero
    // diagnostics, the member span on the next line, an empty answer.
    // The guard now refuses the later-line member; the list answers
    // and the law's diag names the line, at the dot.
    let src = format!(
        "{RESP_HEAD}fn go() -> nil {{\n    const resp: Response = Response {{ n: 1 }};\n\n    const x = resp.\n    log.info(\"hi\");\n}}\n"
    );
    let a = s.analyze(uri, &src);
    let msgs: Vec<&str> = a["diags"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["message"].as_str().unwrap())
        .collect();
    assert_eq!(
        msgs.len(),
        2,
        "the member law + the honest `;` gap — the clean swallow's zero-diag lie stays gone: {msgs:?}"
    );
    assert!(
        msgs[0].contains("a member name must stay on its '.''s line"),
        "the line law's diag rides the envelope: {msgs:?}"
    );
    assert!(
        msgs[1].contains("expected `;`"),
        "the honest `;` gap of the statement being typed: {msgs:?}"
    );
    let items = s.complete_at(uri, &src, "const x = resp.", 1);
    let ls = labels(&items);
    assert!(
        ls.contains(&"status") && ls.contains(&"ok"),
        "the list answers over the ident-led follower: {ls:?}"
    );

    // the typed-member control: a SAME-LINE member never over-refuses
    // — the `s` prefix filters the surface to exactly `status`
    let src = format!(
        "{RESP_HEAD}fn go() -> nil {{\n    const resp: Response = Response {{ n: 1 }};\n    const x = resp.s\n}}\n"
    );
    let items = s.complete_at(uri, &src, "const x = resp.s", 1);
    let ls = labels(&items);
    assert!(
        ls.contains(&"status"),
        "the same-line member completes through the guard: {ls:?}"
    );
    assert!(!ls.contains(&"ok"), "the `s` prefix filters: {ls:?}");
    assert!(!ls.contains(&"n"), "the `s` prefix filters: {ls:?}");

    // THE KEYSTROKE pin: the doc stored as `const x = resp;`, the
    // complete door carrying the dot-inserted `const x = resp.;` —
    // the incremental sync (`Edit::between` → `Doc::edit`) the
    // editor's dot keystroke actually rides; the analyze-and-complete-
    // same-text shape never exercises it. The `;` after the dot
    // refuses the member door → the rung → the full list.
    let done = format!(
        "{RESP_HEAD}fn go() -> nil {{\n    const resp: Response = Response {{ n: 1 }};\n    const x = resp;\n}}\n"
    );
    s.analyze(uri, &done);
    let typed = done.replace("const x = resp;", "const x = resp.;");
    let (l, c) = pos_after(&typed, "const x = resp.", 1);
    let items = s.complete_pos(uri, &typed, l, c);
    let ls = labels(&items);
    assert!(
        ls.contains(&"status") && ls.contains(&"ok"),
        "the dot keystroke's incremental sync answers the list: {ls:?}"
    );
}

both_uri_shapes! {
#[test]
fn member_completion_steps_through_self_ret_chains() {
    // the builder-chain law: an impl method's `-> Self` rung answers
    // the impl's target type, so the next dot enumerates the same
    // surface — the single ring and the multi-ring chain alike. The
    // chain's root is the constructor method (no call form exists).
    let mut s = S::boot();
    s.index_mod_at(
        "file:///deps/things/mod.rut",
        "things",
        "",
        "pub struct Thing {\n inner: i32;\npub fn new(v: i32) -> Self { return Self { inner: v }; }\npub fn m(self) -> Self { return self; }\npub fn done(self) -> i32 { return 1; }\n}\n",
    );
    let uri = "file:///t/main.rut";
    let src = "use things::{ Thing };\nentry fn main() -> nil {\n    Thing::new(1).m().\n}\n";
    let items = s.complete_at(uri, src, "Thing::new(1).m().", 1);
    let ls = labels(&items);
    assert!(
        ls.contains(&"m") && ls.contains(&"done"),
        "the `-> Self` rung completes the impl surface: {ls:?}"
    );

    // `m` answers `Self`, so the second ring steps to the same type
    let src = "use things::{ Thing };\nentry fn main() -> nil {\n    Thing::new(1).m().m().\n}\n";
    let items = s.complete_at(uri, src, "Thing::new(1).m().m().", 1);
    let ls = labels(&items);
    assert!(
        ls.contains(&"m") && ls.contains(&"done"),
        "the chain steps through both rungs: {ls:?}"
    );
}
}

both_uri_shapes! {
#[test]
fn http_builder_chain_completes_after_self_steps() {
    // the regression lock for the report: the REAL std http lane
    // mounted as the dep (its cross-`use`s are inert here — the
    // member tier never walks them), the user's statement verbatim.
    // Every `-> Self` rung steps the receiver: the dot after
    // `.header(..)` offers the builder's surface — and NOT a
    // `Request`-only member, proving the type actually stepped to
    // `RequestBuilder` rather than dumping a bare name
    let mut s = S::boot();
    s.index_mod_at(
        "rut/http/src/mod.rut",
        "http",
        "",
        include_str!("../../../rut/http/src/mod.rut"),
    );
    let uri = "file:///t/main.rut";
    let src = "use http::HttpClient;\nentry fn main() -> nil {\n    let r = HttpClient::new().request()\n        .header(\"Content-Type\", \"application/json\").\n}\n";
    let items = s.complete_at(uri, src, "application/json\").", 1);
    let ls = labels(&items);
    for want in ["method", "url", "header", "body", "build"] {
        assert!(
            ls.contains(&want),
            "`{want}` rides the builder surface: {ls:?}"
        );
    }
    assert!(
        !ls.contains(&"send"),
        "a `Request`-only member must not offer: {ls:?}"
    );
}
}

// ---- round 4: the rut-new layout — the enumeration gates ride the
//      file scope's own resolve ----

both_uri_shapes! {
    #[test]
    fn the_bare_and_type_tiers_offer_an_intra_package_use_binding() {
        // `use m::{ mk }` binds `mk` in this file: the bare tier
        // offers it like any bound name — with NO import edit (the
        // auto-import tier's duplicate loses the label dedup); the
        // type tier offers the use-bound type; the own-package name
        // as the head binds the same way
        let (mut s, _io) = rut_new::boot();
        let uri = rut_new::at("src/child/mod.rut");
        let src = "use m::{ mk };\nfn k() -> i32 { return mk }\n";
        let items = s.complete_at(&uri, src, "return mk", 1);
        let it = item(&items, "mk");
        assert!(
            it["additionalTextEdits"].is_null(),
            "already bound — no import edit: {it}"
        );
        let src = "use app::{ rootfn };\nfn k() -> i32 { return root }\n";
        let items = s.complete_at(&uri, src, "return root", 1);
        let it = item(&items, "rootfn");
        assert!(it["additionalTextEdits"].is_null(), "{it}");
        let src = "use m::{ Counter };\nfn k(c: Cou) -> i32 { return 0; }\n";
        let items = s.complete_at(&uri, src, "fn k(c: Cou", 1);
        assert!(offers(&items, "Counter"), "the use-bound type: {items:?}");
        assert!(!offers(&items, "secret"), "a private never rides: {items:?}");
    }
}

both_uri_shapes! {
    #[test]
    fn the_own_pkg_head_lists_the_root_never_the_open_document() {
        // DEFECT 1's completion face: `use app::{ ⏐` and `app::⏐` in a
        // child list the ROOT module's names — never the open
        // document's own decls (what the fuzzy root landing offered)
        let (mut s, _io) = rut_new::boot();
        let uri = rut_new::at("src/child/mod.rut");
        let src = "pub fn ownname() -> i32 { return 1; }\nuse app::{ \nfn k() -> i32 { return 0; }\n";
        let items = s.complete_at(&uri, src, "use app::{ ", 1);
        assert!(offers(&items, "LIMIT") && offers(&items, "rootfn"), "the root's names: {items:?}");
        assert!(!offers(&items, "ownname"), "the open document's decl is no export of the root: {items:?}");
        let src = "pub fn ownname() -> i32 { return 1; }\nfn k() -> i32 { return app:: }\n";
        let items = s.complete_at(&uri, src, "return app::", 1);
        assert!(offers(&items, "LIMIT") && offers(&items, "m"), "{items:?}");
        assert!(!offers(&items, "ownname"), "{items:?}");
    }
}

#[test]
fn the_typed_prefix_rides_the_cursor_s_own_name_span() {
    // DELTA (Act 4 — the prefix is the ONE classification's name span):
    // the base tree's prefix walk only knew paths/lets/params, so at a
    // `for` variable's own name the typed prefix rode empty and the
    // auto-import tier offered every foreign name (RED there: `Flow`).
    // The cursor's Decl span carries the prefix now.
    let (io, root) = std_io_world();
    let mut s = S::with_io(&io);
    s.resolve(&[&root]);
    let uri = "file:///t/main.rut";
    let src = "entry fn main() -> nil {\n    let xs = [1];\n    for (let n of xs) {\n    }\n}\n";
    // the caret past the typed `n` (the name's own end byte)
    let (pl, pc) = S::pos_at_byte(src, byte_of(src, "let n", 1) + 5);
    let items = s.complete_pos(uri, src, pl, pc);
    assert!(
        import_offer(&items, "Flow").is_none(),
        "the prefix filters the foreign tier: {:?}",
        labels(&items)
    );
    assert!(
        offers(&items, "nil"),
        "the bare tier still stands: {:?}",
        labels(&items)
    );
}

// ---- phase 6 task A: one declaration or nothing (F40, F59) ----

both_uri_shapes! {
#[test]
fn a_deps_module_const_is_no_bound_name_of_the_bare_tier() {
    // law 6 / F40's completion face: the file scope's cross-package
    // sweep keeps only the asking file's own package's module consts
    // (the compiler refuses the import), so the imported name is no
    // row the bare tier could enumerate — and the auto-import tier
    // never re-offers a name the document already imports
    let (mut s, _io) = rut_new::boot();
    let uri = rut_new::at("src/child/mod.rut");
    let src = "use calc::math::{ CPI };\nfn k() -> f64 { return CP }\n";
    let items = s.complete_at(&uri, src, "return CP", 1);
    assert!(
        !offers(&items, "CPI"),
        "a dep's module const is no bound name: {:?}",
        labels(&items)
    );
    // the control: the same module's pub fn IS the bound name
    let src = "use calc::math::{ cmk };\nfn k() -> i32 { return cm }\n";
    let items = s.complete_at(&uri, src, "return cm", 1);
    assert!(offers(&items, "cmk"), "the dep's pub fn binds: {items:?}");
}
}

both_uri_shapes! {
#[test]
fn a_computed_head_with_two_same_named_mounted_types_answers_nothing() {
    // law 6 / F59: a COMPUTED type head (the member-call binding `w`,
    // whose type nothing spells) resolves through the doc's import
    // pkgs, the world's flat sweep the fallback — and the fallback
    // answers ONE declaration or NOTHING. Two mounted packages declare
    // `Widget`: a pick between them is the one-name law's refusal, so
    // the member tier is empty
    let mut s = S::boot();
    s.index_mod_at(
        "file:///deps/aa/mod.rut",
        "aa",
        "",
        "pub struct Widget {\n    n: i32,\n\n    pub fn new(n: i32) -> Self { return Self { n: n }; }\n    pub fn aaa(self) -> i32 { return self.n + 1; }\n}\n",
    );
    s.index_mod_at(
        "file:///deps/bb/mod.rut",
        "bb",
        "",
        "pub struct Widget {\n    n: i32,\n\n    pub fn new(n: i32) -> Self { return Self { n: n }; }\n    pub fn bbb(self) -> i32 { return self.n + 2; }\n}\n",
    );
    let uri = "file:///ws/app/src/mod.rut";
    let src = "entry fn main() -> nil {\n    let w = Widget::new(1);\n    w.\n}\n";
    let items = s.complete_at(uri, src, "w.", 1);
    assert!(
        items.is_empty(),
        "two same-named mounted types answer nothing: {:?}",
        labels(&items)
    );
    // the control: the SAME question with ONE candidate answers its
    // members (the fallback lane is alive — it is no pick)
    let mut s = S::boot();
    s.index_mod_at(
        "file:///deps/aa/mod.rut",
        "aa",
        "",
        "pub struct Widget {\n    n: i32,\n\n    pub fn new(n: i32) -> Self { return Self { n: n }; }\n    pub fn aaa(self) -> i32 { return self.n + 1; }\n}\n",
    );
    let items = s.complete_at(uri, src, "w.", 1);
    assert!(offers(&items, "aaa"), "one candidate answers: {items:?}");
}
}

// ---- the const-offer gate (F81 + F82): the compiler's own crossing law ----

both_uri_shapes! {
#[test]
fn an_auto_import_tier_offers_no_foreign_module_const() {
    // law 6 / F81: the auto-import tier proposed `use calc::{CPI}` —
    // the import the compiler refuses (`program.rs`: "a module const
    // does not cross package surfaces; it binds only inside its own
    // package" — probed live: the run errors naming exactly that). The
    // tier's lets loop rides `pkg::same_pkg`: only the asking file's
    // own package answers a const (a host surface carries none — the
    // host-const lane died with calc_host). The types and fns loops
    // are untouched: pub types and fns DO cross packages (the control).
    let (mut s, _io) = rut_new::boot();
    let uri = rut_new::at("src/child/mod.rut");
    let src = "fn k() -> f64 { return CP }\n";
    let items = s.complete_at(&uri, src, "return CP", 1);
    assert!(
        import_offer(&items, "CPI").is_none(),
        "a foreign module const is no import offer: {:?}",
        labels(&items)
    );
    // the control: the same dep's pub fn still rides the tier
    let src = "fn k() -> i32 { return cm }\n";
    let items = s.complete_at(&uri, src, "return cm", 1);
    assert!(
        import_offer(&items, "cmk").is_some(),
        "a foreign pub fn is still offered: {:?}",
        labels(&items)
    );
}
}

both_uri_shapes! {
#[test]
fn a_qualified_use_tier_answers_no_foreign_module_const() {
    // law 6 / F82: `use calc::math::{CP⏐` — the walked surface's Let
    // rows rode the enumeration, answering `CPI` — the leaf import the
    // compiler refuses (the same crossing law as F81). The Const push
    // rides `pkg::same_pkg` (a host surface carries no consts — the
    // host-const lane died with calc_host);
    // the walked pub fn still answers (the control).
    let (mut s, _io) = rut_new::boot();
    let uri = rut_new::at("src/child/mod.rut");
    let items = s.complete_pos(&uri, "use calc::math::{CP", 0, 19);
    assert!(
        !offers(&items, "CPI"),
        "a foreign module const is no use-tier row: {:?}",
        labels(&items)
    );
    // the control: the walked module's pub fn still answers
    let items = s.complete_pos(&uri, "use calc::math::{c", 0, 18);
    let ls = labels(&items);
    assert!(ls.contains(&"cmk"), "the walked pub fn answers: {ls:?}");
    assert!(!ls.contains(&"CPI"), "no foreign const beside it: {ls:?}");
}
}
