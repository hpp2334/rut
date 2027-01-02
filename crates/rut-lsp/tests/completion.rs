//! Completion's gate — every tier through the `complete` envelope:
//! the member tier (impl methods + fields, the foreign-interface and
//! core `pub` gates), the bare tier (keyword table, honest foreign
//! scope, the auto-import offers with their insert edits), the
//! import tiers (specifiers, clause exports, re-exports, the module-tree
//! walk, the own-package head), the `::` tiers (enum members, dep
//! statics, associated fns, the static gate), the type tier at
//! annotation boundaries, and the dot guards.

mod common;

use common::*;
use serde_json::Value;
use std::rc::Rc;

/// the gadget dep — a module-file pkg stamped through the scan lane:
/// root (`""`) re-exporting `layout` + `secret`; `layout` re-exporting
/// `grid` with a public struct, a private fn, and a public(pkg) fn;
/// `layout/grid` and `secret` leaves
fn mount_gadget_dep(s: &mut S) {
    s.index_file_at(
        "file:///deps/gadgets/index.rut",
        "export * as layout from \"./layout\";\nexport function tag() -> int32 { return 1; }\n",
        Some("gadgets"),
        "index.rut",
    );
    s.index_file_at("file:///deps/gadgets/layout/index.rut", "export * as grid from \"./grid\";\nexport struct Column {\n    w: int32;\n}\nfunction internal() -> int32 { return 2; }\nexport(pkg) function for_parent() -> int32 { return 3; }\n", Some("gadgets"), "layout/index.rut");
    s.index_file_at("file:///deps/gadgets/layout/grid/index.rut", "export struct Cell {\n    x: int32;\n}\nexport function mk() -> Cell { return Cell { x: 1 }; }\n", Some("gadgets"), "layout/grid/index.rut");
    s.index_file_at(
        "file:///deps/gadgets/secret.rut",
        "export function open() -> int32 { return 4; }\nfunction hidden() -> int32 { return 5; }\n",
        Some("gadgets"),
        "secret/index.rut",
    );
}

/// the re-export fixture: `mid`'s root and its `sub` module each `pub
/// use` names off `util` (and keep a private use — the crossed tier's
/// control)
fn mount_mid_dep(s: &mut S) {
    s.index_file_at("file:///deps/mid/index.rut", "export * as sub from \"./sub\";\nexport { helper, Widget } from \"util\";\nimport { secret_root } from \"util\";\n", Some("mid"), "index.rut");
    s.index_file_at(
        "file:///deps/mid/sub/index.rut",
        "export { tag } from \"util\";\nimport { secret_sub } from \"util\";\n",
        Some("mid"),
        "sub/index.rut",
    );
}

/// the std chain the public lane serves: the ambient prelude (mounted
/// at boot) plus the repo's own std sources as ordinary dep fixtures
/// (nothing about std is special). The names the doc's own manifest
/// declares ride the WALK's seeded set (`declare_direct`).
fn mount_std(s: &mut S) {
    s.index_file_at(
        "file:///std/flow/index.rut",
        include_str!("../../../pkgs/flow/rut/src/index.rut"),
        Some("flow"),
        "index.rut",
    );
    s.index_file_at(
        "file:///std/json/index.rut",
        include_str!("../../../pkgs/json/rut/src/index.rut"),
        Some("json"),
        "index.rut",
    );
    s.index_file_at(
        "file:///std/ink/index.rut",
        include_str!("../../../pkgs/ink/rut/src/index.rut"),
        Some("ink"),
        "index.rut",
    );
}

/// the std chain AS the io world: the repo's real sources laid under
/// `/ws/<name>/` with name-only manifests, the root declaring all
/// three — the walk mounts each named AND seeds the direct-dep set in
/// one move (the auto-import tier's live gate beside its offers)
fn std_io_world() -> (Rc<MemIo>, String) {
    let mut io = MemIo::default();
    let three = ["flow", "json", "ink"];
    let deps = format!(
        "{{{}}}",
        three
            .iter()
            .map(|n| format!("\"{n}\": {{\"path\": \"/ws/{n}\"}}"))
            .collect::<Vec<_>>()
            .join(",")
    );
    io.put(
        "/ws/proj/rut.jsonc",
        &format!("{{\n  \"name\": \"proj\",\n  \"deps\": {deps}\n}}\n"),
    );
    io.put(
        "/ws/proj/src/index.rut",
        "offer function main() -> nil {\n}\n",
    );
    let srcs: &[(&str, &str)] = &[
        ("flow", include_str!("../../../pkgs/flow/rut/src/index.rut")),
        ("json", include_str!("../../../pkgs/json/rut/src/index.rut")),
        ("ink", include_str!("../../../pkgs/ink/rut/src/index.rut")),
    ];
    for (n, src) in srcs {
        io.put(
            &format!("/ws/{n}/rut.jsonc"),
            &format!("{{\n  \"name\": \"{n}\"\n}}\n"),
        );
        io.put(&format!("/ws/{n}/src/index.rut"), src);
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
    io.put(
        "/ws/proj/rut.jsonc",
        &format!("{{\n  \"name\": \"proj\",\n  \"deps\": {deps}\n}}\n"),
    );
    for n in names {
        io.put(
            &format!("/ws/{n}/rut.jsonc"),
            &format!("{{\n  \"name\": \"{n}\"\n}}\n"),
        );
        io.put(
            &format!("/ws/{n}/src/index.rut"),
            &format!("export function {n}_tag() -> int32 {{\n    return 1;\n}}\n"),
        );
    }
    (Rc::new(io), "/ws/proj".to_string())
}

/// the transitive world — the module-tier twin of the auto-import
/// twin's world: the root declares `http` + `pads` (path deps) while
/// `http`'s OWN manifest declares `relay` — the walk mounts it
/// (transitive by design; goto-def into http's files needs it), but
/// the root never declared it, so the compiler refuses `use
/// relay::…` (the D5 diagnostic)
fn transitive_world() -> (Rc<MemIo>, String) {
    let mut io = MemIo::default();
    io.put(
        "/ws/proj/rut.jsonc",
        "{\n  \"name\": \"proj\",\n  \"deps\": {\"http\": {\"path\": \"/ws/http\"}, \"pads\": {\"path\": \"/ws/pads\"}}\n}\n",
    );
    io.put(
        "/ws/proj/src/index.rut",
        "offer function main() -> nil {\n}\n",
    );
    io.put(
        "/ws/http/rut.jsonc",
        "{\n  \"name\": \"http\",\n  \"deps\": {\"relay\": {\"path\": \"/ws/relay\"}}\n}\n",
    );
    io.put(
        "/ws/http/src/index.rut",
        "export function get() -> string {\n    return \"\";\n}\n",
    );
    io.put("/ws/relay/rut.jsonc", "{\n  \"name\": \"relay\"\n}\n");
    io.put(
        "/ws/relay/src/index.rut",
        "export function listen() -> nil {\n}\n",
    );
    io.put("/ws/pads/rut.jsonc", "{\n  \"name\": \"pads\"\n}\n");
    io.put(
        "/ws/pads/src/index.rut",
        "export function pad() -> int32 {\n    return 1;\n}\n",
    );
    (Rc::new(io), "/ws/proj".to_string())
}

#[test]
fn member_completion_lists_body_methods_and_fields() {
    let mut s = S::boot();
    let src = "struct Counter {\nn: int32;\n\nfunction bump(self) -> int32 { return self.n; }\nfunction reset(self) -> nil { }\n}\nfunction use_it(c: Counter) -> int32 {\nreturn c.\n}\n";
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
        "interface Greeter {\nfunction greet(self) -> nil;\n}\n",
    );

    let gated = "function go(g: Greeter) -> nil { g. }\n";
    let items = s.complete_at("file:///t/main.rut", gated, "g.", 1);
    assert!(
        !offers(&items, "greet"),
        "unused foreign interface must not complete: {:?}",
        labels(&items)
    );

    let used = "import { Greeter } from \"greets\";\nfunction go(g: Greeter) -> nil { g. }\n";
    let items = s.complete_at("file:///t/main.rut", used, "g.", 1);
    assert!(offers(&items, "greet"), "used interface completes");

    // the document's own interface is in scope natively
    let own =
        "interface Local {\nfunction hi(self) -> nil;\n}\nfunction go(l: Local) -> nil { l. }\n";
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
    s.index_file_at("file:///deps/http/index.rut", "export struct RequestBuilder {\nc: opaque;\nm: string;\nurl: string;\nheaders: string;\nbody: bytes;\n\n\
         public function method(self, m: string) -> Self { return self; }\n\
         public function header(self, n: string) -> Self { return self; }\n\
         public function build(self) -> int32 { return 0; }\n}\n\
         public function builder() -> RequestBuilder { return nil; }\n", Some("http"), "index.rut");
    let src = "import { builder } from \"http\";\nfunction go() -> nil {\n    let b = builder();\n    b.\n}\n";
    let items = s.complete_at("file:///t/main.rut", src, "b.", 1);
    let ls = labels(&items);
    for want in ["method", "header", "build"] {
        assert!(ls.contains(&want), "public `{want}` completes: {ls:?}");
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
    s.index_file_at("file:///deps/boxes/index.rut", "export struct Slot {\npublic x: int32;\n}\nexport function slot() -> Slot { return Slot { x: 1 }; }\n", Some("boxes"), "index.rut");
    let src = "import { slot } from \"boxes\";\nfunction go() -> nil {\n    let sl = slot();\n    sl.\n}\n";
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
    s.index_file_at("file:///deps/boxes/index.rut", "export struct Counter {\n    public n: int32;\n\n    public function bump(self) -> int32 { return self.n + 1; }\n    function secret(self) -> int32 { return self.n; }\n}\nexport function mk() -> Counter { return Counter { n: 1 }; }\n", Some("boxes"), "index.rut");
    let src = "import { mk } from \"boxes\";\nfunction go() -> nil {\n    let c = mk();\n    c.\n}\n";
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
    let src = "struct C {\nhidden: int32;\n\nfunction tap(self) -> int32 { return self.hidden; }\n}\n\
               function mk() -> C { return nil; }\nfunction go() -> nil {\n    let c = mk();\n    c.\n}\n";
    let items = s.complete_at("file:///t/main.rut", src, "c.", 1);
    let ls = labels(&items);
    assert!(ls.contains(&"hidden"), "own private field stays: {ls:?}");
    assert!(ls.contains(&"tap"), "own private method stays: {ls:?}");
}

/// the labels of one probe — owned (the answer array is a temporary)
fn probe_token_from(s: &mut S, uri: &str, path: &str, src: &str) -> Vec<String> {
    let file = format!("{path}/index.rut");
    s.index_file_at(uri, src, Some("proj"), &file);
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
    s.index_file_at("file:///ws/proj/index.rut", "export * as imp from \"./imp\";\n", Some("proj"), "index.rut");
    s.index_file_at("file:///ws/proj/imp/index.rut", "export * as deep from \"./deep\";\nexport * as api from \"./api\";\n", Some("proj"), "imp/index.rut");
    s.index_file_at("file:///ws/proj/imp/deep/index.rut", "export * as leaf from \"./leaf\";\nexport struct Token {\nsecret: int32;\npublic pkg_wide: int32;\npublic(pkg) tree: int32;\npublic open: int32;\n\n\
         public function tap(self) -> int32 { return 0; }\nfunction quiet(self) -> int32 { return 1; }\n}\n\
         public function mk() -> Token { return nil; }\n", Some("proj"), "imp/deep/index.rut");
    let leaf = "offer function main() -> nil {\n}\n";

    // the root (outside `imp`'s subtree): the private and pub(super)
    // rows hide, pub + pub(pkg) pass
    let ls = probe_token_from(
        &mut s,
        "file:///ws/proj/root.rut",
        "",
        "import { mk } from \"proj\";\nfunction go() -> nil {\n    let t = mk();\n    t.\n}\n",
    );
    assert!(has(&ls, "open") && has(&ls, "pkg_wide"), "{ls:?}");
    assert!(has(&ls, "tap"), "a pub impl fn passes: {ls:?}");
    assert!(!has(&ls, "secret"), "a private hides at the root: {ls:?}");
    assert!(
        has(&ls, "tree"),
        "public(pkg) reaches every file of the package: {ls:?}"
    );
    assert!(!has(&ls, "quiet"), "{ls:?}");

    // the cousin module `imp/api` (inside `imp`'s subtree): pub(super)
    // passes now, the private still hides
    let ls = probe_token_from(
        &mut s,
        "file:///ws/proj/imp/api/index.rut",
        "imp/api",
        "import { mk } from \"proj\";\nfunction go() -> nil {\n    let t = mk();\n    t.\n}\n",
    );
    assert!(
        has(&ls, "tree"),
        "public(pkg) reaches the parent's subtree: {ls:?}"
    );
    assert!(!has(&ls, "secret"), "a private hides from a cousin: {ls:?}");
    assert!(!has(&ls, "quiet"), "{ls:?}");

    // the declaring module itself + its child: the private rows pass
    let doc = "import { mk } from \"proj\";\nfunction go() -> nil {\n    let t = mk();\n    t.\n}\n";
    let ls = probe_token_from(&mut s, "file:///ws/proj/imp/deep/here.rut", "imp/deep", doc);
    for want in ["secret", "tree", "pkg_wide", "open", "tap", "quiet"] {
        assert!(has(&ls, want), "the declaring module sees `{want}`: {ls:?}");
    }
    let ls = probe_token_from(
        &mut s,
        "file:///ws/proj/imp/deep/leaf/index.rut",
        "imp/deep/leaf",
        &format!("import {{ mk }} from \"proj\";\n{leaf}function go() -> nil {{\n    let t = mk();\n    t.\n}}\n"),
    );
    assert!(has(&ls, "tree"), "a descendant sees `tree`: {ls:?}");
    assert!(!has(&ls, "secret"), "the file-private field stays home: {ls:?}");
}
}

both_uri_shapes! {
#[test]
fn type_head_completion_gates_foreign_statics_and_assoc_fns() {
    // `Registry::⏐` — the `::` lane's statics + associated fns gate by
    // the same law: a private static and a private associated fn never
    // complete cross-package; the pub rows stay
    let mut s = S::boot();
    s.index_file_at("file:///deps/reg/index.rut", "export struct Registry {\npublic static count: int32;\nstatic secret: int32;\n\n\
         public function make() -> Registry { return nil; }\nstatic function buried() -> Registry { return nil; }\n}\n", Some("reg"), "index.rut");
    let src = "import { Registry } from \"reg\";\nfunction go() -> nil {\n    let r = Registry::\n}\n";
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
    s.index_file_at("file:///deps/paint/index.rut", "export enum Hue { Red, Blue }\n", Some("paint"), "index.rut");
    let src = "import { Hue } from \"paint\";\noffer function main() -> nil {\n    let h = Hue::\n}\n";
    let items = s.complete_at("file:///t/main.rut", src, "Hue::", 1);
    let ls = labels(&items);
    assert!(ls.contains(&"Red") && ls.contains(&"Blue"), "{ls:?}");
    let src = "struct K {\nstatic inner: int32;\n}\noffer function main() -> nil {\n    let k = K::\n}\n";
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
    let src =
        "interface Shape {\nfunction area(self) -> float64;\n}\noffer function main() -> nil { }\n";
    let items = s.complete_at(
        "file:///t/main.rut",
        src,
        "offer function main() -> nil { }",
        1,
    );
    let ls = labels(&items);
    // the final keyword table — the current spellings, no retired ones
    for kw in ["interface", "async", "import", "let", "function"] {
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
    assert!(!ls.iter().any(|l| matches!(*l, "suspend" | "from" | "dyn")));
    assert!(
        !ls.contains(&"use"),
        "the retired `use` key never completes: {ls:?}"
    );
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

    let bare = "offer function main() -> nil { }\n";
    let items = s.complete_at("file:///t/main.rut", bare, "offer function main() -> nil { }", 1);
    let ls = labels(&items);
    for absent in ["StackTrace", "Weak", "panic"] {
        assert!(
            !ls.contains(&absent),
            "the gated core name `{absent}` must not complete: {ls:?}"
        );
    }
    assert!(
        ls.contains(&"string"),
        "the ambient primitive still completes: {ls:?}"
    );

    let imported = "import { StackTrace, Weak, panic } from \"builtin\";\nfunction main() -> nil { }\n";
    let items = s.complete_at("file:///t/main.rut", imported, "function main() -> nil { }", 1);
    let ls = labels(&items);
    for want in ["StackTrace", "Weak", "panic"] {
        assert!(
            ls.contains(&want),
            "the imported `{want}` completes: {ls:?}"
        );
    }
    let gone = "import { DisposalContext } from \"builtin\";\nfunction main() -> nil { }\n";
    let items = s.complete_at("file:///t/main.rut", gone, "function main() -> nil { }", 1);
    let ls = labels(&items);
    assert!(
        !ls.contains(&"DisposalContext"),
        "the removed `DisposalContext` never completes: {ls:?}"
    );
}
}

// ---- the honest bare scope (A2) ----

both_uri_shapes! {
#[test]
fn a_foreign_dep_fn_rides_only_the_import_tier_until_used() {
    // the dep mounts AND the doc's manifest declares it (the walk's
    // seeded set): bare doc — `tag` is NOT a plain bare item, the
    // only offer is the auto-import one (the `import { tag } from "gadgets";`
    // edit rides it). After the `use`, `tag` IS a plain bare item —
    // and the auto-import tier never re-offers it.
    let (io, root) = declare_direct(&["gadgets"]);
    let mut s = S::with_io(&io);
    s.resolve(&[&root]);
    s.index_file_at("file:///deps/gadgets/lib.rut", "export struct Widget {\nid: int32;\n}\nexport function tag() -> int32 { return 1; }\n", Some("gadgets"), "index.rut");
    let uri = "file:///t/main.rut";
    let items = s.complete_at(
        uri,
        "offer function main() -> nil { }\n",
        "offer function main() -> nil { }",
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
    assert_eq!(imp["detail"], "gadgets — import", "{}", imp);

    // after the `use`: a plain bare item, no re-offer
    let items = s.complete_at(
        uri,
        "import { tag } from \"gadgets\";\noffer function main() -> nil { }\n",
        "offer function main() -> nil { }",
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
    // the compiler's program check refuses `use` of a loaded-but-
    // undeclared package — the auto-import tier mirrors it: a module
    // NOT in the doc's seeded dep set never rides the tier
    let (io, root) = declare_direct(&[]); // the root declares nothing
    let mut s = S::with_io(&io);
    s.resolve(&[&root]);
    s.index_file_at("file:///deps/gadgets/lib.rut", "export struct Widget {\nid: int32;\n}\nexport function tag() -> int32 { return 1; }\n", Some("gadgets"), "index.rut");
    let items = s.complete_at(
        "file:///t/main.rut",
        "offer function main() -> nil { }\n",
        "offer function main() -> nil { }",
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
fn a_transitive_only_dep_never_rides_the_import_specifier_tier() {
    // the specifier tier's twin of `a_transitive_only_dep_never_auto_imports`:
    // `from "<cursor>"` competes on the SAME direct-dep gate — `http`'s
    // own dep `relay` mounts into the chain (transitive by
    // design), but the compiler refuses `import … from "relay"`
    // (nameability is declaration-scoped, the D5 diagnostic), so the
    // tier never OFFERS it — a plain offer the compile would reject
    // is a trap. The declared `pads` is the positive control.
    let (io, root) = transitive_world();
    let mut s = S::with_io(&io);
    s.resolve(&[&root]);
    let uri = "file:///t/main.rut";
    // the specifier slot's bare prefix — the nameable set: the two
    // declared deps + ambient core
    let src = "import { x } from \"\"";
    let items = s.complete_at(uri, src, "from \"", 1);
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
        !ls.contains(&"relay"),
        "a transitive-only dep never offers on the module tier: {ls:?}"
    );
    // the prefix filters through the gate
    let items = s.complete_at(uri, "import { x } from \"h\"", "from \"h", 1);
    let ls = labels(&items);
    assert!(ls.contains(&"http"), "{ls:?}");
    assert!(!ls.contains(&"relay"), "{ls:?}");
    // typing the transitive name in full still never offers
    let items = s.complete_at(uri, "import { x } from \"relay\"", "from \"relay", 1);
    assert!(
        !offers(&items, "relay"),
        "the mounted-but-undeclared module stays off: {:?}",
        labels(&items)
    );
    // the positive control: the second declared dep still offers
    let items = s.complete_at(uri, "import { x } from \"p\"", "from \"p", 1);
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
    s.index_file_at("file:///deps/gadgets/lib.rut", "export struct Widget {\nid: int32;\n}\nexport function tag() -> int32 { return 1; }\n", Some("gadgets"), "index.rut");
    let items = s.complete_at(
        "file:///t/main.rut",
        "import { tag } from \"gadgets\";\noffer function main() -> nil { }\n",
        "offer function main() -> nil { }",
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

// ---- the clause-form shapes (A6 regression pins) ----

both_uri_shapes! {
#[test]
fn the_brace_form_rides_the_names_tier() {
    // `import { ⏐ } from "gadgets"` — exports; the comma form too; the prefix
    // filters; an unmounted head stays an honest empty. The dep is
    // the FLAT shape (Widget + tag at the root).
    let mut s = S::boot();
    s.index_file_at("file:///deps/gadgets/lib.rut", "export struct Widget {\nid: int32;\n}\nexport function tag() -> int32 { return 1; }\n", Some("gadgets"), "index.rut");
    let uri = "file:///t/main.rut";
    for doc in [
        "import {  } from \"gadgets\";",
        "import { tag,  } from \"gadgets\";",
    ] {
        let items = s.complete_at(uri, doc, "import { ", 1);
        let ls = labels(&items);
        assert!(
            ls.contains(&"Widget"),
            "exports complete in `{doc}`: {ls:?}"
        );
        assert!(ls.contains(&"tag"), "{ls:?}");
    }
    // the comma form keeps the full exports at the next slot
    let items = s.complete_pos(uri, "import { Widget,  } from \"gadgets\";", 0, 17);
    assert!(offers(&items, "tag"), "{:?}", labels(&items));
    // the typed prefix filters
    let items = s.complete_at(uri, "import { Widget, ta } from \"gadgets\";", "import { Widget, ta", 1);
    let ls = labels(&items);
    assert!(ls.contains(&"tag"), "{ls:?}");
    assert!(
        !ls.contains(&"Widget"),
        "the prefix filters the brace form: {ls:?}"
    );
    // an unmounted specifier stays an honest empty
    let items = s.complete_at(uri, "import {  } from \"ghost\";", "import { ", 1);
    assert!(items.is_empty(), "{:?}", labels(&items));
}
}

#[test]
fn string_receiver_completes_str_surface() {
    // the embedded core's `primitive string` contract supplies the member
    // list
    let mut s = S::boot();
    let src = "function f(s: string) -> int32 { return s. }\n";
    let items = s.complete_at("file:///t/main.rut", src, "s.", 1);
    assert!(offers(&items, "length"), "{:?}", labels(&items));
}

#[test]
fn str_type_methods_complete_after_colon_colon_only() {
    // `string::` offers the primitive's type-methods (no `self`); the
    // receiver `s.` does NOT — a type-method is not a member call
    let mut s = S::boot();
    let uri = "file:///t/main.rut";
    let src = "function f(s: string) -> nil {\n    let a = string::jo;\n    let b = s.le;\n}\n";
    let items = s.complete_at(uri, src, "string::", 1);
    let ls = labels(&items);
    assert!(ls.contains(&"join"), "string:: offers join: {ls:?}");
    assert!(
        ls.contains(&"from_code"),
        "string:: offers from_code: {ls:?}"
    );
    let items = s.complete_at(uri, src, "s.", 1);
    let ls = labels(&items);
    assert!(
        ls.contains(&"length"),
        "the receiver still completes: {ls:?}"
    );
    assert!(!ls.contains(&"join"), "s. never offers join: {ls:?}");
    assert!(
        !ls.contains(&"from_code"),
        "s. never offers from_code: {ls:?}"
    );
}

#[test]
fn float_receiver_completes_the_math_surface() {
    // the embedded core's `primitive float64`/`float32` bodies supply the
    // member list — the receiver tier offers every float math member;
    // all take `self`, so `float64::` offers NOTHING (the `::` tier's
    // takes_self skip — no type-method exists on the floats)
    let mut s = S::boot();
    let src = "function f(x: float64) -> float64 { return x.sq; }\n";
    let items = s.complete_at("file:///t/main.rut", src, "x.sq", 1);
    let ls = labels(&items);
    assert!(
        ls.contains(&"sqrt"),
        "the float64 receiver offers sqrt: {ls:?}"
    );
    // the full surface rides the receiver tier — sqrt..signum, 27 rows
    let src = "function f(x: float64) -> float64 { return x. }\n";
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
    // the float32 twin: the same shape, the width the receiver's
    let src = "function f(x: float32) -> float32 { return x.h; }\n";
    let items = s.complete_at("file:///t/main.rut", src, "x.h", 1);
    let ls = labels(&items);
    assert!(
        ls.contains(&"hypot"),
        "the float32 receiver offers hypot: {ls:?}"
    );
    // `float64::` offers nothing — every member takes `self`
    let src = "function f() -> float64 { let a = float64::; return a; }\n";
    let items = s.complete_at("file:///t/main.rut", src, "float64::", 1);
    assert!(
        items.is_empty(),
        "`float64::` offers nothing (all members take self): {:?}",
        labels(&items)
    );
}

// ---- the import tiers ----

#[test]
fn specifier_completion_lists_the_chain_dep_names() {
    // `from "⏐"` — dep names from the chain's NAMEABLE indexes: the
    // root manifest's own rows (the walk seeded the direct set — std
    // is not special; no hardcoded table) plus the ambient prelude
    let (io, root) = std_io_world();
    let mut s = S::with_io(&io);
    s.resolve(&[&root]);
    let uri = "file:///t/main.rut";
    let items = s.complete_at(uri, "import { x } from \"\"", "from \"", 1);
    let ls = labels(&items);
    for want in ["flow", "builtin", "json", "ink"] {
        assert!(ls.contains(&want), "module `{want}` completes: {ls:?}");
    }
    let flow = item(&items, "flow");
    assert_eq!(flow["kind"], k::MODULE, "{}", flow);
    // the partial prefix filters
    let items = s.complete_at(uri, "import { x } from \"fl\"", "from \"fl", 1);
    let ls = labels(&items);
    assert!(ls.contains(&"flow"), "{ls:?}");
    assert!(!ls.contains(&"builtin"), "{ls:?}");
    // and the keyword tier stays OUT of the specifier
    assert!(!ls.contains(&"function"), "{ls:?}");
}

#[test]
fn clause_completion_lists_the_dep_exports() {
    // `import { F⏐ } from "flow"` — the module's public names; the clause form
    // rides the same tier; the pub-less internals never offer
    let mut s = S::boot();
    mount_std(&mut s);
    let uri = "file:///t/main.rut";
    let items = s.complete_at(uri, "import { F } from \"flow\";", "import { F", 1);
    assert!(offers(&items, "Flow"), "{:?}", labels(&items));
    // json's pub names
    let items = s.complete_at(uri, "import { Json } from \"json\";", "import { Json", 1);
    let ls = labels(&items);
    assert!(ls.contains(&"JsonWriter"), "{ls:?}");
    assert!(ls.contains(&"JsonReader"), "{ls:?}");
}

both_uri_shapes! {
#[test]
fn clause_completion_lists_the_dep_fns_and_namespaces() {
    // a dep index (host rows beside ordinary source: `pub host fn`
    // rows — a dep carries no consts beyond its own module consts)
    // + a mod-carrying dep: the names tier offers the fns
    // and the dep's `export * as` namespace children
    let mut s = S::boot();
    s.index_file_at("file:///deps/plugin/src/index.rut", "export host function append(b: string) -> string;\n", Some("plugin"), "index.rut");
    s.index_file_at("file:///deps/gadgets/index.rut", "export * as math from \"./math\";\n", Some("gadgets"), "index.rut");
    s.index_file_at("file:///deps/gadgets/math.rut", "export function deg(x: int32) -> int32 { return x; }\n", Some("gadgets"), "math/index.rut");
    let uri = "file:///t/main.rut";
    let items = s.complete_at(uri, "import {  } from \"plugin\";", "import { ", 1);
    let ls = labels(&items);
    assert!(ls.contains(&"append"), "the module's fns complete: {ls:?}");
    assert!(
        !ls.contains(&"LIMIT"),
        "no invented consts (host rows are fns): {ls:?}"
    );
    // the dep's namespace row offers like any export
    let items = s.complete_at(uri, "import {  } from \"gadgets\";", "import { ", 1);
    assert!(
        offers(&items, "math"),
        "the namespace row completes: {:?}",
        labels(&items)
    );
}
}

// ---- the file-module walk (clause + position tiers) ----

#[test]
fn clause_completion_walks_the_dep_module_tree() {
    // `import { ⏐ } from "gadgets"` — the root's exports PLUS its public namespaces
    // children; the private `secret` edge never offers; the child's
    // members live under their path (no Column leak)
    let mut s = S::boot();
    mount_gadget_dep(&mut s);
    let uri = "file:///t/main.rut";
    let items = s.complete_at(uri, "import {  } from \"gadgets\";", "import { ", 1);
    let ls = labels(&items);
    assert!(
        ls.contains(&"layout"),
        "the namespace row completes: {ls:?}"
    );
    assert!(ls.contains(&"tag"), "the root's fn completes: {ls:?}");
    assert!(
        !ls.contains(&"secret"),
        "a private child module never crosses: {ls:?}"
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
            .contains("namespace layout"),
        "{}",
        layout
    );

    // the prefix filters the tier
    let items = s.complete_at(uri, "import { la } from \"gadgets\";", "import { la", 1);
    let ls = labels(&items);
    assert!(ls.contains(&"layout"), "{ls:?}");
    assert!(!ls.contains(&"tag"), "{ls:?}");

    // the walked namespace's exports: pub fns cross, pub children list
    let items = s.complete_at(
        uri,
        "import * as gadgets from \"gadgets\";\nfunction f() -> nil { gadgets::layout::",
        "gadgets::layout::",
        1,
    );
    let ls = labels(&items);
    assert!(ls.contains(&"Column"), "{ls:?}");
    assert!(
        ls.contains(&"grid"),
        "the nested namespace completes: {ls:?}"
    );
    assert!(
        !ls.contains(&"for_parent"),
        "only `pub` leaf names cross packages: {ls:?}"
    );
    assert!(
        !ls.contains(&"internal"),
        "a private fn never crosses: {ls:?}"
    );

    // deeper: `layout::grid::`
    let items = s.complete_at(
        uri,
        "import * as gadgets from \"gadgets\";\nfunction f() -> nil { gadgets::layout::grid::",
        "gadgets::layout::grid::",
        1,
    );
    let ls = labels(&items);
    assert!(ls.contains(&"Cell"), "{ls:?}");
    assert!(ls.contains(&"mk"), "{ls:?}");

    // a private edge is a dead end; a ghost is a miss — both empty
    let items = s.complete_at(
        uri,
        "import { secret } from \"gadgets\";",
        "import { secret",
        1,
    );
    assert!(items.is_empty(), "{:?}", labels(&items));
    let items = s.complete_at(
        uri,
        "import { ghost } from \"gadgets\";",
        "import { ghost",
        1,
    );
    assert!(items.is_empty(), "{:?}", labels(&items));
}

both_uri_shapes! {
#[test]
fn position_path_completion_offers_the_module_members_by_tier() {
    // the open document IS the gadgets root (stamped through the scan
    // lane): the root re-exports `layout` + `secret`. Positions
    // qualify with `.` (`let c: layout.Column`) — the real spelling
    let mut s = S::boot();
    mount_gadget_dep(&mut s);
    let uri = "file:///deps/gadgets/main.rut";
    let stamp = |s: &mut S, src: &str| {
        s.index_file_at(uri, src, Some("gadgets"), "index.rut");
    };

    let doc = "\nexport * as layout from \"./layout\";\noffer function main() -> nil {\n    let c: layout::\n}\n";
    stamp(&mut s, doc);
    let items = s.complete_at(uri, doc, "let c: layout::", 1);
    let ls = labels(&items);
    assert!(ls.contains(&"Column"), "the pub type completes: {ls:?}");
    assert!(
        ls.contains(&"grid"),
        "any declared edge walks intra-package: {ls:?}"
    );
    assert!(
        ls.contains(&"for_parent"),
        "public(pkg) reaches the parent (the root): {ls:?}"
    );
    assert!(
        !ls.contains(&"internal"),
        "a private fn of a child stays hidden: {ls:?}"
    );

    // the `::` spelling rides the same tier (the plan's letter)
    let doc = "\nimport * as layout from \"@/layout\";\noffer function main() -> nil {\n    let c: layout::\n}\n";
    stamp(&mut s, doc);
    let items = s.complete_at(uri, doc, "let c: layout::", 1);
    assert!(offers(&items, "Column"), "{:?}", labels(&items));

    // a child module's own file: `secret`'s members from the root —
    // pub yes, private no (the head rides an own namespace import)
    let doc = "\nimport * as secret from \"./secret\";\noffer function main() -> nil {\n    let f: secret.\n}\n";
    stamp(&mut s, doc);
    let items = s.complete_at(uri, doc, "let f: secret.", 1);
    let ls = labels(&items);
    assert!(ls.contains(&"open"), "{ls:?}");
    assert!(
        !ls.contains(&"hidden"),
        "a private fn of a sibling is not visible: {ls:?}"
    );

    // the package's own name is no path head (S7): no surface rides it
    let doc = "\nexport function root_fn() -> int32 { return 9; }\noffer function main() -> nil {\n    let t: gadgets.\n}\n";
    stamp(&mut s, doc);
    let items = s.complete_at(uri, doc, "let t: gadgets.", 1);
    let ls = labels(&items);
    assert!(!ls.contains(&"root_fn"), "the package name is no head: {ls:?}");
    assert!(!ls.contains(&"layout"), "{ls:?}");

    // a deeper doc (layout/grid), stamped at its own uri beside the
    // mounted tree: a sibling via the parent scope, the pkg head
    // reaching the root's decls
    let grid_uri = "file:///t/grid.rut";
    let grid_doc = "import * as layout from \"@/layout\";\nexport struct Cell {\n    x: int32;\n}\noffer function main() -> nil {\n    let c: layout.Column\n}\n";
    s.index_file_at(grid_uri, grid_doc, Some("gadgets"), "layout/grid/index.rut");
    let items = s.complete_at(grid_uri, grid_doc, "let c: layout.", 1);
    let ls = labels(&items);
    assert!(
        ls.contains(&"Column"),
        "the sibling-of-parent resolves: {ls:?}"
    );
    // private is file-private: a descendant does NOT read layout's privates
    let grid_doc = "import * as layout from \"@/layout\";\nexport struct Cell {\n    x: int32;\n}\noffer function main() -> nil {\n    let f: layout.internal\n}\n";
    s.index_file_at(grid_uri, grid_doc, Some("gadgets"), "layout/grid/index.rut");
    let items = s.complete_at(grid_uri, grid_doc, "let f: layout.", 1);
    let ls = labels(&items);
    assert!(
        !ls.contains(&"internal"),
        "a private fn stays in its file: {ls:?}"
    );

    // no doc mods (unknown provenance): the position tier stays off —
    // a plain type receiver falls through to the member tier (empty
    // for an unknown receiver — never wrong names)
    let flat_uri = "file:///t/flat.rut";
    let flat = "\noffer function main() -> nil {\n    let c: layout.\n}\n";
    let items = s.complete_at(flat_uri, flat, "let c: layout.", 1);
    let ls = labels(&items);
    assert!(!ls.contains(&"Column"), "no doc mods, no mod tier: {ls:?}");
}
}

both_uri_shapes! {
#[test]
fn the_own_package_specifier_answers_the_head() {
    // a namespace star import of the own layout module answers its
    // exported surface through the position tier
    let mut s = S::boot();
    let uri = "file:///deps/gadgets/main.rut";
    s.index_file_at("file:///deps/gadgets/layout/index.rut", "export * as grid from \"./grid\";\nexport struct Column {\n    w: int32;\n}\nfunction internal() -> int32 { return 2; }\nexport(pkg) function for_parent() -> int32 { return 3; }\n", Some("gadgets"), "layout/index.rut");
    s.index_file_at("file:///deps/gadgets/layout/grid/index.rut", "export struct Cell {\n    x: int32;\n}\n", Some("gadgets"), "layout/grid/index.rut");
    let doc = "import * as layout from \"@/layout\";\noffer function main() -> nil {\n    let c: layout::\n}\n";
    s.index_file_at(uri, doc, Some("gadgets"), "index.rut");
    let items = s.complete_at(uri, doc, "layout::", 1);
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
}
}

// ---- the `export … from` re-export tier ----

#[test]
fn clause_completion_offers_the_reexported_names() {
    // `import { ⏐ } from "mid"` — the `export … from` names joined the module's
    // surface: they offer like any export, the detail naming the edge
    // (`re-export of util::..`); the cap law picks the icon. A
    // private use's name never offers — the crossing law speaks on
    // flat and walked paths alike.
    let mut s = S::boot();
    mount_mid_dep(&mut s);
    let uri = "file:///t/main.rut";
    let items = s.complete_at(uri, "import {  } from \"mid\";", "import { ", 1);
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
    // the crossed sub-module surface: only `export` re-exports
    // edges cross packages, exactly the fns/lets gate
    let mut s = S::boot();
    mount_mid_dep(&mut s);
    let src = "import * as mid from \"mid\";\noffer function main() -> nil {\n    mid::sub::\n}\n";
    let items = s.complete_at("file:///t/main.rut", src, "mid::sub::", 1);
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
    let src = "enum Color { Red, Green }\noffer function main() -> nil {\n    let c = Color::\n}\n";
    let items = s.complete_at(uri, src, "Color::", 1);
    let ls = labels(&items);
    assert!(ls.contains(&"Red"), "{ls:?}");
    assert!(ls.contains(&"Green"), "{ls:?}");
    let red = item(&items, "Red");
    assert_eq!(red["kind"], k::ENUM_MEMBER, "{}", red);
    let src =
        "enum Color { Red, Green }\noffer function main() -> nil {\n    let c = Color::R\n}\n";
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
    s.index_file_at("file:///deps/gadgets/index.rut", "export * as math from \"./math\";\n", Some("gadgets"), "index.rut");
    s.index_file_at("file:///deps/gadgets/math.rut", "export { LIMIT } from \"plugin\";\nexport function deg(x: float64) -> float64 { return x; }\n", Some("gadgets"), "math.rut");
    let uri = "file:///t/main.rut";
    let src = "import * as gadgets from \"gadgets\";\noffer function main() -> nil {\n    let x = gadgets::math::\n}\n";
    let items = s.complete_at(uri, src, "gadgets::math::", 1);
    let ls = labels(&items);
    assert!(ls.contains(&"deg"), "the module's fns complete: {ls:?}");
    assert!(
        ls.contains(&"LIMIT"),
        "the re-exported names complete: {ls:?}"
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
    let src = "struct Counter {\nn: int32;\npublic static COUNT: int32;\n\nfunction bump(self) -> int32 { return self.n; }\nfunction mk() -> Counter { return Counter { n: 0 }; }\n}\noffer function main() -> nil {\n    let c = Counter::\n}\n";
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
    let src = "struct Counter {\npublic  static COUNT: int32;\nstatic OTHER: int32;\n}\noffer function main() -> nil {\n    let c = Counter::\n}\n";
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
    let src = "interface Greeter {\nfunction greet(self) -> nil;\n}\noffer function main() -> nil {\n    let g = Greeter::\n}\n";
    let items = s.complete_at(uri, src, "Greeter::", 1);
    assert!(items.is_empty(), "{:?}", labels(&items));
    let src =
        "enum Color { Red, Green }\noffer function main() -> nil {\n    let c = Color::X\n}\n";
    let items = s.complete_at(uri, src, "Color::X", 1);
    assert!(items.is_empty(), "{:?}", labels(&items));
    let src =
        "enum Color { Red, Green }\noffer function main() -> nil {\n    let c = Color::Red::\n}\n";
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
        "struct Slot {\nid: u\n}\nfunction go(ready: boolean) -> nil {\n    let count = 1;\n    count\n}\n";
    let items = s.complete_at("file:///t/main.rut", src, "id: u", 1);
    let ls = labels(&items);
    for want in ["uint8", "uint16", "uint32", "uint64"] {
        assert!(
            ls.contains(&want),
            "primitive `{want}` completes at the annotation: {ls:?}"
        );
    }
    assert!(
        !ls.contains(&"int32"),
        "the prefix filters the tier: {ls:?}"
    );
    assert!(
        !ls.contains(&"use"),
        "no keyword tier at a type position: {ls:?}"
    );
    assert!(!ls.contains(&"function") && !ls.contains(&"let"), "{ls:?}");
    assert!(!ls.contains(&"go"), "no fns at a type position: {ls:?}");
    assert!(
        !ls.contains(&"ready") && !ls.contains(&"count"),
        "no locals at a type position: {ls:?}"
    );
    let u32 = item(&items, "uint32");
    assert_eq!(u32["kind"], k::CLASS, "{}", u32);
}

#[test]
fn the_type_tier_answers_the_bare_colon_boundary() {
    // `let c: ⏐` — the lone colon: the full tier, the doc's own types
    // included, never keywords or fns
    let mut s = S::boot();
    let src = "enum Color { Red }\noffer function main() -> nil {\n    let c: \n}\n";
    let items = s.complete_at("file:///t/main.rut", src, "let c:", 1);
    let ls = labels(&items);
    for want in ["boolean", "string", "float64", "int32", "nil"] {
        assert!(ls.contains(&want), "primitive `{want}` completes: {ls:?}");
    }
    for gone in ["str", "bool", "i32", "f64"] {
        assert!(
            !ls.contains(&gone),
            "the retired primitive `{gone}` never completes: {ls:?}"
        );
    }
    let color = item(&items, "Color");
    assert_eq!(color["kind"], k::CLASS, "{}", color);
    assert!(
        !ls.contains(&"function") && !ls.contains(&"let"),
        "no keywords: {ls:?}"
    );
    assert!(!ls.contains(&"main"), "no fns: {ls:?}");
}

#[test]
fn type_completion_details_are_the_verbatim_heads() {
    // the detail label rides the row's verbatim `head` — the keyword,
    // the spelled modifiers and the generics exactly as written
    let mut s = S::boot();
    let src = "export struct Stack<T> {\nitems: [T];\n}\nenum Color { Red, Green }\noffer function main() -> nil { let s: \n}\n";
    let items = s.complete_at("file:///t/main.rut", src, "let s:", 1);
    let stack = item(&items, "Stack");
    assert_eq!(stack["detail"], "export struct Stack<T>", "{}", stack);
    let color = item(&items, "Color");
    assert_eq!(color["detail"], "enum Color", "{}", color);
}

#[test]
fn the_type_tier_answers_the_arrow_boundary() {
    // `fn f() -> ⏐` — the return annotation rides the same tier …
    // with the partial ident prefix-filtering
    let mut s = S::boot();
    let uri = "file:///t/main.rut";
    let src = "struct Thing {\nx: int32;\n}\nfunction f() -> \n";
    let items = s.complete_at(uri, src, "-> ", 1);
    let ls = labels(&items);
    assert!(ls.contains(&"int32") && ls.contains(&"Thing"), "{ls:?}");
    assert!(
        !ls.contains(&"function") && !ls.contains(&"f"),
        "no keywords, no fns: {ls:?}"
    );
    let src = "struct Thing {\nx: int32;\n}\nfunction f() -> T\n";
    let items = s.complete_at(uri, src, "-> T", 1);
    let ls = labels(&items);
    assert!(ls.contains(&"Thing"), "{ls:?}");
    assert!(
        !ls.contains(&"int32"),
        "the prefix filters the primitives: {ls:?}"
    );
}

#[test]
fn the_type_tier_answers_a_param_annotation() {
    // `fn f(x: u⏐` — parameter annotations are type positions too
    let mut s = S::boot();
    let src = "function f(x: u) -> nil { }\n";
    let items = s.complete_at("file:///t/main.rut", src, "x: u", 1);
    let ls = labels(&items);
    assert!(ls.contains(&"uint32") && ls.contains(&"uint64"), "{ls:?}");
    assert!(!ls.contains(&"function"), "{ls:?}");
}

#[test]
fn the_type_tier_enumerates_exactly_the_primitive_table() {
    // the tier's primitive rows ARE the parser's one PRIMITIVE_TYS
    // table — never a duplicated, drifting list
    let mut s = S::boot();
    let src = "offer function main() -> nil {\n    let c: \n}\n";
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
    let bare = "offer function main() -> nil {\n    let e: \n}\n";
    let items = s.complete_at(uri, bare, "let e:", 1);
    let ls = labels(&items);
    assert!(
        ls.contains(&"string"),
        "the ambient primitive type completes: {ls:?}"
    );
    assert!(
        !ls.contains(&"Weak"),
        "the gated core type stays off: {ls:?}"
    );
    let used = "import { Weak } from \"builtin\";\noffer function main() -> nil {\n    let e: \n}\n";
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
    let src = "offer function main() -> nil {\n    let v = Fl\n}\n";
    let items = s.complete_at(uri, src, "Fl", 1);
    let imp = import_offer(&items, "Flow").expect("Flow auto-imports from flow");
    assert_eq!(imp["detail"], "flow — import", "{}", imp);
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
    assert_eq!(edits[0]["newText"], "import { Flow } from \"flow\";\n");
}

#[test]
fn auto_import_lands_after_the_last_leading_use() {
    let (io, root) = std_io_world();
    let mut s = S::with_io(&io);
    s.resolve(&[&root]);
    let uri = "file:///t/main.rut";
    let src =
        "import { NAN } from \"builtin\";\n\noffer function main() -> nil {\n    let v = Fl\n}\n";
    let items = s.complete_at(uri, src, "Fl", 1);
    let imp = import_offer(&items, "Flow").expect("Flow auto-imports");
    let edits = imp["additionalTextEdits"].as_array().unwrap();
    // right after the leading use's `;` — column 21 of line 0 — with
    // the fresh use on the next line
    assert_eq!(pos_pair(&edits[0]["range"]["start"]), (0, 30));
    assert_eq!(edits[0]["newText"], "\nimport { Flow } from \"flow\";");
}

#[test]
fn auto_import_skips_leading_comments() {
    let (io, root) = std_io_world();
    let mut s = S::with_io(&io);
    s.resolve(&[&root]);
    let uri = "file:///t/main.rut";
    let src = "// the header prose\n\noffer function main() -> nil {\n    let v = Fl\n}\n";
    let items = s.complete_at(uri, src, "Fl", 1);
    let imp = import_offer(&items, "Flow").expect("Flow auto-imports");
    let edits = imp["additionalTextEdits"].as_array().unwrap();
    // top of the file BODY — after the comment block and the blank
    assert_eq!(pos_pair(&edits[0]["range"]["start"]), (2, 0));
    assert_eq!(edits[0]["newText"], "import { Flow } from \"flow\";\n");
}

#[test]
fn already_imported_names_are_not_re_offered() {
    let (io, root) = std_io_world();
    let mut s = S::with_io(&io);
    s.resolve(&[&root]);
    let uri = "file:///t/main.rut";
    let src = "import { Flow } from \"flow\";\noffer function main() -> nil {\n    let v = Fl\n}\n";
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
        ("function f(x: Fl) -> nil {\n}\n", "x: Fl"),
        ("function f() -> Fl {\n    return nil;\n}\n", "-> Fl"),
        ("offer function main() -> nil {\n    let c: Fl\n}\n", ": Fl"),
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
            imp["detail"], "flow — import",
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
            edits[0]["newText"], "import { Flow } from \"flow\";\n",
            "at `{needle}`"
        );
    }
}
}

#[test]
fn a_type_slot_offers_no_value_import() {
    // the slot is the compiler's cut: json's export function `decode_json`
    // never rides a type slot — the Type ask filters the tier to
    // types, and the answered labels stay types
    let (io, root) = std_io_world();
    let mut s = S::with_io(&io);
    s.resolve(&[&root]);
    let uri = "file:///t/main.rut";
    let src = "offer function main() -> nil {\n    let e: decodeJso\n}\n";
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
    let src = "offer function main() -> nil {\n    let v: \n}\n";
    let items = s.complete_at(uri, src, "let v:", 1);
    assert!(
        offers(&items, "uint32"),
        "the primitives stay: {:?}",
        labels(&items)
    );
    let imp = import_offer(&items, "Flow").expect("the empty slot offers the import");
    assert_eq!(imp["detail"], "flow — import", "{}", imp);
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
    let doc =
        "import { Logger } from \"ink\";\nfunction go() -> nil {\n    let log = Logger::new(\"h\");\n    log.\n}\n";
    let items = s.complete_at("file:///t/main.rut", doc, "log.", 1);
    let ls = labels(&items);
    for want in ["new", "debug", "info", "warn", "error"] {
        assert!(
            ls.contains(&want),
            "`{want}` completes through the member-call binding: {ls:?}"
        );
    }
    // the bare tier's free fns never dump into a member position
    // (the dep fns ride the same fixture chain)
    assert!(!ls.contains(&"abs"), "no free-fn dump after a dot: {ls:?}");
}

#[test]
fn dot_guard_unknown_receiver_is_empty() {
    // `someUnknown.` — the receiver resolves to nothing: an EMPTY
    // list, never the keyword/host-fn dump (a miss is an empty list)
    let mut s = S::boot();
    mount_std(&mut s);
    let doc = "function go() -> nil {\n    someUnknown.\n}\n";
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
    let doc = "function go() -> nil {\n    let x = probe().\n}\n";
    let items = s.complete_at("file:///t/main.rut", doc, "probe().", 1);
    assert!(items.is_empty(), "{:?}", labels(&items));
}

// ---- the locals tier (plan3 phase 1, A1) ----

#[test]
fn locals_complete_at_a_bare_position_ahead_of_the_keywords() {
    // `che⏐` mid-block: the fn-local `checked` and the param `ready`
    // ride their own kinds, ahead of the keyword table
    let mut s = S::boot();
    let src =
        "function go(ready: boolean) -> nil {\n    let checked: string = \" \";\n    che\n}\n";
    let items = s.complete_at("file:///t/main.rut", src, "    che", 1);
    let ls = labels(&items);
    assert!(ls.contains(&"checked"), "the local completes: {ls:?}");
    assert!(ls.contains(&"ready"), "the param completes: {ls:?}");
    let checked = item(&items, "checked");
    assert_eq!(checked["kind"], k::VARIABLE, "{}", checked);
    let detail = checked["detail"].as_str().unwrap();
    assert!(
        detail.contains("let binding") && detail.contains("string"),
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
    let src = "function go(xs: [int32]) -> nil {\n    for (let v of xs) {\n        vv\n    }\n}\n";
    let items = s.complete_at(uri, src, "        vv", 1);
    let v = item(&items, "v");
    assert_eq!(v["kind"], k::VARIABLE, "{}", v);
    assert!(
        v["detail"].as_str().unwrap().contains("loop variable"),
        "{}",
        v
    );

    let src = "function go(n: int32) -> nil {\n    let sum = 0;\n    for (let i = 0; i < n; i += su) {\n        sum += i;\n    }\n}\n";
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
    assert!(i["detail"].as_str().unwrap().contains("int32"), "{}", i);
}

#[test]
fn locals_shadow_inside_and_exit_their_scope() {
    // inside the if-block the INNER `flag` wins (one entry per name,
    // the innermost in-scope declaration rides); a binding declared
    // INSIDE the block is gone past it, while the fn-wide param rides
    let mut s = S::boot();
    let uri = "file:///t/main.rut";
    let src = "function go(ready: boolean) -> nil {\n    let flag: string = \"a\";\n    if (ready) {\n        let flag: int32 = 1;\n        fl\n    }\n    fl\n}\n";
    let items = s.complete_at(uri, src, "        fl", 1);
    let flag = item(&items, "flag");
    assert!(
        flag["detail"].as_str().unwrap().contains("int32"),
        "the inner shadow wins inside its scope: {}",
        flag
    );
    let src = "function go(ready: boolean) -> nil {\n    if (ready) {\n        let tmp: int32 = 1;\n        tm\n    }\n    tm\n}\n";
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
    let src = "function go() -> nil {\n    let che = 1;\n}\n";
    let items = s.complete_at(uri, src, "let ch", 1);
    let ls = labels(&items);
    assert!(
        !ls.contains(&"che"),
        "the declaration's own ident stays off"
    );
    assert!(!ls.contains(&"ch"), "the half-typed name stays off: {ls:?}");
    let src = "function go() -> nil {\n    let che = 1;\n    che\n}\n";
    let items = s.complete_at(uri, src, "    che", 1);
    assert!(offers(&items, "che"), "{:?}", labels(&items));
}

// ---- the end-of-buffer scope fix (plan3 phase 1, A7) ----

/// the List probe doc's head — a type with a field and an impl
/// method for the member tier to answer with
const EOF_LIST_HEAD: &str = "\
struct List {
    items: int32;

    function count(self) -> int32 { return 0; }
}
";

#[test]
fn member_completion_survives_the_end_of_buffer() {
    // THE regression: the text ends EXACTLY at the incomplete stmt
    let mut s = S::boot();
    let uri = "file:///t/main.rut";
    let src =
        format!("{EOF_LIST_HEAD}function go() -> nil {{\n    let list = List::new();\n    list.");
    let items = s.complete_at(uri, &src, "    list.", 1);
    let ls = labels(&items);
    assert!(ls.contains(&"items"), "the field completes at EOF: {ls:?}");
    assert!(ls.contains(&"count"), "the method completes at EOF: {ls:?}");
    assert!(
        !ls.contains(&"function"),
        "no keyword dump after a dot: {ls:?}"
    );

    // one trailing newline — the same hole (the block span still
    // ends at the EOF token)
    let src =
        format!("{EOF_LIST_HEAD}function go() -> nil {{\n    let list = List::new();\n    list.\n");
    let items = s.complete_at(uri, &src, "    list.", 1);
    let ls = labels(&items);
    assert!(
        ls.contains(&"items") && ls.contains(&"count"),
        "the member list survives the newline: {ls:?}"
    );

    // last stmt before `}` — the closed-block shape guards today's
    // behavior behind the fix
    let src = format!(
        "{EOF_LIST_HEAD}function go() -> nil {{\n    let list = List::new();\n    list.\n}}\n"
    );
    let items = s.complete_at(uri, &src, "    list.", 1);
    let ls = labels(&items);
    assert!(ls.contains(&"items") && ls.contains(&"count"), "{ls:?}");
}

#[test]
fn locals_complete_at_the_end_of_buffer() {
    // A1 at EOF (post-A7): the doc ends mid-statement
    let mut s = S::boot();
    let uri = "file:///t/main.rut";
    let src = "function go() -> nil {\n    let checked: string = \" \";\n    che";
    let items = s.complete_at(uri, src, "    che", 1);
    let ls = labels(&items);
    assert!(
        ls.contains(&"checked"),
        "the local completes at EOF: {ls:?}"
    );

    // the receiver itself still resolves for member completion when
    // the receiver is the LAST thing before the cursor
    let src =
        format!("{EOF_LIST_HEAD}function go() -> nil {{\n    let list = List::new();\n    li");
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
            "function go() -> nil {\n    let checked: string = \" \";\n}\n",
            "}\n",
            1usize,
        ),
        (
            "function go() -> nil {\n    let checked: string = \" \";\n}",
            "}",
            1,
        ),
    ] {
        let items = s.complete_at(uri, src, needle, occ);
        let ls = labels(&items);
        assert!(
            !ls.contains(&"checked"),
            "no leak past a closed block ({src:?}): {ls:?}"
        );
    }
    // and a closed first fn never leaks into an unterminated second
    let src = "function a() -> nil {\n    let alpha: int32 = 1;\n}\nfunction b() -> nil {\n    let beta: int32 = 2;\n    be";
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
    n: int32;

    public function status(self) -> int32 { return 200; }
    public function ok(self) -> boolean { return true; }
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
        "{RESP_HEAD}function go() -> nil {{\n    const resp: Response = Response {{ n: 1 }};\n\n    const x = resp.\n    const s = resp.status();\n}}\n"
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
    assert!(
        !ls.contains(&"function"),
        "no keyword dump after a dot: {ls:?}"
    );

    // the ident-led follower (`log.info(..);`) — the shape that used
    // to swallow into a CLEAN parse (`resp.log.info(..)`): zero
    // diagnostics, the member span on the next line, an empty answer.
    // The guard now refuses the later-line member; the list answers
    // and the law's diag names the line, at the dot.
    let src = format!(
        "{RESP_HEAD}function go() -> nil {{\n    const resp: Response = Response {{ n: 1 }};\n\n    const x = resp.\n    log.info(\"hi\");\n}}\n"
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
        "{RESP_HEAD}function go() -> nil {{\n    const resp: Response = Response {{ n: 1 }};\n    const x = resp.s\n}}\n"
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
    // the sync the editor's dot keystroke actually rides (the stored
    // doc is reparsed cold from the request text); the analyze-and-
    // complete-same-text shape never exercises it. The `;` after the
    // dot refuses the member door → the rung → the full list.
    let done = format!(
        "{RESP_HEAD}function go() -> nil {{\n    const resp: Response = Response {{ n: 1 }};\n    const x = resp.;\n}}\n"
    );
    s.analyze(uri, &done);
    let typed = done.replace("\r\n", "\n");
    let (l, c) = pos_after(&typed, "const x = resp.", 1);
    let items = s.complete_pos(uri, &typed, l, c);
    let ls = labels(&items);
    assert!(
        ls.contains(&"status") && ls.contains(&"ok"),
        "the dot keystroke's sync answers the list: {ls:?}"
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
    s.index_file_at("file:///deps/things/index.rut", "export struct Thing {\n inner: int32;\n public function new(v: int32) -> Self { return Self { inner: v }; }\n public function m(self) -> Self { return self; }\n public function done(self) -> int32 { return 1; }\n}\n", Some("things"), "index.rut");
    let uri = "file:///t/main.rut";
    let src = "import { Thing } from \"things\";\noffer function main() -> nil {\n    Thing::new(1).m().\n}\n";
    let items = s.complete_at(uri, src, "Thing::new(1).m().", 1);
    let ls = labels(&items);
    assert!(
        ls.contains(&"m") && ls.contains(&"done"),
        "the `-> Self` rung completes the impl surface: {ls:?}"
    );

    // `m` answers `Self`, so the second ring steps to the same type
    let src = "import { Thing } from \"things\";\noffer function main() -> nil {\n    Thing::new(1).m().m().\n}\n";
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
    s.index_file_at(
        "file:///std/http/index.rut",
        include_str!("../../../pkgs/http/rut/src/index.rut"),
        Some("http"),
        "index.rut",
    );
    let uri = "file:///t/main.rut";
    let src = "import { HttpClient } from \"http\";\noffer function main() -> nil {\n    let r = HttpClient::new().request()\n        .header(\"Content-Type\", \"application/json\").\n}\n";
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
        // `import { mk } from "@/m"` binds `mk` in this file: the bare tier
        // offers it like any bound name — with NO import edit (the
        // auto-import tier's duplicate loses the label dedup); the
        // type tier offers the use-bound type; the own-package name
        // as the head binds the same way
        let (mut s, _io) = rut_new::boot();
        let uri = rut_new::at("src/child/index.rut");
        let src = "import { mk } from \"@/m\";\nfunction k() -> int32 { return mk }\n";
        let items = s.complete_at(&uri, src, "return mk", 1);
        let it = item(&items, "mk");
        assert!(
            it["additionalTextEdits"].is_null(),
            "already bound — no import edit: {it}"
        );
        let src = "import { rootfn } from \"@\";\nfunction k() -> int32 { return root }\n";
        let items = s.complete_at(&uri, src, "return root", 1);
        let it = item(&items, "rootfn");
        assert!(it["additionalTextEdits"].is_null(), "{it}");
        let src = "import { Counter } from \"@/m\";\nfunction k(c: Cou) -> int32 { return 0; }\n";
        let items = s.complete_at(&uri, src, "function k(c: Cou", 1);
        assert!(offers(&items, "Counter"), "the use-bound type: {items:?}");
        assert!(!offers(&items, "secret"), "a private never rides: {items:?}");
    }
}

both_uri_shapes! {
    #[test]
    fn the_own_pkg_head_lists_the_root_never_the_open_document() {
        // the own-package completion face: `import { ⏐ } from "@"` and `app::⏐` in a
        // child list the ROOT module's names — never the open
        // document's own decls (what the fuzzy root landing offered)
        let (mut s, _io) = rut_new::boot();
        let uri = rut_new::at("src/child/index.rut");
        let src = "export function ownname() -> int32 { return 1; }\nimport {  } from \"@\";\nfunction k() -> int32 { return 0; }\n";
        let items = s.complete_at(&uri, src, "import { ", 1);
        assert!(offers(&items, "LIMIT") && offers(&items, "rootfn"), "the root's names: {items:?}");
        assert!(!offers(&items, "ownname"), "the open document's decl is no export of the root: {items:?}");
        let src = "export function ownname() -> int32 { return 1; }\nimport * as app from \"@\";\nfunction k() -> int32 { return app:: }\n";
        let items = s.complete_at(&uri, src, "return app::", 1);
        assert!(offers(&items, "LIMIT") && offers(&items, "rootfn"), "{items:?}");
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
    let src =
        "offer function main() -> nil {\n    let xs = [1];\n    for (let n of xs) {\n    }\n}\n";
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
    let uri = rut_new::at("src/child/index.rut");
    let src = "import { CPI } from \"calc\";\nfunction k() -> float64 { return CP }\n";
    let items = s.complete_at(&uri, src, "return CP", 1);
    assert!(
        !offers(&items, "CPI"),
        "a dep's module const is no bound name: {:?}",
        labels(&items)
    );
    // the control: the same module's export function IS the bound name
    let src = "import { ctop } from \"calc\";\nfunction k() -> int32 { return cto }\n";
    let items = s.complete_at(&uri, src, "return cto", 1);
    assert!(offers(&items, "ctop"), "the dep's export function binds: {items:?}");
}
}

both_uri_shapes! {
#[test]
fn a_computed_head_the_file_never_declares_or_imports_answers_nothing() {
    // law 6 / F59: a COMPUTED type head (the member-call binding `w`,
    // whose type nothing spells) resolves through the doc's own decl
    // and its import edges' packages — a file that neither declares
    // nor imports the type answers NOTHING, even when a mounted
    // package carries exactly one same-named type
    let mut s = S::boot();
    s.index_file_at("file:///deps/aa/index.rut", "export struct Widget {\n    n: int32,\n\n    public function new(n: int32) -> Self { return Self { n: n }; }\n    public function aaa(self) -> int32 { return self.n + 1; }\n}\n", Some("aa"), "index.rut");
    let uri = "file:///ws/app/src/index.rut";
    let src = "offer function main() -> nil {\n    let w = Widget::new(1);\n    w.\n}\n";
    let items = s.complete_at(uri, src, "w.", 1);
    assert!(
        items.is_empty(),
        "an unimported computed head answers nothing: {:?}",
        labels(&items)
    );
    // two mounted same-named types answer nothing either
    s.index_file_at("file:///deps/bb/index.rut", "export struct Widget {\n    n: int32,\n\n    public function new(n: int32) -> Self { return Self { n: n }; }\n    public function bbb(self) -> int32 { return self.n + 2; }\n}\n", Some("bb"), "index.rut");
    let items = s.complete_at(uri, src, "w.", 1);
    assert!(
        items.is_empty(),
        "two same-named mounted types answer nothing: {:?}",
        labels(&items)
    );
}
}

// ---- the const-offer gate (F81 + F82): the compiler's own crossing law ----

both_uri_shapes! {
#[test]
fn an_auto_import_tier_offers_no_foreign_module_const() {
    // the auto-import tier proposed `import { CPI } from "calc"` —
    // the import the compiler refuses (`program.rs`: "a module const
    // does not cross packages; it binds only inside its own package" —
    // probed live: the run errors naming exactly that). The
    // tier's lets loop rides `pkg::same_pkg`: only the asking file's
    // own package answers a const (the core's declared `pub const` is
    // the one import-gated crossing). The types and fns loops
    // are untouched: pub types and fns DO cross packages (the control).
    let (mut s, _io) = rut_new::boot();
    let uri = rut_new::at("src/child/index.rut");
    let src = "function k() -> float64 { return CP }\n";
    let items = s.complete_at(&uri, src, "return CP", 1);
    assert!(
        import_offer(&items, "CPI").is_none(),
        "a foreign module const is no import offer: {:?}",
        labels(&items)
    );
    // the control: the same dep's export function still rides the tier
    let src = "function k() -> int32 { return cm }\n";
    let items = s.complete_at(&uri, src, "return cm", 1);
    assert!(
        import_offer(&items, "cmk").is_some(),
        "a foreign export function is still offered: {:?}",
        labels(&items)
    );
}
}

both_uri_shapes! {
#[test]
fn a_qualified_namespace_tier_answers_the_dep_module_const() {
    // the dep namespace's export surface rides the path tier: a module
    // const is a namespace member (`math::PI` — the namespace law) and
    // its exported fns/types ride beside it
    let (mut s, _io) = rut_new::boot();
    let uri = rut_new::at("src/child/index.rut");
    let src = "import * as calc from \"calc\";\nfunction k() -> float64 { return calc::math::\n}\n";
    let items = s.complete_at(&uri, src, "calc::math::", 1);
    let ls = labels(&items);
    assert!(ls.contains(&"CPI"), "the dep namespace's const answers: {ls:?}");
    assert!(ls.contains(&"cmk"), "the walked export function answers: {ls:?}");
}
}

#[test]
fn a_failed_annotation_lets_row_shows_after_its_semicolon() {
    // `let x: = ;` — the annotation rung failed; the binding row is
    // still there (no annotation, no inferred type) and its scope
    // reaches past the statement's own `;`
    let mut s = S::boot();
    let src = "function f() -> nil { let x: = ; }\n";
    let items = s.complete_at("file:///t/main.rut", src, "let x: = ;", 1);
    assert!(
        offers(&items, "x"),
        "the failed-annotation row completes past its `;`: {:?}",
        labels(&items)
    );
}
