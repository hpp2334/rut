//! The builder's public-API pin: `ModuleTreeBuilder` is the only
//! constructor of the frozen `ModuleTree`, and its insertion semantics
//! (`ensure_*` first-wins, `set_*` overwrite, `build` freeze) answer the
//! tree's mod-path laws unchanged.

use std::collections::BTreeMap;

use rut_ast::Vis;
use rut_compiler::{ModuleTree, ModuleTreeBuilder};

#[test]
fn from_children_implies_parent_rows_and_build_answers_walks() {
    let tree: ModuleTree = ModuleTreeBuilder::from_children(
        [("layout", Vis::Pub), ("layout/grid", Vis::Pkg)].into_iter(),
    )
    .build();
    assert!(tree.has_scope("layout"));
    assert!(tree.has_scope("layout/grid"));
    assert_eq!(
        tree.mounted().collect::<Vec<_>>(),
        ["layout", "layout/grid"]
    );
    assert_eq!(tree.head("layout", "grid"), Some("layout/grid".to_string()));
    assert_eq!(
        tree.walk("", &["layout", "grid"]),
        Ok("layout/grid".to_string())
    );
    assert_eq!(tree.walk_pub("", &["layout", "grid"]), None);
    assert_eq!(tree.walk_pub("", &["layout"]), Some("layout".to_string()));
}

#[test]
fn ensure_keeps_first_row_and_set_overwrites() {
    let row = |name: &str, path: &str| {
        let mut children = BTreeMap::new();
        children.insert(name.to_string(), (path.to_string(), Vis::Pub));
        children
    };

    let mut builder = ModuleTreeBuilder::new();
    builder.set_scope("", "", row("m", "m"));
    builder.ensure_scope("m", "", row("a", "m/a"));
    builder.ensure_scope("m", "", row("b", "m/b"));
    assert!(builder.has_scope("m"));
    assert!(!builder.has_scope("n"));
    let ensured = builder.build();
    assert_eq!(ensured.walk("", &["m", "a"]), Ok("m/a".to_string()));
    assert!(ensured.walk("", &["m", "b"]).is_err());

    let mut builder = ModuleTreeBuilder::new();
    builder.set_scope("", "", row("m", "m"));
    builder.set_scope("m", "", row("a", "m/a"));
    builder.set_scope("m", "", row("b", "m/b"));
    assert!(builder.has_scope("m"));
    let overwritten = builder.build();
    assert!(overwritten.walk("", &["m", "a"]).is_err());
    assert_eq!(overwritten.walk("", &["m", "b"]), Ok("m/b".to_string()));

    let flat = ModuleTreeBuilder::new().build();
    assert_eq!(flat.head("", "pkg"), None);
    assert!(flat.walk("", &["a"]).is_err());
}

/// The own-package name is laid through the builder door and answers
/// the root module — only for a non-flat tree with a name.
#[test]
fn own_name_door_answers_the_root_module() {
    let tree = ModuleTreeBuilder::from_children([("layout", Vis::Pub)].into_iter())
        .own_name("gadgets")
        .build();
    assert_eq!(tree.head("layout", "gadgets"), Some(String::new()));

    let unnamed = ModuleTreeBuilder::from_children([("layout", Vis::Pub)].into_iter()).build();
    assert_eq!(unnamed.head("layout", "gadgets"), None);

    let flat_named = ModuleTreeBuilder::new().own_name("pkg").build();
    assert_eq!(flat_named.head("", "pkg"), None);
}
