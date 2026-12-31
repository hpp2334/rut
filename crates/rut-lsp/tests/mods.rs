//! The file-module namespace's gate — the laws the file-is-the-module
//! tree carries, driven through the envelopes: the cross-package public
//! gate on namespace surfaces, the intra-package position-path tier
//! under explicit imports, the three-tier visibility predicate, the
//! mounted-file display spellings, the import hovers/renders (namespace
//! name, specifier), and the specifier slot (the world's stamped records
//! beside the open document — its exact list, the typed prefix, the
//! ambiguity detail, no env).

mod common;

use common::*;

/// the app tree: root exports the `layout` namespace (layout exports
/// `grid`, a public struct, a package struct, and a private fn), and
/// `secret` is a single-file child only reached by an explicit edge.
fn mount_app(s: &mut S) {
    s.index_file_at(
        "file:///ws/app/src/index.rut",
        "export * as layout from \"./layout\";\nexport function root_fn() -> int32 { return 1; }\n",
        Some("app"),
        "index.rut",
    );
    s.index_file_at(
        "file:///ws/app/src/layout/index.rut",
        "export * as grid from \"./grid\";\nexport struct Shown {\n    w: int32;\n}\nexport(pkg) struct Hidden {\n    h: int32;\n}\nfunction internal() -> int32 { return 2; }\n",
        Some("app"),
        "layout/index.rut",
    );
    s.index_file_at(
        "file:///ws/app/src/layout/grid/index.rut",
        "export struct Cell {\n    x: int32;\n}\n",
        Some("app"),
        "layout/grid/index.rut",
    );
    s.index_file_at(
        "file:///ws/app/src/secret.rut",
        "export function open() -> int32 { return 4; }\n",
        Some("app"),
        "secret.rut",
    );
}

#[test]
fn the_cross_package_walk_gates_pub_edges() {
    // a dependency's namespace surface rides an explicit namespace
    // import: its public namespace row crosses, a package-private or
    // private row never does, and an unknown segment is a miss
    let mut s = S::boot();
    s.index_file_at(
        "file:///deps/gadgets/index.rut",
        "export * as layout from \"./layout\";\nexport(pkg) * as inner from \"./inner\";\nimport * as hidden from \"./hidden\";\nexport function tag() -> int32 { return 1; }\n",
        Some("gadgets"),
        "index.rut",
    );
    s.index_file_at(
        "file:///deps/gadgets/layout/index.rut",
        "export struct Column {\n    w: int32;\n}\n",
        Some("gadgets"),
        "layout/index.rut",
    );
    let uri = "file:///t/main.rut";
    let src = "import * as gadgets from \"gadgets\";\nfunction f() -> nil { gadgets::\n}\n";
    let items = s.complete_at(uri, src, "gadgets::", 1);
    let ls = labels(&items);
    assert!(
        ls.contains(&"layout"),
        "the public namespace crosses: {ls:?}"
    );
    assert!(ls.contains(&"tag"), "the root's public fn rides: {ls:?}");
    assert!(
        !ls.contains(&"inner"),
        "a package-private namespace never crosses: {ls:?}"
    );
    assert!(
        !ls.contains(&"hidden"),
        "a private namespace never crosses: {ls:?}"
    );
    // the walked namespace's public surface
    let src = "import * as gadgets from \"gadgets\";\nfunction f() -> nil { gadgets::layout::\n}\n";
    let items = s.complete_at(uri, src, "gadgets::layout::", 1);
    assert!(offers(&items, "Column"), "{:?}", labels(&items));
    // unknown segments are honest misses
    let src = "import * as gadgets from \"gadgets\";\nfunction f() -> nil { gadgets::ghost::\n}\n";
    let items = s.complete_at(uri, src, "gadgets::ghost::", 1);
    assert!(
        !offers(&items, "Column") && !offers(&items, "tag"),
        "an unknown namespace segment offers no dep surface: {:?}",
        labels(&items)
    );
}

both_uri_shapes! {
#[test]
fn the_position_head_walks_own_imports_and_the_pkg_name_refuses() {
    // from layout/grid: an explicit own namespace import names the
    // sibling module; the package's own name is no path head (S7) and
    // completes no surface
    let mut s = S::boot();
    mount_app(&mut s);
    let grid_uri = "file:///t/grid.rut";

    let doc = "import * as layout from \"@/layout\";\nexport struct Cell {\n    x: int32;\n}\noffer function main() -> nil {\n    let s: layout.Shown\n}\n";
    s.index_file_at(grid_uri, doc, Some("app"), "layout/grid/index.rut");
    let items = s.complete_at(grid_uri, doc, "let s: layout.", 1);
    assert!(
        offers(&items, "Shown"),
        "the own namespace import resolves: {:?}",
        labels(&items)
    );

    let doc = "import * as layout from \"@/layout\";\nexport struct Cell {\n    x: int32;\n}\noffer function main() -> nil {\n    let t: app.\n}\n";
    s.index_file_at(grid_uri, doc, Some("app"), "layout/grid/index.rut");
    let items = s.complete_at(grid_uri, doc, "let t: app.", 1);
    assert!(
        !offers(&items, "root_fn"),
        "the package's own name is no head: {:?}",
        labels(&items)
    );
}
}

#[test]
fn the_vis_predicate_mirrors_the_compiler_tiers() {
    // public reaches every file, public(pkg) the whole package, private
    // is file-private — read through the position tier
    let mut s = S::boot();
    mount_app(&mut s);
    let root_uri = "file:///ws/app/index.rut";
    let root_doc =
        "export * as layout from \"./layout\";\noffer function main() -> nil {\n    let a: layout.\n}\n";
    s.index_file_at(root_uri, root_doc, Some("app"), "index.rut");
    let items = s.complete_at(root_uri, root_doc, "let a: layout.", 1);
    let ls = labels(&items);
    assert!(ls.contains(&"Shown"), "public reaches the package: {ls:?}");
    assert!(
        ls.contains(&"Hidden"),
        "public(pkg) reaches the whole package: {ls:?}"
    );
    assert!(
        ls.contains(&"grid"),
        "a exported namespace walks intra-package: {ls:?}"
    );
    assert!(
        !ls.contains(&"internal"),
        "a private fn stays in its file: {ls:?}"
    );
}

both_uri_shapes! {
#[test]
fn the_pair_keys_and_the_single_file_display() {
    // the display spells the mounted target's RECORD: the single-file
    // child rides `secret.rut`, the dir-form child `layout/index.rut`,
    // and a namespace whose target is not indexed renders nothing
    let mut s = S::boot();
    mount_app(&mut s);
    let doc = "export * as layout from \"./layout\";\nexport * as secret from \"./secret\";\noffer function main() -> nil { }\n";
    let uri = "file:///ws/app/other.rut";
    s.index_file_at(uri, doc, Some("app"), "index.rut");
    let md = markdown(s.hover_in(uri, doc, "as secret", 1, 3));
    assert!(md.contains("namespace secret — secret.rut"), "{md}");
    let md = markdown(s.hover_in(uri, doc, "as layout", 1, 3));
    assert!(md.contains("namespace layout — layout/index.rut"), "{md}");
    // an unindexed target answers no hover
    let doc2 = "export * as layout from \"./layout\";\nexport * as ghost from \"./ghost\";\noffer function main() -> nil { }\n";
    s.index_file_at(uri, doc2, Some("app"), "index.rut");
    let h = s.hover_in(uri, doc2, "as ghost", 1, 3);
    assert!(no_hover(&h), "an unindexed namespace target is silent: {h}");
}
}

// ---- the display-path law: the editor's facts ride rut-compiler's one law ----

#[test]
fn the_editors_squiggle_names_the_file_the_compiler_names() {
    // the project of ground truth 1 through `analyze`: `src/index.rut`
    // imports the private `Task` of its single-file child `src/imp.rut` —
    // the squiggle names the file the user opens, exactly as the
    // compiler's own G2 message does (`imp.rut`), never the
    // directory-form stamp or a bare `index.rut`
    let mut s = S::boot();
    let root = "file:///ws/imp_app/src/index.rut";
    let child = "file:///ws/imp_app/src/imp.rut";
    s.index_file_at(
        child,
        "struct Task {\n    id: uint32;\n}\n",
        Some("app"),
        "imp.rut",
    );
    let doc = "import { Task } from \"@/imp\";\nimport * as imp from \"@/imp\";\noffer function main() -> nil {\n}\n";
    s.index_file_at(root, doc, Some("app"), "index.rut");
    let a = s.analyze(root, doc);
    let msgs: Vec<&str> = a["diags"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|d| d["message"].as_str())
        .collect();
    assert!(
        msgs.iter().any(
            |m| m.contains("`Task` is not exported by `imp.rut` — mark it `export(pkg)` there")
        ),
        "the squiggle names the file the compiler names: {msgs:?}"
    );
}

#[test]
fn hover_names_a_nested_single_file_child_by_its_path() {
    // the nested single-file chain `src/m.rut` -> `src/m/a.rut` ->
    // `src/m/a/b.rut`: the namespace render, the specifier's hover and
    // the specifier completion detail all spell the root-relative
    // record (`m/a/b.rut`), never the bare basename
    let mut s = S::boot();
    let root = "file:///ws/app/src/index.rut";
    let root_doc = "export * as m from \"./m\";\noffer function main() -> nil {\n}\n";
    s.index_file_at(root, root_doc, Some("app"), "index.rut");
    s.index_file_at(
        "file:///ws/app/src/m.rut",
        "export * as a from \"./m/a\";\n",
        Some("app"),
        "m.rut",
    );
    s.index_file_at(
        "file:///ws/app/src/m/a.rut",
        "export * as b from \"./m/a/b\";\n",
        Some("app"),
        "m/a.rut",
    );
    s.index_file_at(
        "file:///ws/app/src/m/a/b.rut",
        "export struct Task {\n    id: uint32;\n}\n",
        Some("app"),
        "m/a/b.rut",
    );
    let md = markdown(s.hover_in(root, root_doc, "as m", 1, 3));
    assert!(md.contains("namespace m — m.rut"), "{md}");
    let use_doc = "import { Task } from \"@/m/a/b\";\noffer function main() -> nil {\n}\n";
    let md = markdown(s.hover_in(root, use_doc, "@/m/a/b", 1, 0));
    assert!(
        md.lines().any(|l| l.contains("m/a/b.rut")),
        "the specifier's code block: {md}"
    );
    let doc = "import { Task } from \"@/m/a/\nimport * as m from \"@/m\";";
    let col = "import { Task } from \"@/m/a/".len() as u32;
    let items = s.complete_pos(root, doc, 0, col);
    assert!(
        offers(&items, "@/m/a/b"),
        "the record completes by its specifier: {:?}",
        labels(&items)
    );
    assert_eq!(
        item(&items, "@/m/a/b")["detail"],
        "@/m/a/b — own package",
        "{}",
        item(&items, "@/m/a/b")
    );
}

#[test]
fn the_display_prefers_the_asking_files_root_among_same_named_packages() {
    // two mounted packages of ONE name at different directories: the
    // display's target record is the asking file's own package row —
    // the single-file child spells `util.rut`, never another package's
    // `util/index.rut`
    let mut s = S::boot();
    s.index_file_at(
        "file:///ws/one/app/src/index.rut",
        "export * as imp from \"./imp\";\noffer function main() -> nil {\n}\n",
        Some("app"),
        "index.rut",
    );
    s.index_file_at(
        "file:///ws/one/app/src/imp.rut",
        "export function one() -> int32 { return 1; }\n",
        Some("app"),
        "imp.rut",
    );
    let root = "file:///ws/two/app/src/index.rut";
    let doc = "export * as util from \"./util\";\noffer function main() -> nil {\n}\n";
    s.index_file_at(root, doc, Some("app"), "index.rut");
    s.index_file_at(
        "file:///ws/two/app/src/util.rut",
        "export function tag() -> int32 { return 2; }\n",
        Some("app"),
        "util.rut",
    );
    let md = markdown(s.hover_in(root, doc, "as util", 1, 3));
    assert!(
        md.contains("namespace util — util.rut"),
        "the asking file's root is the display base: {md}"
    );
}

#[test]
fn the_one_package_world_display_stays_the_root_relative_path() {
    // the green guard beside the preference pin: with ONE package the
    // display answers the root-relative record
    let mut s = S::boot();
    let root = "file:///ws/app/src/index.rut";
    let doc = "export * as util from \"./util\";\noffer function main() -> nil {\n}\n";
    s.index_file_at(root, doc, Some("app"), "index.rut");
    s.index_file_at(
        "file:///ws/app/src/util.rut",
        "export function tag() -> int32 { return 2; }\n",
        Some("app"),
        "util.rut",
    );
    let md = markdown(s.hover_in(root, doc, "as util", 1, 3));
    assert!(
        md.contains("namespace util — util.rut"),
        "the one-package display is unchanged: {md}"
    );
}

// ---- the specifier slot: the world's stamped records beside the doc ----
// Nothing extra is written to disk: the slot reads the world's indexed
// records (the old disk probe died with the file-is-the-module law).

both_uri_shapes! {
#[test]
fn the_specifier_slot_lists_exactly_the_indexed_records() {
    let mut s = S::boot();
    let uri = "file:///ws/app/src/index.rut";
    s.index_file_at(uri, "offer function main() -> nil {\n}\n", Some("app"), "index.rut");
    s.index_file_at(
        "file:///ws/app/src/harness/index.rut",
        "export function run() -> nil {\n}\n",
        Some("app"),
        "harness/index.rut",
    );
    s.index_file_at(
        "file:///ws/app/src/harness/opencode/index.rut",
        "export function boot() -> nil {\n}\n",
        Some("app"),
        "harness/opencode/index.rut",
    );
    s.index_file_at(
        "file:///ws/app/src/util.rut",
        "export function tag() -> int32 { return 1; }\n",
        Some("app"),
        "util.rut",
    );
    s.index_file_at("file:///ws/app/src/both/index.rut", "", Some("app"), "both/index.rut");
    s.index_file_at("file:///ws/app/src/both.rut", "", Some("app"), "both.rut");
    let doc = "import { x } from \"@/";
    let items = s.complete_at(uri, doc, "from \"", 1);
    let ls = labels(&items);
    for want in ["@/harness", "@/harness/opencode", "@/util", "@/both"] {
        assert!(ls.contains(&want), "the record stem {want} completes: {ls:?}");
    }
    assert_eq!(
        ls.iter().filter(|l| **l == "@/both").count(),
        1,
        "both spellings offer ONCE: {ls:?}"
    );
    assert_eq!(
        item(&items, "@/harness")["kind"],
        k::MODULE,
        "{}",
        item(&items, "@/harness")
    );
    assert_eq!(
        item(&items, "@/util")["detail"],
        "@/util — own package",
        "{}",
        item(&items, "@/util")
    );
    assert!(
        item(&items, "@/both")["detail"]
            .as_str()
            .unwrap()
            .contains("both both.rut and both/index.rut exist; keep one"),
        "{}",
        item(&items, "@/both")
    );
}
}

#[test]
fn the_specifier_slot_filters_on_the_typed_prefix() {
    let mut s = S::boot();
    let uri = "file:///ws/app/src/index.rut";
    s.index_file_at(
        uri,
        "offer function main() -> nil {\n}\n",
        Some("app"),
        "index.rut",
    );
    s.index_file_at(
        "file:///ws/app/src/harness/index.rut",
        "export function run() -> nil {\n}\n",
        Some("app"),
        "harness/index.rut",
    );
    s.index_file_at(
        "file:///ws/app/src/util.rut",
        "export function tag() -> int32 { return 1; }\n",
        Some("app"),
        "util.rut",
    );
    let items = s.complete_at(uri, "import { x } from \"@/har", "from \"@/har", 1);
    assert_eq!(labels(&items), ["@/harness"], "{:?}", labels(&items));
    let items = s.complete_at(uri, "import { x } from \"@/ut", "from \"@/ut", 1);
    assert_eq!(labels(&items), ["@/util"], "{:?}", labels(&items));
    let items = s.complete_at(uri, "import { x } from \"@/zz", "from \"@/zz", 1);
    assert!(
        items.is_empty(),
        "a dead prefix is an empty list: {:?}",
        labels(&items)
    );
}

#[test]
fn the_specifier_slot_needs_no_env_and_only_the_world() {
    // no env at all — the slot still answers the world's indexed
    // records (the disk probe died); an unstamped doc carries no own
    // package, so the own-record spellings stay off
    let mut s = S::boot();
    let stamped = "file:///ws/app/src/index.rut";
    s.index_file_at(
        stamped,
        "offer function main() -> nil {\n}\n",
        Some("app"),
        "index.rut",
    );
    s.index_file_at(
        "file:///ws/app/src/harness/index.rut",
        "export function run() -> nil {\n}\n",
        Some("app"),
        "harness/index.rut",
    );
    let items = s.complete_at(stamped, "import { x } from \"@/har", "from \"@/har", 1);
    assert!(
        offers(&items, "@/harness"),
        "the indexed record completes without an env: {:?}",
        labels(&items)
    );
    let unstamped = "file:///t/main.rut";
    let items = s.complete_at(unstamped, "import { x } from \"@/har", "from \"@/har", 1);
    assert!(
        !offers(&items, "@/harness"),
        "an unstamped doc names no own package: {:?}",
        labels(&items)
    );
}

#[test]
fn the_specifier_slot_spells_the_indexed_record_only() {
    // a stray `.d.rut` file not stamped into the package never offers:
    // the candidates are the world's own records, not a disk guess
    let mut s = S::boot();
    let uri = "file:///ws/app/src/index.rut";
    s.index_file_at(
        uri,
        "offer function main() -> nil {\n}\n",
        Some("app"),
        "index.rut",
    );
    s.index_file_at(
        "file:///ws/app/src/harness/index.rut",
        "export function run() -> nil {\n}\n",
        Some("app"),
        "harness/index.rut",
    );
    s.index_file_at(
        "file:///ws/app/src/util.rut",
        "export function tag() -> int32 { return 1; }\n",
        Some("app"),
        "util.rut",
    );
    let items = s.complete_at(uri, "import { x } from \"@/", "from \"", 1);
    let ls = labels(&items);
    assert!(
        ls.contains(&"@/harness") && ls.contains(&"@/util"),
        "{ls:?}"
    );
    assert!(
        !ls.contains(&"@/net") && !ls.contains(&"@/net/mod"),
        "no disk-only lookalike offers: {ls:?}"
    );
}
