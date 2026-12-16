//! The block law for arrays: a slice shares its parent's refcounted block
//! (a header-only cell), outlives the parent, owns the reference elements
//! of its own window, and copies its window out on the first reserve.

use rut_ir::types::{TypeTable, TY_I32, TY_STR};
use rut_vm::testing;
use rut_vm::testing::cell_of;
use rut_vm::{Slot, TrapKind};

fn ints(items: &[Slot]) -> Vec<i64> {
    items.iter().map(|s| unsafe { s.i }).collect()
}

#[test]
fn a_slice_charges_strictly_less_than_a_fresh_three_element_array() {
    let mut vm = testing::bare_vm();
    let table = TypeTable::boot();
    let base = vm.heap_usage();
    let parent = testing::vm_heap(&mut vm)
        .alloc_array(
            TY_I32,
            vec![Slot::int(1), Slot::int(2), Slot::int(3)],
            &table,
        )
        .unwrap();

    let before_slice = vm.heap_usage();
    let slice = testing::arr_slice(testing::vm_heap(&mut vm), parent, 0, 2).unwrap();
    let slice_charge = vm.heap_usage() - before_slice;

    let before_fresh = vm.heap_usage();
    let fresh = testing::vm_heap(&mut vm)
        .alloc_array(
            TY_I32,
            vec![Slot::int(1), Slot::int(2), Slot::int(3)],
            &table,
        )
        .unwrap();
    let fresh_charge = vm.heap_usage() - before_fresh;

    assert!(
        slice_charge < fresh_charge,
        "a slice charges its header only ({slice_charge}) vs a fresh array ({fresh_charge})"
    );

    let heap = testing::vm_heap(&mut vm);
    heap.release(fresh);
    heap.release(slice);
    heap.release(parent);
    assert_eq!(vm.heap_usage(), base);
}

#[test]
fn a_slice_outlives_its_parent_and_returns_the_heap_to_base() {
    let mut vm = testing::bare_vm();
    let table = TypeTable::boot();
    let base = vm.heap_usage();
    let parent = testing::vm_heap(&mut vm)
        .alloc_array(
            TY_I32,
            vec![Slot::int(1), Slot::int(2), Slot::int(3), Slot::int(4)],
            &table,
        )
        .unwrap();
    let slice = testing::arr_slice(testing::vm_heap(&mut vm), parent, 1, 3).unwrap();

    testing::vm_heap(&mut vm).release(parent);
    let items = cell_of(slice).seq_items_copy();
    assert_eq!(ints(&items), vec![2, 3]);
    assert!(
        vm.heap_usage() > base,
        "the alive slice keeps the shared block charged"
    );

    testing::vm_heap(&mut vm).release(slice);
    assert_eq!(vm.heap_usage(), base);
}

#[test]
fn a_ref_element_slice_outlives_its_parent_and_creators() {
    let mut vm = testing::bare_vm();
    let table = TypeTable::boot();
    let base = vm.heap_usage();
    let s1 = testing::vm_heap(&mut vm).alloc_str("alpha".into()).unwrap();
    let s2 = testing::vm_heap(&mut vm).alloc_str("beta".into()).unwrap();
    let heap = testing::vm_heap(&mut vm);
    heap.retain(s1);
    heap.retain(s2);
    let parent = heap.alloc_array(TY_STR, vec![s1, s2], &table).unwrap();
    heap.release(s1);
    heap.release(s2);

    let slice = testing::arr_slice(testing::vm_heap(&mut vm), parent, 0, 2).unwrap();
    testing::vm_heap(&mut vm).release(parent);
    let items = cell_of(slice).seq_items_copy();
    let texts: Vec<String> = items
        .iter()
        .map(|s| cell_of(*s).as_str().to_string())
        .collect();
    assert_eq!(texts, vec!["alpha", "beta"]);
    assert!(
        vm.heap_usage() > base,
        "the alive slice keeps its window elements and shared block charged"
    );

    testing::vm_heap(&mut vm).release(slice);
    assert_eq!(vm.heap_usage(), base);
}

#[test]
fn a_header_oom_consumes_items_once_and_frees_the_block() {
    let mut vm = testing::bare_vm();
    let table = TypeTable::boot();
    let base = vm.heap_usage();
    let s1 = testing::vm_heap(&mut vm).alloc_str("alpha".into()).unwrap();
    let s2 = testing::vm_heap(&mut vm).alloc_str("beta".into()).unwrap();
    {
        let heap = testing::vm_heap(&mut vm);
        heap.retain(s1);
        heap.retain(s2);
    }
    let used = vm.heap_usage();
    // two slots = 16 bytes of block charge: let it succeed, then fail the
    // 24-byte header charge that follows
    testing::vm_heap_limit(&mut vm, Some(used + 17));
    let err = testing::vm_heap(&mut vm)
        .alloc_array(TY_STR, vec![s1, s2], &table)
        .unwrap_err();
    assert_eq!(err.kind, TrapKind::OutOfMemory);
    assert_eq!(
        vm.heap_usage(),
        used,
        "the failed header charge frees the block and refunds its charge"
    );
    // the call consumed each incoming reference exactly once: only the
    // creator references remain, so releasing them returns to base
    testing::vm_heap_limit(&mut vm, None);
    testing::vm_heap(&mut vm).release(s1);
    testing::vm_heap(&mut vm).release(s2);
    assert_eq!(vm.heap_usage(), base);
}

#[test]
fn a_block_oom_also_consumes_items_once() {
    let mut vm = testing::bare_vm();
    let table = TypeTable::boot();
    let base = vm.heap_usage();
    let s1 = testing::vm_heap(&mut vm).alloc_str("alpha".into()).unwrap();
    let s2 = testing::vm_heap(&mut vm).alloc_str("beta".into()).unwrap();
    {
        let heap = testing::vm_heap(&mut vm);
        heap.retain(s1);
        heap.retain(s2);
    }
    let used = vm.heap_usage();
    // no room for the block charge at all
    testing::vm_heap_limit(&mut vm, Some(used));
    let err = testing::vm_heap(&mut vm)
        .alloc_array(TY_STR, vec![s1, s2], &table)
        .unwrap_err();
    assert_eq!(err.kind, TrapKind::OutOfMemory);
    assert_eq!(
        vm.heap_usage(),
        used,
        "a failed block charge allocates nothing"
    );
    testing::vm_heap_limit(&mut vm, None);
    testing::vm_heap(&mut vm).release(s1);
    testing::vm_heap(&mut vm).release(s2);
    assert_eq!(vm.heap_usage(), base);
}

#[test]
fn a_failed_reserve_leaves_the_slice_untouched() {
    let mut vm = testing::bare_vm();
    let table = TypeTable::boot();
    let base = vm.heap_usage();
    let parent = testing::vm_heap(&mut vm)
        .alloc_array(
            TY_I32,
            vec![Slot::int(1), Slot::int(2), Slot::int(3), Slot::int(4)],
            &table,
        )
        .unwrap();
    let w = testing::arr_slice(testing::vm_heap(&mut vm), parent, 1, 3).unwrap();
    testing::vm_heap(&mut vm).release(parent);

    let used = vm.heap_usage();
    testing::vm_heap_limit(&mut vm, Some(used + 8));
    let err = testing::vm_heap(&mut vm).array_reserve(w, 100).unwrap_err();
    assert_eq!(err.kind, TrapKind::OutOfMemory);
    let items = cell_of(w).seq_items_copy();
    assert_eq!(ints(&items), vec![2, 3]);

    testing::vm_heap_limit(&mut vm, None);
    testing::vm_heap(&mut vm).array_reserve(w, 100).unwrap();
    let items = cell_of(w).seq_items_copy();
    assert_eq!(ints(&items), vec![2, 3]);

    testing::vm_heap(&mut vm).release(w);
    assert_eq!(vm.heap_usage(), base);
}
