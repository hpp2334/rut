//! The builder's public-API pin: `ModuleTreeBuilder` is the only
//! constructor of the frozen `ModuleTree`; `add_row` keys a module by
//! its record (`key_of`), the re-export rows and namespace rows ride
//! `set_reexports`, and the three-tier `vis_crosses` answers the
//! visibility law.

use rut_ast::Vis;
use rut_compiler::{ModuleEdges, ModuleId, ModuleTreeBuilder, ReexportEdge, ReexportTarget};

#[test]
fn key_of_is_the_one_record_to_key_law() {
    // THE record → key law: strip `.rut`, then a trailing `/index`;
    // `index.rut` → ""
    assert_eq!(ModuleEdges::key_of("index.rut"), "");
    assert_eq!(ModuleEdges::key_of("a/b.rut"), "a/b");
    assert_eq!(ModuleEdges::key_of("a/b/index.rut"), "a/b");
}

#[test]
fn added_rows_answer_by_key() {
    let mut b = ModuleTreeBuilder::new();
    let root = b.add_row("index.rut");
    let layout = b.add_row("layout.rut");
    let grid = b.add_row("layout/grid.rut");
    let tree = b.build();
    assert_eq!(root, ModuleId::ROOT, "the root record is the root row");
    assert_eq!(tree.key(root), "");
    assert_eq!(tree.key(layout), "layout");
    assert_eq!(tree.key(grid), "layout/grid");
    assert_eq!(tree.record(layout), "layout.rut");
    assert_eq!(tree.record(grid), "layout/grid.rut");
    assert_eq!(tree.segments(grid), vec!["layout", "grid"]);
    assert_eq!(tree.segments(root), Vec::<&str>::new());

    // the barrel record keys like its directory: `layout/index.rut`
    // and `layout.rut` are the SAME module — one key, one row, and
    // the first record stood
    let mut b = ModuleTreeBuilder::new();
    let a1 = b.add_row("layout.rut");
    let a2 = b.add_row("layout/index.rut");
    assert_eq!(a1, a2, "one key, one row");
    let tree = b.build();
    assert_eq!(tree.record(a1), "layout.rut", "first row wins");
}

#[test]
fn vis_crosses_is_the_three_tier_table() {
    let mut b = ModuleTreeBuilder::new();
    let helper = b.add_row("helper.rut");
    let grid = b.add_row("layout/grid.rut");
    let other = b.add_row("layout/other.rut");
    let tree = b.build();
    // Self_ = the declaring file only
    assert!(tree.vis_crosses(grid, grid, Vis::Self_));
    assert!(!tree.vis_crosses(other, grid, Vis::Self_));
    assert!(!tree.vis_crosses(ModuleId::ROOT, grid, Vis::Self_));
    // Pkg = every file of the package — FLAT, no ancestor walk
    assert!(tree.vis_crosses(helper, grid, Vis::Pkg));
    assert!(tree.vis_crosses(ModuleId::ROOT, grid, Vis::Pkg));
    // Pub crosses packages
    assert!(tree.vis_crosses(helper, grid, Vis::Pub));
}

#[test]
fn reexport_rows_are_the_tree_s_own() {
    let mut b = ModuleTreeBuilder::new();
    let root = b.add_row("index.rut");
    let imp = b.add_row("imp.rut");
    let grid = b.add_row("imp/grid.rut");
    let helper = b.add_row("helper.rut");
    let net = b.add_row("net.rut");
    b.set_reexports(
        root,
        [
            (
                "span",
                Vis::Pub,
                ReexportTarget::Own(vec!["imp".into(), "grid".into()], "span".into()),
            ),
            (
                "G",
                Vis::Pub,
                ReexportTarget::Own(vec!["imp".into(), "grid".into()], "G".into()),
            ),
            (
                "net",
                Vis::Pub,
                ReexportTarget::Namespace(vec!["net".into()]),
            ),
        ]
        .into_iter(),
    );
    b.set_reexports(
        imp,
        [(
            "span",
            Vis::Pub,
            ReexportTarget::Own(vec!["imp".into(), "grid".into()], "span".into()),
        )]
        .into_iter(),
    );
    b.set_reexports(
        grid,
        [(
            "G",
            Vis::Pub,
            ReexportTarget::Own(vec!["imp".into(), "grid".into()], "G".into()),
        )]
        .into_iter(),
    ); // a loop
    b.set_reexports(
        helper,
        [(
            "log",
            Vis::Pub,
            ReexportTarget::Foreign("ink".into(), "Logger".into()),
        )]
        .into_iter(),
    );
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
        ReexportEdge::Cycle(vec![root, grid, grid])
    );
    // the namespace row answers the namespace_child door
    let (ns, vis) = tree
        .namespace_child(root, "net")
        .expect("the namespace row");
    assert_eq!(vis, Vis::Pub);
    assert_eq!(ns, net, "the namespace row lands on its module");
    assert_eq!(tree.key(ns), "net");
    // and an unknown name is no namespace
    assert!(tree.namespace_child(root, "nope").is_none());
}
