//! The host view's behaviour: the finalize order, deterministic drop,
//! the handle's rc, the checked decode, the borrow guard, and the rut
//! entry's held-cell release.
use rut_vm::heap::{Heap, HostPayload};
use rut_vm::testing::{bare_vm, opaque_live_of, vm_heap};
use rut_vm::Opaque;
use std::cell::Cell;
use std::rc::Rc;

struct Counted {
    fin: Rc<Cell<bool>>,
    dropped: Rc<Cell<bool>>,
}
impl HostPayload for Counted {
    fn finalize(&mut self, _heap: &Heap) {
        self.fin.set(true);
    }
}
impl Drop for Counted {
    fn drop(&mut self) {
        // the ORDER law: finalize ran first
        assert!(
            self.fin.get(),
            "finalize must run before the Box's own Drop"
        );
        self.dropped.set(true);
    }
}

#[test]
fn finalize_runs_before_the_box_drop_at_rc0() {
    let mut vm = bare_vm();
    let fin = Rc::new(Cell::new(false));
    let dropped = Rc::new(Cell::new(false));
    let b = Opaque::alloc_hosted(
        &mut vm,
        Counted {
            fin: fin.clone(),
            dropped: dropped.clone(),
        },
    )
    .expect("alloc_hosted");
    assert!(
        !fin.get() && !dropped.get(),
        "nothing runs while the box lives"
    );
    drop(b);
    assert!(fin.get(), "the finalize hook ran at entry death");
    assert!(dropped.get(), "the payload's Drop ran with it");
    assert_eq!(opaque_live_of(&vm), 0, "the entry is gone");
}

#[test]
fn plain_alloc_still_drops_deterministically_without_a_hook() {
    let mut vm = bare_vm();
    let dropped = Rc::new(Cell::new(false));
    struct NoHook(Rc<Cell<bool>>);
    impl Drop for NoHook {
        fn drop(&mut self) {
            self.0.set(true);
        }
    }
    let d = dropped.clone();
    let b = Opaque::alloc(&mut vm, NoHook(d)).expect("alloc");
    drop(b);
    assert!(
        dropped.get(),
        "plain alloc: the Box's own Drop is the destructor"
    );
    assert_eq!(opaque_live_of(&vm), 0);
}

#[test]
fn the_view_holds_an_rc_and_clones_share_the_entry() {
    let mut vm = bare_vm();
    let b = Opaque::alloc(&mut vm, vec![1u8, 2, 3]).expect("alloc");
    let c = b.clone();
    assert_eq!(b.handle(), c.handle(), "identity: the same entry");
    drop(b);
    assert_eq!(opaque_live_of(&vm), 1, "c still pins the entry");
    drop(c);
    assert_eq!(opaque_live_of(&vm), 0, "rc-0 frees the entry");
}

#[test]
fn from_handle_laws_naming_both_sides_and_the_rut_recovery() {
    let mut vm = bare_vm();
    let host = Opaque::alloc(&mut vm, 7i64).expect("alloc");
    // a wrong T: the checked error naming what it holds and what was asked
    let err = Opaque::<u64>::from_handle(host.handle())
        .err()
        .expect("wrong T rejected");
    assert!(
        err.msg.contains("i64") && err.msg.contains("u64"),
        "{}",
        err.msg
    );
    // a rut-value entry answering a Host decode: the recovery text
    let s = vm_heap(&mut vm).alloc_str("k".into()).unwrap();
    let rut = vm_heap(&mut vm)
        .alloc_opaque(s, rut_ir::types::TY_STR)
        .unwrap();
    let h = vm_heap(&mut vm).opaque_handle_take(unsafe { rut.r });
    let err = Opaque::<u64>::from_handle(&h)
        .err()
        .expect("rut box rejected");
    assert!(
        err.msg.contains("rut value") && err.msg.contains("downcast"),
        "{}",
        err.msg
    );
}

#[test]
fn the_borrow_guard_lives_on_the_entry() {
    let mut vm = bare_vm();
    let b = Opaque::alloc(&mut vm, 41i64).expect("alloc");
    b.with_mut(&mut vm, |vm, v| {
        *v += 1;
        // nested shared borrow: excluded while &mut is out
        assert!(b.with(|_| {}).is_err(), "shared under mut must trap");
        let again = b.with_mut(vm, |_, _| {});
        assert!(again
            .unwrap_err()
            .msg
            .contains("borrowed by an outer host call"));
    })
    .expect("the exclusive borrow runs");
    assert_eq!(b.with(|v| *v).unwrap(), 42, "the mutation stands");
    b.with(|_| {})
        .expect("the guard clears when the closure returns");
}

#[test]
fn rut_entry_death_releases_the_held_cell() {
    let mut vm = bare_vm();
    let base = vm.heap_usage();
    // mint a str cell + a rut box over it — the entry holds the cell
    let s = vm_heap(&mut vm).alloc_str("hello".into()).unwrap();
    let boxed = vm_heap(&mut vm)
        .alloc_opaque(s, rut_ir::types::TY_STR)
        .unwrap();
    let h = vm_heap(&mut vm).opaque_handle_take(unsafe { boxed.r });
    let minted = vm.heap_usage() - base;
    assert_eq!(opaque_live_of(&vm), 1);
    drop(h);
    assert_eq!(opaque_live_of(&vm), 0, "the entry died");
    assert_eq!(
        vm.heap_usage(),
        base,
        "the held str cell released with the entry (the record-field pattern)"
    );
    assert!(minted > 0);
}
