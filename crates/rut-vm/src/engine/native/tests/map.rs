//! The map natives' unit tests.

use super::*;
use crate::heap::map::{hash_bytes, hash_payload};
use crate::heap::{cell_of, CellData};
use rut_ir::program::{FuncCode, Program};
use rut_ir::types::{FieldInfo, FieldVis, RutType, TypeTable, TY_BOOL, TY_I32, TY_NIL, TY_STR};
use rut_ir::{sym, IdentId};

/// A VM over a hand-built type table: one dummy func whose register
/// types feed `store_result`'s ref test, and `reg_ty`-typed slots.
fn vm_with(types: TypeTable, reg_ty: &[TypeId]) -> Vm {
    let f = FuncCode {
        name: IdentId(0),
        params: Vec::new(),
        ret: TY_NIL,
        n_captures: 0,
        regs: reg_ty.to_vec(),
        argv: Vec::new(),
        labels: Vec::new(),
        code: Vec::new(),
        spans: Vec::new(),
        pos: Vec::new(),
        host_id: None,
    };
    let prog = Program {
        types,
        funcs: vec![f],
        ..Program::default()
    };
    let mut vm = crate::testing::boot(prog, crate::interp::HostRegistry::new());
    vm.cursor.cur.regs = vec![Slot::null(); reg_ty.len()];
    vm
}

fn map_ty(types: &mut TypeTable, k: TypeId, v: TypeId) -> TypeId {
    types.intern_own(RutType {
        name: sym::MAP,
        kind: TyKind::Map { key: k, val: v },
    })
}

fn opt_ty(types: &mut TypeTable, v: TypeId) -> TypeId {
    types.intern_own(RutType {
        name: sym::OPT_STR,
        kind: TyKind::Opt { elem: v },
    })
}

fn tuple_ty(types: &mut TypeTable, k: TypeId, v: TypeId) -> TypeId {
    types.intern_own(RutType {
        name: sym::MAP,
        kind: TyKind::Struct {
            fields: vec![
                FieldInfo {
                    name: IdentId(0),
                    ty: k,
                    vis: FieldVis::Pub,
                    is_const: false,
                },
                FieldInfo {
                    name: IdentId(1),
                    ty: v,
                    vis: FieldVis::Pub,
                    is_const: false,
                },
            ],
        },
    })
}

/// `map::new` into `dst`, with `cap`/`ty` spelled in r14/r15.
fn new_map(vm: &mut Vm, ty: TypeId, dst: Reg) {
    vm.cursor.cur.regs[14] = Slot::int(0);
    vm.cursor.cur.regs[15] = Slot::int(ty.as_bits() as i64);
    vm.nat_table_new(&[14, 15], Some(dst)).unwrap();
}

/// `MakeOpt`'s box: a fresh one-field record over `payload`. The
/// payload's reference moves into the box (the caller passes a mint).
fn make_box(vm: &Vm, opt_ty: TypeId, payload: Slot) -> Slot {
    let c = vm.heap.alloc_record_zeroed(opt_ty, 1).unwrap();
    if let CellData::Record { fields } = &cell_of(c).data {
        fields.borrow_mut().set(0, payload);
    }
    c
}

fn record_field(s: Slot, i: usize) -> Slot {
    match &cell_of(s).data {
        CellData::Record { fields } => fields.borrow().get(i).unwrap_or(Slot::null()),
        _ => Slot::null(),
    }
}

#[test]
fn hash_pins_match_the_ported_constants() {
    // The checksum law, pinned bit-for-bit (the retired nmap/src
    // mapset literals): a one-word drift breaks the bench gate.
    assert_eq!(hash_payload(&KeyVal::Bits(0)), 12638153115695167455);
    assert_eq!(hash_payload(&KeyVal::Bits(1)), 12638152016183539244);
    assert_eq!(hash_payload(&KeyVal::Bits(11)), 12638163011299821354);
    assert_eq!(hash_payload(&KeyVal::Bits(255)), 12638352127299873646);
    assert_eq!(hash_payload(&KeyVal::Bits(u64::MAX)), 5808589858502755950);
    assert_eq!(
        hash_payload(&KeyVal::Str("alpha".into())),
        9999721509958787115
    );
    assert_eq!(
        hash_payload(&KeyVal::Str("beta".into())),
        8513880941419438247
    );
    assert_eq!(
        hash_payload(&KeyVal::Bytes(vec![1, 2, 3])),
        15035938162879559083
    );
    assert_eq!(hash_bytes(b"alpha"), 9999721509958787115);
}

#[test]
fn mix64_and_fnv_parity() {
    // the integer lane IS the mix64 spelling (offset ^ bits) * prime
    fn mix64(bits: u64) -> u64 {
        (14695981039346656037u64 ^ bits).wrapping_mul(1099511628211u64)
    }
    for bits in [0u64, 1, 255, u64::MAX] {
        assert_eq!(hash_payload(&KeyVal::Bits(bits)), mix64(bits));
    }
    // FNV-1a 64 over the octets = the str/bytes payload word
    assert_eq!(hash_bytes(b"rut"), hash_payload(&KeyVal::Str("rut".into())));
    assert_eq!(
        hash_bytes(&[0, 255, 7]),
        hash_payload(&KeyVal::Bytes(vec![0, 255, 7]))
    );
    assert_eq!(
        hash_payload(&KeyVal::Bits(0)),
        hash_payload(&KeyVal::Bits(0))
    );
    assert_ne!(
        hash_payload(&KeyVal::Bits(0)),
        hash_payload(&KeyVal::Bits(1))
    );
}

#[test]
fn put_get_replace_remove_len() {
    let vm = vm_with(TypeTable::boot(), &[]);
    let heap = &vm.heap;
    let mut t = MapTable::new(KeyKind::Unset, 0);
    assert!(t.put(heap, KeyRef::Bits(7), None).unwrap(), "fresh");
    assert!(!t.put(heap, KeyRef::Bits(7), None).unwrap(), "replace");
    assert_eq!(t.len(), 1);
    assert!(t.has(KeyRef::Bits(7)).unwrap());
    assert!(!t.has(KeyRef::Bits(8)).unwrap());
    assert!(t.get(KeyRef::Bits(7)).unwrap().is_none());

    // a valued insert stores the box; get answers it
    let payload = vm.heap.alloc_str("v".into()).unwrap();
    let box_slot = make_box(&vm, rut_ir::types::TY_OPT_STR, payload);
    assert!(!t.put(heap, KeyRef::Bits(7), Some(box_slot)).unwrap());
    assert!(Slot::same_ref(
        t.get(KeyRef::Bits(7)).unwrap().unwrap(),
        box_slot
    ));
    // remove frees the stored box (the register still holds its own)
    assert!(t.remove(heap, KeyRef::Bits(7)).unwrap());
    assert!(!t.remove(heap, KeyRef::Bits(7)).unwrap());
    assert_eq!(t.len(), 0);
    assert!(t.get(KeyRef::Bits(7)).unwrap().is_none());
    vm.heap.release(box_slot);
}

#[test]
fn growth_keeps_birth_handles_and_order() {
    let vm = vm_with(TypeTable::boot(), &[]);
    let heap = &vm.heap;
    let mut t = MapTable::new(KeyKind::Bits, 0);
    for k in 0u64..200 {
        assert!(t.put(heap, KeyRef::Bits(k), None).unwrap(), "fresh {k}");
    }
    assert_eq!(t.len(), 200);
    for k in 0u64..200 {
        assert!(t.has(KeyRef::Bits(k)).unwrap(), "key {k} survives growth");
    }
    let snap = t.iter_snapshot();
    assert_eq!(snap.len(), 200);
    for (i, (k, _)) in snap.iter().enumerate() {
        assert_eq!(*k, KeyVal::Bits(i as u64), "birth order, entry {i}");
    }
    // remove-then-reinsert moves the key to the end (never recycled)
    assert!(t.remove(heap, KeyRef::Bits(3)).unwrap());
    assert!(t.put(heap, KeyRef::Bits(3), None).unwrap());
    let snap = t.iter_snapshot();
    assert_eq!(snap.last().unwrap().0, KeyVal::Bits(3));
}

#[test]
fn mix_kind_is_trapped() {
    let vm = vm_with(TypeTable::boot(), &[]);
    let mut t = MapTable::new(KeyKind::Bits, 0);
    t.put(&vm.heap, KeyRef::Bits(1), None).unwrap();
    let err = t.put(&vm.heap, KeyRef::Str("a"), None).unwrap_err();
    assert_eq!(err.kind, TrapKind::Invalid);
    assert!(err.msg.contains("mixed key kinds"));
}

#[test]
fn view_keys_equal_owned_keys_by_content() {
    // the native's borrowed probe over a `str` view reads through to
    // the backing octets — the same key as the owned `str`
    let vm = vm_with(TypeTable::boot(), &[]);
    let parent = vm.heap.alloc_str("alpha".into()).unwrap();
    let view = vm.heap.alloc_str_view(parent, 1, 3, true).unwrap();
    let owned = vm.heap.alloc_str("lph".into()).unwrap();
    let from_view = key_ref(TY_STR, view).unwrap();
    let from_owned = key_ref(TY_STR, owned).unwrap();
    assert_eq!(from_view.hash(), from_owned.hash());
    assert!(from_view.eq_val(&KeyVal::Str("lph".into())));

    let mut t = MapTable::new(KeyKind::Unset, 0);
    t.put(&vm.heap, from_owned, None).unwrap();
    assert!(t.has(from_view).unwrap(), "the view finds the owned key");
    assert!(t.remove(&vm.heap, from_view).unwrap());
    assert_eq!(t.len(), 0);
    for s in [view, parent, owned] {
        vm.heap.release(s);
    }
}

#[test]
fn unit_map_stores_no_values() {
    let mut types = TypeTable::new_module(1);
    let m = map_ty(&mut types, TY_STR, TY_NIL);
    let opt = opt_ty(&mut types, TY_NIL);
    let tup = tuple_ty(&mut types, TY_STR, TY_NIL);
    // r0 map, r1 key, r2 dst (?nil), r3 bool, r12 entries dst,
    // r14/r15 the new argv
    let mut vm = vm_with(
        types,
        &[
            m, TY_STR, opt, TY_BOOL, m, m, m, m, m, m, m, m, m, tup, TY_I32, TY_I32,
        ],
    );
    new_map(&mut vm, m, 0);
    let key = vm.heap.alloc_str("a".into()).unwrap();
    vm.cursor.cur.regs[1] = key;
    vm.nat_table_put(Some(0), &[1], Some(3)).unwrap();
    assert!(vm.cursor.cur.regs[3].as_bool(), "fresh");
    assert!(vm.nat_table_has(Some(0), &[1], Some(3)).is_ok());
    assert!(vm.cursor.cur.regs[3].as_bool());
    // the get is a miss-by-value: a unit map has no value cell
    vm.nat_table_get(Some(0), &[1], Some(2)).unwrap();
    assert!(
        unsafe { vm.cursor.cur.regs[2].r }.is_null(),
        "unit get is null"
    );
    // the pair walk yields a nil value
    vm.cursor.cur.regs[13] = Slot::int(tup.as_bits() as i64);
    vm.cursor.cur.regs[12] = Slot::null();
    vm.nat_table_entries(Some(0), &[13], Some(12)).unwrap();
    let arr = vm.cursor.cur.regs[12];
    let items = cell_of(arr).seq_items_copy().unwrap();
    assert_eq!(items.len(), 1);
    assert!(unsafe { record_field(items[0], 1).r }.is_null());
    assert_eq!(cell_of(record_field(items[0], 0)).as_bytes(), b"a");
    vm.heap.release(key);
    vm.cursor.cur.regs[1] = Slot::null();
}

#[test]
fn gets_are_rc_neutral_and_replace_remove_death_release() {
    let mut types = TypeTable::new_module(1);
    let m = map_ty(&mut types, TY_STR, TY_STR);
    let opt = opt_ty(&mut types, TY_STR);
    // r0 map, r1 key, r2 box, r3 bool, r4 payload str
    let mut vm = vm_with(
        types,
        &[
            m, TY_STR, opt, TY_BOOL, TY_STR, TY_I32, TY_I32, TY_I32, TY_I32, TY_I32, TY_I32,
            TY_I32, TY_I32, TY_I32, TY_I32, TY_I32,
        ],
    );
    let base = vm.heap.used_bytes();
    new_map(&mut vm, m, 0);
    let map_base = vm.heap.used_bytes();

    let key = vm.heap.alloc_str("k".into()).unwrap();
    vm.cursor.cur.regs[1] = key;
    let payload = vm.heap.alloc_str("v".into()).unwrap();
    vm.cursor.cur.regs[4] = payload;
    vm.op_make_opt(2, 4, opt).unwrap();
    // the box aliases the payload: release the payload register's ref
    vm.heap.release(vm.cursor.cur.regs[4]);
    vm.cursor.cur.regs[4] = Slot::null();
    vm.nat_table_put(Some(0), &[1, 2], Some(3)).unwrap();

    // 1000 gets: retain + release of the same box — rc neutral
    let steady = vm.heap.used_bytes();
    for _ in 0..1000 {
        vm.nat_table_get(Some(0), &[1], Some(2)).unwrap();
    }
    assert_eq!(vm.heap.used_bytes(), steady, "gets are rc-neutral");

    // a replace releases the displaced box (the payload string dies)
    let payload2 = vm.heap.alloc_str("w".into()).unwrap();
    vm.cursor.cur.regs[4] = payload2;
    vm.op_make_opt(2, 4, opt).unwrap();
    vm.heap.release(vm.cursor.cur.regs[4]);
    vm.cursor.cur.regs[4] = Slot::null();
    vm.nat_table_put(Some(0), &[1, 2], Some(3)).unwrap();
    // removing releases the second box; the register ref keeps it
    // alive until we drop it
    vm.nat_table_remove(Some(0), &[1], Some(3)).unwrap();
    vm.heap.release(vm.cursor.cur.regs[2]);
    vm.cursor.cur.regs[2] = Slot::null();
    vm.heap.release(key);
    vm.cursor.cur.regs[1] = Slot::null();
    assert_eq!(vm.heap.used_bytes(), map_base);

    // death: a live entry's box is released by the cell's own walk
    let key = vm.heap.alloc_str("d".into()).unwrap();
    vm.cursor.cur.regs[1] = key;
    let payload = vm.heap.alloc_str("x".into()).unwrap();
    vm.cursor.cur.regs[4] = payload;
    vm.op_make_opt(2, 4, opt).unwrap();
    vm.heap.release(vm.cursor.cur.regs[4]);
    vm.cursor.cur.regs[4] = Slot::null();
    vm.nat_table_put(Some(0), &[1, 2], Some(3)).unwrap();
    let map = vm.cursor.cur.regs[0];
    vm.cursor.cur.regs[0] = Slot::null();
    vm.heap.release(map); // the map dies, releasing the stored box
    vm.heap.release(vm.cursor.cur.regs[2]);
    vm.cursor.cur.regs[2] = Slot::null();
    vm.heap.release(key);
    vm.cursor.cur.regs[1] = Slot::null();
    assert_eq!(vm.heap.used_bytes(), base, "every cell returned");
}

#[test]
fn pair_snapshot_is_birth_ordered_and_survives_replace() {
    let mut types = TypeTable::new_module(1);
    let m = map_ty(&mut types, TY_STR, TY_STR);
    let opt = opt_ty(&mut types, TY_STR);
    let tup = tuple_ty(&mut types, TY_STR, TY_STR);
    // r0 map, r1 key, r2 box, r3 bool, r4 payload, r12 entries dst,
    // r13 tuple ty, r14/r15 new argv
    let mut vm = vm_with(
        types,
        &[
            m, TY_STR, opt, TY_BOOL, TY_STR, m, m, m, m, m, m, m, m, tup, TY_I32, TY_I32,
        ],
    );
    new_map(&mut vm, m, 0);
    let mut keys = Vec::new();
    for name in ["b", "a", "c"] {
        let k = vm.heap.alloc_str(name.into()).unwrap();
        keys.push(k);
        vm.cursor.cur.regs[1] = k;
        let p = vm.heap.alloc_str(format!("{name}!")).unwrap();
        vm.cursor.cur.regs[4] = p;
        vm.op_make_opt(2, 4, opt).unwrap();
        vm.heap.release(vm.cursor.cur.regs[4]);
        vm.cursor.cur.regs[4] = Slot::null();
        vm.nat_table_put(Some(0), &[1, 2], Some(3)).unwrap();
    }
    // the register still holds the last box; let the map own its refs
    vm.heap.release(vm.cursor.cur.regs[2]);
    vm.cursor.cur.regs[2] = Slot::null();

    vm.cursor.cur.regs[13] = Slot::int(tup.as_bits() as i64);
    vm.cursor.cur.regs[12] = Slot::null();
    vm.nat_table_entries(Some(0), &[13], Some(12)).unwrap();
    let arr = vm.cursor.cur.regs[12];
    let items = cell_of(arr).seq_items_copy().unwrap();
    assert_eq!(items.len(), 3);
    let names: Vec<&[u8]> = items
        .iter()
        .map(|t| cell_of(record_field(*t, 0)).as_bytes())
        .collect();
    assert_eq!(names, vec![b"b".as_slice(), b"a", b"c"], "birth order");

    // replace "a" AFTER the snapshot: the tuple keeps its own value
    // (the stored box was retained into the record)
    vm.cursor.cur.regs[1] = keys[1];
    let p = vm.heap.alloc_str("CHANGED".into()).unwrap();
    vm.cursor.cur.regs[4] = p;
    vm.op_make_opt(2, 4, opt).unwrap();
    vm.heap.release(vm.cursor.cur.regs[4]);
    vm.cursor.cur.regs[4] = Slot::null();
    vm.nat_table_put(Some(0), &[1, 2], Some(3)).unwrap();
    vm.heap.release(vm.cursor.cur.regs[2]);
    vm.cursor.cur.regs[2] = Slot::null();
    assert_eq!(
        cell_of(record_field(items[1], 1)).as_bytes(),
        b"a!",
        "retained"
    );

    // dropping the map must not free the tuple's payload
    let map = vm.cursor.cur.regs[0];
    vm.cursor.cur.regs[0] = Slot::null();
    vm.heap.release(map);
    assert_eq!(cell_of(record_field(items[1], 1)).as_bytes(), b"a!");

    vm.heap.release(arr);
    vm.cursor.cur.regs[12] = Slot::null();
    for k in keys {
        vm.heap.release(k);
    }
    vm.cursor.cur.regs[1] = Slot::null();
}
