//! The keyed-table `map<K, V>` natives — the seven `Table*` crossings the
//! compiler emits for the primitive's members, the record literal, index
//! reads/writes, and the pair walk.
//!
//! The map is an ordinary reference cell ([`CellData::Map`]): the static
//! halves come from the map's type id (`TableNew`'s argv carries it), the
//! keys probe the heap's [`MapTable`] with borrowed windows, and values
//! are the compiler's `?V` boxes (`MakeOpt`) stored as cells. Every
//! crossing respects the retain/store and release/replace laws: the table
//! retains what it stores and releases what it displaces or drops, and a
//! get answers a retained handle.
use super::*;
use crate::heap::{KeyKind, KeyRef, KeyVal, MapTable};
use std::cell::RefCell;

/// Write a raw (non-reference) answer into a register, when the lowering
/// asked for one.
macro_rules! set_raw {
    ($vm:expr, $dst:expr, $v:expr) => {
        if let Some(d) = $dst {
            $vm.cur_regs[d as usize] = $v;
        }
    };
}

impl Vm {
    pub(super) fn call_map_nat(
        &mut self,
        nat: Nat,
        recv: Option<Reg>,
        args: &[Reg],
        dst: Option<Reg>,
    ) -> Result<(), Trap> {
        match nat {
            Nat::TableNew => self.nat_table_new(args, dst),
            Nat::TablePut => self.nat_table_put(recv, args, dst),
            Nat::TableGet => self.nat_table_get(recv, args, dst),
            Nat::TableHas => self.nat_table_has(recv, args, dst),
            Nat::TableRemove => self.nat_table_remove(recv, args, dst),
            Nat::TableLen => {
                let (_, _, table) = map_parts(self.reg(recv.unwrap()))?;
                set_raw!(self, dst, Slot::int(table.borrow().len() as i64));
                Ok(())
            }
            Nat::TableEntries => self.nat_table_entries(recv, args, dst),
            _ => unreachable!("call_map_nat on a non-table native"),
        }
    }

    /// `map<K, V>::new()` / `with_capacity(cap)` — argv `[cap, ty]`.
    /// The map type id names `K`/`V`; `V = nil` is the unit map.
    fn nat_table_new(&mut self, args: &[Reg], dst: Option<Reg>) -> Result<(), Trap> {
        let cap = unsafe { self.reg(args[0]).i }.clamp(0, i32::MAX as i64) as i32;
        let ty = unsafe { self.reg(args[1]).i } as u32;
        let (key, val) = match self.prog.types.kind(ty) {
            TyKind::Map { key, val } => (*key, *val),
            _ => {
                return Err(Trap::new(
                    TrapKind::Invalid,
                    format!("map::new: type #{ty} is not a map type"),
                ))
            }
        };
        let val_ty = (val != rut_core::types::TY_NIL).then_some(val);
        let c = self.heap.alloc_map(ty, key, val_ty, cap)?;
        self.store_result(dst, c)
    }

    /// `put(k)` / `put(k, v)` — argv `[key]` (unit) or `[key, val_box]`.
    /// The table retains the box it stores, releasing any displaced one;
    /// `dst` answers `newly`.
    fn nat_table_put(
        &mut self,
        recv: Option<Reg>,
        args: &[Reg],
        dst: Option<Reg>,
    ) -> Result<(), Trap> {
        let (key_ty, val_ty, table) = map_parts(self.reg(recv.unwrap()))?;
        let key = key_ref(*key_ty, self.reg(args[0]))?;
        if val_ty.is_some() != (args.len() > 1) {
            return Err(Trap::new(
                TrapKind::Invalid,
                "map::put: the value arity disagrees with the map's value type",
            ));
        }
        let val = (args.len() > 1).then(|| self.reg(args[1]));
        let newly = table.borrow_mut().put(&self.heap, key, val)?;
        set_raw!(self, dst, Slot::bool(newly));
        Ok(())
    }

    /// `get(k)` — the stored `?V` box, null on a miss. The answer is a
    /// retained handle (the aliasing law rides the box).
    fn nat_table_get(
        &mut self,
        recv: Option<Reg>,
        args: &[Reg],
        dst: Option<Reg>,
    ) -> Result<(), Trap> {
        let (key_ty, _, table) = map_parts(self.reg(recv.unwrap()))?;
        let key = key_ref(*key_ty, self.reg(args[0]))?;
        let stored = table.borrow().get(key)?;
        let Some(d) = dst else {
            return Ok(());
        };
        let old = self.cur_regs[d as usize];
        self.cur_regs[d as usize] = match stored {
            Some(v) => {
                self.heap.retain(v);
                v
            }
            None => Slot::null(),
        };
        // the register is `?V` (a ref) by construction; gate the release
        // on the static type like `store_result` does
        if self.is_ref(self.regs_ty(d)) {
            self.heap.release(old);
        }
        Ok(())
    }

    /// `has(k)`.
    fn nat_table_has(
        &mut self,
        recv: Option<Reg>,
        args: &[Reg],
        dst: Option<Reg>,
    ) -> Result<(), Trap> {
        let (key_ty, _, table) = map_parts(self.reg(recv.unwrap()))?;
        let key = key_ref(*key_ty, self.reg(args[0]))?;
        let has = table.borrow().has(key)?;
        set_raw!(self, dst, Slot::bool(has));
        Ok(())
    }

    /// `remove(k)` — the stored box releases through the heap; `dst`
    /// answers whether the key was present.
    fn nat_table_remove(
        &mut self,
        recv: Option<Reg>,
        args: &[Reg],
        dst: Option<Reg>,
    ) -> Result<(), Trap> {
        let (key_ty, _, table) = map_parts(self.reg(recv.unwrap()))?;
        let key = key_ref(*key_ty, self.reg(args[0]))?;
        let present = table.borrow_mut().remove(&self.heap, key)?;
        set_raw!(self, dst, Slot::bool(present));
        Ok(())
    }

    /// `TableEntries` — the `for..of` pair snapshot: argv `[tuple_ty]`,
    /// dst a fresh `[(K, V)]` array in birth order. One `(K, V)` record
    /// per live entry; a fresh key cell per entry (no stored key cell
    /// exists to hand out) and the stored box's field 0 as `V`.
    fn nat_table_entries(
        &mut self,
        recv: Option<Reg>,
        args: &[Reg],
        dst: Option<Reg>,
    ) -> Result<(), Trap> {
        let tuple_ty = unsafe { self.reg(args[0]).i } as u32;
        let (key_ty, val_ty, table) = map_parts(self.reg(recv.unwrap()))?;
        let snapshot = table.borrow().iter_snapshot();
        let mut records = Vec::with_capacity(snapshot.len());
        for (key, val) in snapshot {
            let key_slot = match key {
                KeyVal::Bits(word) if *key_ty == rut_core::types::TY_BOOL => Slot::bool(word != 0),
                KeyVal::Bits(word) => Slot::int(word as i64),
                KeyVal::Str(s) => self.heap.alloc_str(s)?,
                KeyVal::Bytes(b) => self.heap.alloc_bytes(b)?,
            };
            let val_slot = match (val_ty, val) {
                (Some(vty), Some(box_slot)) => {
                    let payload = opt_payload(box_slot);
                    if self.prog.types.is_ref(*vty) && !unsafe { payload.r }.is_null() {
                        self.heap.retain(payload);
                    }
                    payload
                }
                _ => Slot::null(),
            };
            records.push(self.heap.alloc_record(tuple_ty, vec![key_slot, val_slot])?);
        }
        let arr = self.heap.alloc_array(tuple_ty, records, &self.prog.types)?;
        self.store_result(dst, arr)
    }
}

/// The map cell's static halves and its table — the receiver every
/// crossing shares. A non-map or nil receiver is an engine bug, trapped
/// by name.
type MapParts = (
    &'static TypeId,
    &'static Option<TypeId>,
    &'static RefCell<Box<MapTable>>,
);

fn map_parts(slot: Slot) -> Result<MapParts, Trap> {
    if unsafe { slot.r }.is_null() {
        return Err(Trap::new(TrapKind::NilDeref, "map operation on nil"));
    }
    match &cell_of(slot).data {
        CellData::Map {
            key_ty,
            val_ty,
            table,
        } => Ok((key_ty, val_ty, table)),
        _ => Err(Trap::new(TrapKind::Invalid, "map operation on a non-map")),
    }
}

/// The BORROWED probe for a key register: its flavor is the map's static
/// `K`, so the read is typed — bits straight from the word, octets as a
/// window into the cell (no per-probe copy).
fn key_ref(key_ty: TypeId, slot: Slot) -> Result<KeyRef<'static>, Trap> {
    match KeyKind::of_ty(key_ty)? {
        KeyKind::Bits => Ok(KeyRef::Bits(unsafe { slot.i } as u64)),
        KeyKind::Str => {
            let c = cell_of(slot);
            if !matches!(&c.data, CellData::Str(_) | CellData::StrView { .. }) {
                return Err(Trap::new(
                    TrapKind::Invalid,
                    "map: str key on a non-str value",
                ));
            }
            Ok(KeyRef::Str(c.as_str()))
        }
        KeyKind::Bytes => match cell_of(slot).bytes_ref() {
            Some(b) => Ok(KeyRef::Bytes(b)),
            None => Err(Trap::new(
                TrapKind::Invalid,
                "map: bytes key on a non-bytes value",
            )),
        },
        KeyKind::Unset => Err(Trap::new(TrapKind::Invalid, "map: key type has no flavor")),
    }
}

/// A stored `?V` box's field 0 — the `V` payload the pair walk hands out.
fn opt_payload(box_slot: Slot) -> Slot {
    match &cell_of(box_slot).data {
        CellData::Record { fields } => fields.borrow().get(0).unwrap_or(Slot::null()),
        _ => Slot::null(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::heap::map::{hash_bytes, hash_payload};
    use crate::heap::{cell_of, CellData};
    use rut_core::binary::{FuncCode, Program};
    use rut_core::types::{
        FieldInfo, FieldVis, RutType, TypeTable, TY_BOOL, TY_I32, TY_NIL, TY_STR,
    };
    use rut_core::{sym, IdentId};
    use std::rc::Rc;

    /// A VM over a hand-built type table: one dummy func whose register
    /// types feed `store_result`'s ref test, and `reg_ty`-typed slots.
    fn vm_with(types: TypeTable, reg_ty: &[TypeId]) -> Vm {
        let f = FuncCode {
            name: IdentId(0),
            params: Vec::new(),
            ret: TY_NIL,
            is_method: false,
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
        let mut vm = Vm::new(Rc::new(prog), &Limits::default(), HostRegistry::new()).unwrap();
        vm.cur_regs = vec![Slot::null(); reg_ty.len()];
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
            kind: TyKind::Data {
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
        vm.cur_regs[14] = Slot::int(0);
        vm.cur_regs[15] = Slot::int(ty as i64);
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
        let box_slot = make_box(&vm, rut_core::types::TY_OPT_STR, payload);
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
        let mut types = TypeTable::boot();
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
        vm.cur_regs[1] = key;
        vm.nat_table_put(Some(0), &[1], Some(3)).unwrap();
        assert!(vm.cur_regs[3].as_bool(), "fresh");
        assert!(vm.nat_table_has(Some(0), &[1], Some(3)).is_ok());
        assert!(vm.cur_regs[3].as_bool());
        // the get is a miss-by-value: a unit map has no value cell
        vm.nat_table_get(Some(0), &[1], Some(2)).unwrap();
        assert!(unsafe { vm.cur_regs[2].r }.is_null(), "unit get is null");
        // the pair walk yields a nil value
        vm.cur_regs[13] = Slot::int(tup as i64);
        vm.cur_regs[12] = Slot::null();
        vm.nat_table_entries(Some(0), &[13], Some(12)).unwrap();
        let arr = vm.cur_regs[12];
        let items = cell_of(arr).seq_items_copy().unwrap();
        assert_eq!(items.len(), 1);
        assert!(unsafe { record_field(items[0], 1).r }.is_null());
        assert_eq!(cell_of(record_field(items[0], 0)).as_bytes(), b"a");
        vm.heap.release(key);
        vm.cur_regs[1] = Slot::null();
    }

    #[test]
    fn gets_are_rc_neutral_and_replace_remove_death_release() {
        let mut types = TypeTable::boot();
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
        vm.cur_regs[1] = key;
        let payload = vm.heap.alloc_str("v".into()).unwrap();
        vm.cur_regs[4] = payload;
        vm.op_make_opt(2, 4, opt).unwrap();
        // the box aliases the payload: release the payload register's ref
        vm.heap.release(vm.cur_regs[4]);
        vm.cur_regs[4] = Slot::null();
        vm.nat_table_put(Some(0), &[1, 2], Some(3)).unwrap();

        // 1000 gets: retain + release of the same box — rc neutral
        let steady = vm.heap.used_bytes();
        for _ in 0..1000 {
            vm.nat_table_get(Some(0), &[1], Some(2)).unwrap();
        }
        assert_eq!(vm.heap.used_bytes(), steady, "gets are rc-neutral");

        // a replace releases the displaced box (the payload string dies)
        let payload2 = vm.heap.alloc_str("w".into()).unwrap();
        vm.cur_regs[4] = payload2;
        vm.op_make_opt(2, 4, opt).unwrap();
        vm.heap.release(vm.cur_regs[4]);
        vm.cur_regs[4] = Slot::null();
        vm.nat_table_put(Some(0), &[1, 2], Some(3)).unwrap();
        // removing releases the second box; the register ref keeps it
        // alive until we drop it
        vm.nat_table_remove(Some(0), &[1], Some(3)).unwrap();
        vm.heap.release(vm.cur_regs[2]);
        vm.cur_regs[2] = Slot::null();
        vm.heap.release(key);
        vm.cur_regs[1] = Slot::null();
        assert_eq!(vm.heap.used_bytes(), map_base);

        // death: a live entry's box is released by the cell's own walk
        let key = vm.heap.alloc_str("d".into()).unwrap();
        vm.cur_regs[1] = key;
        let payload = vm.heap.alloc_str("x".into()).unwrap();
        vm.cur_regs[4] = payload;
        vm.op_make_opt(2, 4, opt).unwrap();
        vm.heap.release(vm.cur_regs[4]);
        vm.cur_regs[4] = Slot::null();
        vm.nat_table_put(Some(0), &[1, 2], Some(3)).unwrap();
        let map = vm.cur_regs[0];
        vm.cur_regs[0] = Slot::null();
        vm.heap.release(map); // the map dies, releasing the stored box
        vm.heap.release(vm.cur_regs[2]);
        vm.cur_regs[2] = Slot::null();
        vm.heap.release(key);
        vm.cur_regs[1] = Slot::null();
        assert_eq!(vm.heap.used_bytes(), base, "every cell returned");
    }

    #[test]
    fn pair_snapshot_is_birth_ordered_and_survives_replace() {
        let mut types = TypeTable::boot();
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
            vm.cur_regs[1] = k;
            let p = vm.heap.alloc_str(format!("{name}!")).unwrap();
            vm.cur_regs[4] = p;
            vm.op_make_opt(2, 4, opt).unwrap();
            vm.heap.release(vm.cur_regs[4]);
            vm.cur_regs[4] = Slot::null();
            vm.nat_table_put(Some(0), &[1, 2], Some(3)).unwrap();
        }
        // the register still holds the last box; let the map own its refs
        vm.heap.release(vm.cur_regs[2]);
        vm.cur_regs[2] = Slot::null();

        vm.cur_regs[13] = Slot::int(tup as i64);
        vm.cur_regs[12] = Slot::null();
        vm.nat_table_entries(Some(0), &[13], Some(12)).unwrap();
        let arr = vm.cur_regs[12];
        let items = cell_of(arr).seq_items_copy().unwrap();
        assert_eq!(items.len(), 3);
        let names: Vec<&[u8]> = items
            .iter()
            .map(|t| cell_of(record_field(*t, 0)).as_bytes())
            .collect();
        assert_eq!(names, vec![b"b".as_slice(), b"a", b"c"], "birth order");

        // replace "a" AFTER the snapshot: the tuple keeps its own value
        // (the stored box was retained into the record)
        vm.cur_regs[1] = keys[1];
        let p = vm.heap.alloc_str("CHANGED".into()).unwrap();
        vm.cur_regs[4] = p;
        vm.op_make_opt(2, 4, opt).unwrap();
        vm.heap.release(vm.cur_regs[4]);
        vm.cur_regs[4] = Slot::null();
        vm.nat_table_put(Some(0), &[1, 2], Some(3)).unwrap();
        vm.heap.release(vm.cur_regs[2]);
        vm.cur_regs[2] = Slot::null();
        assert_eq!(
            cell_of(record_field(items[1], 1)).as_bytes(),
            b"a!",
            "retained"
        );

        // dropping the map must not free the tuple's payload
        let map = vm.cur_regs[0];
        vm.cur_regs[0] = Slot::null();
        vm.heap.release(map);
        assert_eq!(cell_of(record_field(items[1], 1)).as_bytes(), b"a!");

        vm.heap.release(arr);
        vm.cur_regs[12] = Slot::null();
        for k in keys {
            vm.heap.release(k);
        }
        vm.cur_regs[1] = Slot::null();
    }
}
