//! Struct admission bounds: `struct Box<K requires Hash> { .. }` parses
//! on the struct head exactly as a class's does (the collector admits
//! them at instantiation), and the AST records the bound rows.

mod common;

use common::parse;
use rut_ast::parser::Mode;
use rut_ast::ItemRef;

#[test]
fn struct_head_takes_requires_bounds() {
    let src = "\
interface Show { fn show(self) -> str; }
struct S<T requires Show> { v: T; }
";
    let (doc, diags) = parse(src, Mode::Impl);
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let ast = doc.ast();
    let items = ast.root().items(ast);
    let ItemRef::Struct(sh) = items[1] else {
        panic!("expected a struct, got {:?}", items[1]);
    };
    let d = sh.get(ast);
    assert_eq!(d.generics.len(), 1);
    assert_eq!(d.requires.len(), 1, "the bound row rides the struct");
    assert_eq!(ast.name(d.requires[0].0), "T");
}

#[test]
fn class_head_bounds_still_parse() {
    let src = "\
interface Show { fn show(self) -> str; }
class C<T requires Show> { v: T; }
";
    let (doc, diags) = parse(src, Mode::Impl);
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let ast = doc.ast();
    let items = ast.root().items(ast);
    let ItemRef::Class(ch) = items[1] else {
        panic!("expected a class, got {:?}", items[1]);
    };
    assert_eq!(ch.get(ast).requires.len(), 1);
}

#[test]
fn unbounded_struct_has_no_bound_rows() {
    let (doc, diags) = parse("struct P<A, B> { a: A; b: B; }\n", Mode::Impl);
    assert!(diags.is_empty(), "{diags:?}");
    let ast = doc.ast();
    let ItemRef::Struct(sh) = ast.root().items(ast)[0] else {
        panic!("expected a struct");
    };
    let d = sh.get(ast);
    assert_eq!(d.generics.len(), 2);
    assert!(d.requires.is_empty());
}

#[test]
fn struct_bound_rides_the_tree_edges_and_the_name_inventory() {
    // the index edge + name inventory mirror the class arms: a bound's
    // `TyRef` is a child of the struct node (cursor/ancestors/
    // remove_subtree see it) and its `Hash` ident is a name position.
    let src = "interface Hash { fn hash(self) -> u64; }\nstruct Box<K requires Hash> { k: K; }\n";
    let (doc, diags) = parse(src, Mode::Impl);
    assert!(diags.is_empty(), "{diags:?}");
    let ast = doc.ast();
    let ItemRef::Struct(sh) = ast.root().items(ast)[1] else {
        panic!("expected a struct");
    };
    let pos = src.rfind("Hash").unwrap() as u32;
    let h = ast.node_at(pos).expect("the bound type sits in the tree");
    assert_eq!(
        ast.parent(h),
        Some(sh.any()),
        "the bound hangs off the struct"
    );
    let names = rut_ast::name_positions(ast);
    assert!(
        names
            .iter()
            .any(|(span, id)| span.lo == pos && ast.name(*id) == "Hash"),
        "the bound's type name is in the inventory"
    );
}
