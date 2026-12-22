//! The builder's public-API pin: `ModuleTreeBuilder` is the only
//! constructor of the frozen `ModuleTree`; its row mount, first-mount-wins
//! completion, re-export rows, and node walks answer the node law.

use rut_ast::Vis;
use rut_compiler::{ModuleFileId, ModuleId, ModuleTreeBuilder, PubMiss, ReexportEdge};

#[test]
fn mounted_rows_answer_the_walks() {
    let mut b = ModuleTreeBuilder::new();
    let layout = b.mount_row("layout", Vis::Pub, None);
    let grid = b.mount_row("layout/grid", Vis::Pkg, None);
    b.bind_file(ModuleFileId(0), ModuleId::ROOT);
    b.bind_file(ModuleFileId(1), layout);
    b.bind_file(ModuleFileId(2), grid);
    let tree = b.build();
    assert_eq!(tree.at_file(ModuleFileId(0)), Some(ModuleId::ROOT));
    assert_eq!(tree.at_file(ModuleFileId(1)), Some(layout));
    assert_eq!(tree.at_file(ModuleFileId(2)), Some(grid));
    assert_eq!(tree.mounted().collect::<Vec<_>>(), [layout, grid]);
    assert_eq!(tree.key(grid), "layout/grid");
    assert_eq!(tree.parent(grid), Some(layout));
    assert_eq!(tree.name(grid), "grid");
    assert_eq!(tree.head(layout, "grid"), Some(grid));
    assert_eq!(tree.head(grid, "layout"), Some(layout)); // two ancestors up
    assert_eq!(tree.walk(ModuleId::ROOT, &["layout", "grid"]), Ok(grid));
    assert_eq!(
        tree.walk(ModuleId::ROOT, &["grid"]),
        Err((0, ModuleId::ROOT))
    );
    assert_eq!(
        tree.walk_pub(ModuleId::ROOT, &["layout", "grid"]),
        Err((1, PubMiss::NotPub))
    );
    assert_eq!(tree.walk_pub(ModuleId::ROOT, &["layout"]), Ok(layout));
    assert_eq!(
        tree.walk_pub(ModuleId::ROOT, &["grid"]),
        Err((0, PubMiss::NotModule))
    );
}

#[test]
fn within_is_segment_aware() {
    let mut b = ModuleTreeBuilder::new();
    let layout = b.mount_row("layout", Vis::Pub, None);
    let layoutx = b.mount_row("layoutx", Vis::Pub, None);
    let tree = b.build();
    assert!(tree.within(layout, layout));
    assert!(!tree.within(layoutx, layout));
    assert!(tree.within(ModuleId::ROOT, ModuleId::ROOT));
}

#[test]
fn vis_crosses_is_the_visibility_table() {
    let mut b = ModuleTreeBuilder::new();
    let helper = b.mount_row("helper", Vis::Pub, None);
    let layout = b.mount_row("layout", Vis::Pub, None);
    let grid = b.mount_row("layout/grid", Vis::Pub, None);
    let other = b.mount_row("layout/other", Vis::Pub, None);
    let tree = b.build();
    assert!(tree.vis_crosses(grid, grid, Vis::Self_));
    assert!(!tree.vis_crosses(other, grid, Vis::Self_));
    assert!(tree.vis_crosses(layout, grid, Vis::Super));
    assert!(!tree.vis_crosses(ModuleId::ROOT, grid, Vis::Super));
    assert!(tree.vis_crosses(helper, layout, Vis::Pkg));
    assert!(tree.vis_crosses(ModuleId::ROOT, grid, Vis::Pub));
}

#[test]
fn a_fileless_prefix_is_a_real_node_and_completes_in_place() {
    let mut b = ModuleTreeBuilder::new();
    let deep = b.mount_row("a/b/c", Vis::Pub, Some("a/b/c.rut"));
    let a_b = b.mount_row("a/b", Vis::Pkg, Some("a/b.rut")); // completes the placeholder
    let tree = b.build();
    let a = tree.parent(a_b).expect("the implied ancestor");
    assert_eq!(tree.parent(deep), Some(a_b));
    assert_eq!(tree.key(a), "a");
    assert_eq!(tree.display(a), "a/mod.rut"); // still fileless → the bare law
    assert_eq!(tree.display(a_b), "a/b.rut");
    assert_eq!(tree.edge(a_b), Vis::Pkg);
    assert_eq!(tree.display(deep), "a/b/c.rut");
}

#[test]
fn first_mount_wins_and_set_children_overwrites() {
    let mut b = ModuleTreeBuilder::new();
    let m = b.mount_row("m", Vis::Self_, Some("m.rut"));
    assert_eq!(b.mount_row("m", Vis::Pub, Some("other.rut")), m); // unchanged
    b.add_child(m, "a", Vis::Pub);
    b.set_children(m, [("b", Vis::Pub)].into_iter());
    let tree = b.build();
    assert_eq!(tree.child(m, "a"), None);
    let (b_id, vis) = tree.child(m, "b").expect("the declared edge");
    assert_eq!(vis, Vis::Pub);
    assert_eq!(tree.edge(b_id), Vis::Pub);
    assert_eq!(tree.display(b_id), "m/b/mod.rut"); // a declared, unmounted child: the bare law
    assert_eq!(tree.display(m), "m.rut"); // the first mount's record stood
}

#[test]
fn a_flat_tree_refuses_its_own_name() {
    let tree = ModuleTreeBuilder::new().build();
    assert_eq!(tree.head(ModuleId::ROOT, "pkg"), None);
    assert!(tree.walk(ModuleId::ROOT, &["a"]).is_err());
    assert!(tree.mounted().next().is_none());
}

#[test]
fn reexport_rows_are_the_tree_s_own() {
    let mut b = ModuleTreeBuilder::new().own_name("pkg");
    let imp = b.mount_row("imp", Vis::Self_, None);
    let grid = b.mount_row("imp/grid", Vis::Pub, None);
    let helper = b.mount_row("helper", Vis::Self_, None);
    let root = ModuleId::ROOT;
    b.set_reexports(
        root,
        [("span", vec!["imp", "span"]), ("G", vec!["imp", "G"])].into_iter(),
    );
    b.set_reexports(
        imp,
        [("span", vec!["grid", "span"]), ("G", vec!["grid", "G"])].into_iter(),
    );
    b.set_reexports(grid, [("G", vec!["imp", "G"])].into_iter()); // a loop
    b.set_reexports(helper, [("log", vec!["ink", "Logger"])].into_iter());
    let tree = b.build();
    // two hops: root → imp → grid, where `span` is declared
    assert_eq!(
        tree.reexport_edge(root, "span"),
        ReexportEdge::Declaring(grid)
    );
    // no row: a plain declaration of the asking module
    assert_eq!(
        tree.reexport_edge(root, "top"),
        ReexportEdge::Declaring(root)
    );
    // the row's head names another package
    assert_eq!(
        tree.reexport_edge(helper, "log"),
        ReexportEdge::Foreign("ink".into())
    );
    // the chain walked, start through the revisited module
    assert_eq!(
        tree.reexport_edge(root, "G"),
        ReexportEdge::Cycle(vec![root, imp, grid, imp])
    );
}

/// The own-package name is laid through the builder door and answers
/// the root module — only for a non-flat tree with a name.
#[test]
fn own_name_door_answers_the_root_module() {
    let mut b = ModuleTreeBuilder::new().own_name("gadgets");
    b.mount_row("layout", Vis::Pub, None);
    let grid = b.mount_row("layout/grid", Vis::Pub, None);
    let tree = b.build();
    assert_eq!(tree.head(grid, "gadgets"), Some(ModuleId::ROOT));

    let mut b = ModuleTreeBuilder::new();
    let layout = b.mount_row("layout", Vis::Pub, None);
    let tree = b.build();
    assert_eq!(tree.head(layout, "gadgets"), None);

    let flat_named = ModuleTreeBuilder::new().own_name("pkg").build();
    assert_eq!(flat_named.head(ModuleId::ROOT, "pkg"), None);
}
