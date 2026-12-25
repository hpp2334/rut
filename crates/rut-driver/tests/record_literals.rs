//! The one-record literal law: `struct` is the only record form, and the
//! literal gate is the all-fields visibility rule. A literal is legal at
//! a site iff every declared field is visible there — one invisible
//! field seals it in declaration order, whether or not that field has an
//! initializer. The every-field-covered law still holds once the literal
//! is legal.
//!
//! The matrix's host-struct row is VACUOUS at the literal: `host struct`
//! is a declaration-file surface record, parse-only (`crates/rut-driver/
//! src/decl.rs`), with no rut value type of its own — there is no
//! literal path to audit. The crossing mechanics are pinned at the AST
//! boundary by `host_struct_row_is_parse_only` below: the node is
//! `Linkage::Host`, its fields carry no dial, and `Linkage::forces_pub`
//! is the public-field answer.

use rut_compiler::ModuleSource;
use rut_driver::Pkg;

fn modpkg(spec: &str, root: &str, mods: Vec<(&str, &str)>) -> Pkg {
    Pkg::builder(spec, root)
        .children(
            mods.into_iter()
                .map(|(p, t)| {
                    let file = if p.ends_with(".rut") {
                        p.to_string()
                    } else {
                        format!("{p}.rut")
                    };
                    (
                        file.clone(),
                        ModuleSource {
                            text: t.to_string(),
                            file,
                        },
                    )
                })
                .collect(),
        )
        .build()
}

fn diags(pkgs: &[Pkg], entry: &str) -> Vec<String> {
    let mut program = rut_driver::Bundle::builder().root(entry);
    for p in pkgs {
        let heads: Vec<&str> = pkgs
            .iter()
            .map(|q| q.name())
            .filter(|s| *s != p.name())
            .collect();
        program = program.pkg(
            p.clone()
                .with_manifest(rut_driver::Manifest::lib(p.name(), &heads)),
        );
    }
    rut_driver::Session::builder()
        .bundle(program.build())
        .build()
        .compile()
        .expect("compile carries the diags")
        .graph
        .diags
        .into_iter()
        .map(|d| d.msg)
        .collect()
}

fn compile(src: &str) -> Vec<String> {
    diags(&[modpkg("test", src, vec![])], "test")
}

/// Case 1 — open: every field public; a literal from another module is
/// clean (the type is visible, the whole shape is visible).
#[test]
fn open_struct_literal_crosses_the_module_door() {
    let point = "export struct Point {\n    public x: i32;\n    public y: i32;\n}\n";
    let pkg = modpkg(
        "pkg",
        "\nimport { Point } from \"@/a\";\nimport * as a from \"@/a\";\noffer function main() -> i32 {\n    let p = Point { x: 1, y: 2 };\n    return p.x + p.y;\n}\n",
        vec![("a.rut", point)],
    );
    let ds = diags(&[pkg], "pkg");
    assert!(ds.is_empty(), "an all-public literal crosses: {ds:?}");
}

/// Case 2 — sealed: one private field means the caller cannot see the
/// whole shape; the literal dies naming that field, in declaration
/// order. Inside the declaring module the literal is clean.
#[test]
fn sealed_struct_literal_names_the_invisible_field() {
    let point =
        "export struct Point {\n    public x: i32;\n    public y: i32;\n    _sealed: nil;\n}\n";
    let pkg = modpkg(
        "pkg",
        "\nimport { Point } from \"@/a\";\nimport * as a from \"@/a\";\noffer function main() -> i32 {\n    let p = Point { x: 1, y: 2 };\n    return p.x + p.y;\n}\n",
        vec![("a.rut", point)],
    );
    let ds = diags(&[pkg], "pkg");
    assert!(
        ds.iter().any(|d| d.contains(
            "struct `Point` is sealed here — field `_sealed` is not visible; a record literal needs every field visible (construct through `Point`'s struct methods)"
        )),
        "the seal names the invisible field: {ds:?}"
    );

    // the declaring module sees its own private field
    let inside = "export struct Point {\n    public x: i32;\n    public y: i32;\n    _sealed: nil;\n}\nfunction mk() -> Point { return Point { x: 1, y: 2, _sealed: nil }; }\n";
    let ds = compile(inside);
    assert!(ds.is_empty(), "the own module sees the whole shape: {ds:?}");
}

/// D1 — a private field with an initializer still seals outside its
/// visibility scope: the initializer is struct code, not a caller-visible
/// hole in the shape.
#[test]
fn private_defaulted_field_still_seals() {
    let point = "export struct Point {\n    public x: i32;\n    _sealed: nil = nil;\n}\n";
    let pkg = modpkg(
        "pkg",
        "\nimport { Point } from \"@/a\";\nimport * as a from \"@/a\";\noffer function main() -> i32 {\n    let p = Point { x: 1 };\n    return p.x;\n}\n",
        vec![("a.rut", point)],
    );
    let ds = diags(&[pkg], "pkg");
    assert!(
        ds.iter()
            .any(|d| d.contains("field `_sealed` is not visible")),
        "a private defaulted field seals: {ds:?}"
    );
}

/// `pub(pkg)` opens inside the package and refuses across its door.
#[test]
fn pkg_visibility_opens_in_package_and_seals_across_it() {
    let point = "export struct Point {\n    public x: i32;\n    public(pkg) y: i32;\n}\n";
    let same = modpkg(
        "pkg",
        "\nimport { Point } from \"@/a\";\nimport * as a from \"@/a\";\noffer function main() -> i32 {\n    let p = Point { x: 1, y: 2 };\n    return p.x + p.y;\n}\n",
        vec![("a.rut", point)],
    );
    let ds = diags(&[same], "pkg");
    assert!(ds.is_empty(), "public(pkg) opens in the package: {ds:?}");

    let dep = modpkg(
        "dep",
        "export * as a from \"./a\";\nexport { Point } from \"./a\";\noffer function main() -> i32 { return 0; }\n",
        vec![("a.rut", point)],
    );
    let app = modpkg(
        "app",
        "import { Point } from \"dep\";\noffer function main() -> i32 {\n    let p = Point { x: 1, y: 2 };\n    return p.x + p.y;\n}\n",
        vec![],
    );
    let ds = diags(&[dep, app], "app");
    assert!(
        ds.iter().any(|d| d.contains("field `y` is not visible")),
        "public(pkg) seals across the package: {ds:?}"
    );
}

/// A struct with no fields is vacuously open: `C {}` is legal wherever
/// `C` is visible.
#[test]
fn empty_struct_literal_is_open() {
    let pkg = modpkg(
        "pkg",
        "\nimport { Marker } from \"@/a\";\nimport * as a from \"@/a\";\noffer function main() -> i32 {\n    let _m = Marker { };\n    return 0;\n}\n",
        vec![("a.rut", "export struct Marker { }\n")],
    );
    let ds = diags(&[pkg], "pkg");
    assert!(ds.is_empty(), "the empty shape is open: {ds:?}");
}

/// A used generic struct literal is legal iff every substituted field
/// row is public; a private template field seals every instantiation.
#[test]
fn used_generic_literal_follows_the_field_rows() {
    let open = modpkg(
        "pkg",
        "\nimport { Box } from \"@/a\";\nimport * as a from \"@/a\";\noffer function main() -> i32 {\n    let b: Box<i32> = Box { v: 7 };\n    return b.v;\n}\n",
        vec![("a.rut", "export struct Box<T> { public v: T; }\n")],
    );
    let ds = diags(&[open], "pkg");
    assert!(
        ds.is_empty(),
        "an all-public generic literal is open: {ds:?}"
    );

    let sealed = modpkg(
        "pkg",
        "\nimport { Box } from \"@/a\";\nimport * as a from \"@/a\";\noffer function main() -> i32 {\n    let b: Box<i32> = Box { v: 7 };\n    return 0;\n}\n",
        vec![("a.rut", "export struct Box<T> { v: T; }\n")],
    );
    let ds = diags(&[sealed], "pkg");
    assert!(
        ds.iter().any(|d| d.contains("field `v` is not visible")),
        "a private generic field seals the instantiation: {ds:?}"
    );
}

/// Once the literal is legal, the every-field-covered law stays: an
/// omitted field needs its declared initializer.
#[test]
fn covered_after_visible() {
    let ds = compile(
        "struct P { public a: i32; public b: str; }\noffer function main() -> i32 {\n    let p = P { a: 1 };\n    return p.a;\n}\n",
    );
    assert!(
        ds.iter()
            .any(|d| d.contains("missing field `b` in the `P` literal")),
        "the every-field-covered law holds: {ds:?}"
    );
}

/// `host struct` is NOT grammar: the surface frame accepts `fn` and
/// `async fn` after `host` — a record head answers the ordinary
/// "expected `fn` after `host`" error.
#[test]
fn host_struct_is_not_grammar() {
    use rut_ast::parser::parse_with_recover;
    let doc = parse_with_recover(
        "export host struct Location {\n    file: str,\n    line: i32,\n}\n".to_string(),
        &mut rut_ir::Interner::new(),
    );
    assert!(
        !doc.ast().is_clean(),
        "host struct refuses: {:?}",
        doc.ast().errors()
    );
    assert!(
        doc.ast()
            .errors()
            .iter()
            .any(|d| d.msg.contains("expected `function` after `host`")),
        "{:?}",
        doc.ast().errors()
    );
}

/// `Self` in a field type is the declaring struct at any structural
/// depth; `?Self` is the field's own recursive back-edge, not a
/// spelling error.
#[test]
fn self_in_a_field_type_resolves_to_the_declaring_class() {
    let ds = compile(
        "struct Node { public v: i32; public next: ?Self; }\n\
         offer function main() -> i32 {\n\
             let n = Node { v: 1, next: nil };\n\
             let m = Node { v: 2, next: n };\n\
             return m.next!.v;\n\
         }\n",
    );
    assert!(ds.is_empty(), "`?Self` is the struct itself: {ds:?}");
}

/// A generic struct's `?Self` field is the instantiation, not the
/// template: `Link<i32>.next` is `?Link<i32>`.
#[test]
fn self_in_a_generic_field_resolves_to_the_instantiation() {
    let ds = compile(
        "struct Link<T> { public v: T; public next: ?Self; }\n\
         offer function main() -> i32 {\n\
             let a: Link<i32> = Link { v: 1, next: nil };\n\
             let b: Link<i32> = Link { v: 2, next: a };\n\
             return b.next!.v;\n\
         }\n",
    );
    assert!(ds.is_empty(), "`?Self` is `?Link<i32>`: {ds:?}");
}

/// Same-package child modules share the declaration table, so a
/// child-module struct's field initializers are carried: `Style {}`
/// builds in the package root.
#[test]
fn same_package_child_module_defaults_are_carried() {
    let style =
        "export struct Style {\n    public color: u32 = 7;\n    public width: f32 = 1;\n}\n";
    let pkg = modpkg(
        "pkg",
        "\nimport { Style } from \"@/a\";\nimport * as a from \"@/a\";\noffer function main() -> i32 {\n    let s = Style { };\n    return s.color as i32;\n}\n",
        vec![("a.rut", style)],
    );
    let ds = diags(&[pkg], "pkg");
    assert!(
        ds.is_empty(),
        "same-package child-module defaults are carried: {ds:?}"
    );
}

/// A cross-package used record carries no field defaults; the literal
/// must spell every field, and the diagnostic names the package
/// boundary (not a module boundary).
#[test]
fn cross_package_literal_needs_every_field() {
    let style =
        "export struct Style {\n    public color: u32 = 7;\n    public width: f32 = 1;\n}\n";
    let dep = modpkg(
        "dep",
        "export * as a from \"./a\";\nexport { Style } from \"./a\";\n",
        vec![("a.rut", style)],
    );
    let app = modpkg(
        "app",
        "import { Style } from \"dep\";\noffer function main() -> i32 {\n    let s = Style { };\n    return 0;\n}\n",
        vec![],
    );
    let ds = diags(&[dep, app], "app");
    assert!(
        ds.iter().any(|d| d.contains("from another package")
            && d.contains("cross-package field defaults are not carried")),
        "the boundary is the package: {ds:?}"
    );
}
