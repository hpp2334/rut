//! The block law for `str`: a slice shares its parent's refcounted block
//! (a header-only cell), outlives the parent, and is copied out on the
//! first append to a shared block.

use rut_vm::testing;
use rut_vm::testing::cell_of;

#[test]
fn a_slice_charges_only_its_header() {
    let mut vm = testing::bare_vm();
    let heap = testing::vm_heap(&mut vm);
    let parent = heap.alloc_str("alpha".into()).unwrap();

    let before_slice = vm.heap_usage();
    let slice = testing::str_slice(testing::vm_heap(&mut vm), parent, 1, 4).unwrap();
    let slice_charge = vm.heap_usage() - before_slice;

    let before_fresh = vm.heap_usage();
    let fresh = testing::vm_heap(&mut vm).alloc_str("lph".into()).unwrap();
    let fresh_charge = vm.heap_usage() - before_fresh;

    assert!(
        slice_charge < fresh_charge,
        "a slice charges its header only ({slice_charge}) vs a fresh str ({fresh_charge})"
    );

    let heap = testing::vm_heap(&mut vm);
    heap.release(fresh);
    heap.release(slice);
    heap.release(parent);
}

#[test]
fn a_slice_outlives_its_parent_and_returns_the_heap_to_base() {
    let mut vm = testing::bare_vm();
    let base = vm.heap_usage();
    let parent = testing::vm_heap(&mut vm).alloc_str("alpha".into()).unwrap();
    let slice = testing::str_slice(testing::vm_heap(&mut vm), parent, 1, 4).unwrap();

    testing::vm_heap(&mut vm).release(parent);
    assert_eq!(cell_of(slice).as_str(), "lph");
    assert!(
        vm.heap_usage() > base,
        "the alive slice keeps the shared block charged"
    );

    testing::vm_heap(&mut vm).release(slice);
    assert_eq!(vm.heap_usage(), base);
}

#[test]
fn appending_to_a_shared_block_copies_out_first() {
    let mut vm = testing::bare_vm();
    let base = vm.heap_usage();
    let s = testing::vm_heap(&mut vm).alloc_str("abc".into()).unwrap();
    let slice = testing::str_slice(testing::vm_heap(&mut vm), s, 0, 2).unwrap();

    testing::vm_heap(&mut vm).reserve_append(s, 4).unwrap();
    testing::vm_heap(&mut vm).append_bytes(s, b"defg").unwrap();
    assert_eq!(cell_of(s).as_str(), "abcdefg");
    assert_eq!(cell_of(slice).as_str(), "ab");

    let heap = testing::vm_heap(&mut vm);
    heap.release(s);
    heap.release(slice);
    assert_eq!(vm.heap_usage(), base);
}

#[test]
fn sole_owner_offset_window_reowns_and_charges_before_writing() {
    // "abcdefgh" is 8 bytes in a 16-byte block; the slice `6..8` is a
    // sole-owner window at off 6. Appending 10 bytes gives need 12:
    // `need <= cap` (the old check) passes, but `off + need = 18 > cap 16`
    // must reown before writing.
    let mut vm = testing::bare_vm();
    let base = vm.heap_usage();
    let parent = testing::vm_heap(&mut vm)
        .alloc_str("abcdefgh".into())
        .unwrap();
    let w = testing::str_slice(testing::vm_heap(&mut vm), parent, 6, 8).unwrap();
    testing::vm_heap(&mut vm).release(parent);

    // A fresh 16-byte block would exceed the limit: the gate must charge
    // before it writes and leave the window untouched.
    let used = vm.heap_usage();
    testing::vm_heap_limit(&mut vm, Some(used + 15));
    let err = testing::vm_heap(&mut vm).reserve_append(w, 10).unwrap_err();
    assert_eq!(err.kind, rut_vm::TrapKind::OutOfMemory);
    assert_eq!(cell_of(w).as_str(), "gh");
    testing::vm_heap_limit(&mut vm, None);

    testing::vm_heap(&mut vm).reserve_append(w, 10).unwrap();
    testing::vm_heap(&mut vm)
        .append_bytes(w, b"0123456789")
        .unwrap();
    assert_eq!(cell_of(w).as_str(), "gh0123456789");

    testing::vm_heap(&mut vm).release(w);
    assert_eq!(vm.heap_usage(), base);
}

#[test]
fn generous_window_with_room_appends_in_place() {
    // off 2 + need 8 <= cap 16: a sole-owner window with room appends
    // within the block without reowning.
    let mut vm = testing::bare_vm();
    let base = vm.heap_usage();
    let parent = testing::vm_heap(&mut vm)
        .alloc_str("abcdefghij".into())
        .unwrap();
    let w = testing::str_slice(testing::vm_heap(&mut vm), parent, 2, 6).unwrap();
    testing::vm_heap(&mut vm).release(parent);

    testing::vm_heap(&mut vm).reserve_append(w, 4).unwrap();
    testing::vm_heap(&mut vm).append_bytes(w, b"WXYZ").unwrap();
    assert_eq!(cell_of(w).as_str(), "cdefWXYZ");

    testing::vm_heap(&mut vm).release(w);
    assert_eq!(vm.heap_usage(), base);
}
