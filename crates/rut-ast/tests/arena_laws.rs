//! The arena laws — the slot map's append/hole/iter/downcast pins.
//! Moved from the in-crate block; arena construction and mutation ride
//! the test facade's wrappers (the doors are `pub(crate)` methods on
//! the root-reachable `Arena`).

use rut_ast::testing;
use rut_ast::{AnyHandle, Arena, ModuleNode, NodeKindId, UseNode};

#[test]
fn arena_alloc_appends_and_reads() {
    let mut a: Arena<&'static str> = testing::arena_empty();
    let i0 = testing::arena_insert(&mut a, "zero");
    let i1 = testing::arena_insert(&mut a, "one");
    assert_eq!((i0.index(), i1.index()), (0, 1));
    assert_eq!(testing::arena_get(&a, i0), Some(&"zero"));
    assert_eq!(testing::arena_get(&a, i1), Some(&"one"));
    assert_eq!(testing::arena_get(&a, testing::handle_new::<&str>(2)), None);
    assert_eq!(a.len(), 2);
}

#[test]
fn removal_punches_a_hole_and_alloc_fills_it_first() {
    let mut a: Arena<u32> = testing::arena_empty();
    let i0 = testing::arena_insert(&mut a, 10);
    let i1 = testing::arena_insert(&mut a, 11);
    let i2 = testing::arena_insert(&mut a, 12);
    assert_eq!(testing::arena_remove(&mut a, i1), Some(11));
    assert_eq!(testing::arena_get(&a, i1), None, "the slot is a dead hole");
    assert_eq!(a.len(), 2, "holes are not live");
    assert_eq!(
        testing::arena_remove(&mut a, i1),
        None,
        "double removal finds no node"
    );
    // the oldest hole fills first — the index (and so the handle)
    // of the survivor is unchanged
    let reused = testing::arena_insert(&mut a, 111);
    assert_eq!(reused, i1);
    assert_eq!(testing::arena_get(&a, i0), Some(&10));
    assert_eq!(testing::arena_get(&a, i1), Some(&111));
    assert_eq!(testing::arena_get(&a, i2), Some(&12));
    assert_eq!(a.len(), 3);
    // holes exhausted: back to appending fresh slots
    let fresh = testing::arena_insert(&mut a, 13);
    assert_eq!(fresh.index(), i2.index() + 1);
}

#[test]
fn iter_and_into_iter_skip_holes() {
    let mut a: Arena<u32> = testing::arena_empty();
    testing::arena_insert(&mut a, 0);
    let hole = testing::arena_insert(&mut a, 1);
    testing::arena_insert(&mut a, 2);
    testing::arena_remove(&mut a, hole);
    let live: Vec<u32> = a.iter().copied().collect();
    assert_eq!(live, vec![0, 2]);
    let owned: Vec<u32> = a.into_iter().collect();
    assert_eq!(owned, vec![0, 2]);
}

#[test]
fn ast_is_send_sync() {
    // the index is plain data — the capsule stays Send + Sync
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<rut_ast::Ast>();
    assert_send_sync::<AnyHandle>();
}

#[test]
fn any_handle_downcasts_by_kind_first() {
    // two real kinds, same slot index — the kind is the only
    // difference the address carries
    let hi = testing::handle_new::<ModuleNode>(3);
    let ho = testing::handle_new::<UseNode>(3);
    let ai = hi.any();
    let ao = ho.any();
    assert_eq!(ai.downcast::<ModuleNode>(), Some(hi),);
    assert_eq!(ai.downcast::<UseNode>(), None, "never the wrong arena");
    assert!(ai.is::<ModuleNode>());
    assert!(!ai.is::<UseNode>());
    assert_ne!(ai, ao, "same idx, different kind — different addresses");
    assert_eq!(AnyHandle::from(hi), ai);
    // the kind IS the closed enum — a bogus kind is unrepresentable
    // (the compiler refuses it; there is no "unknown" to fall into)
    assert_eq!(ai.kind, NodeKindId::Module);
    assert_eq!(ao.kind, NodeKindId::Use);
    assert_eq!(ai.kind_name(), "Module");
    assert_eq!(ao.kind_name(), "Use");
}
