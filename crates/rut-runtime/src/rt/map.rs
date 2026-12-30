//! Runtime `map<K, V>`: a pinned hashbrown 0.15.5 SwissTable (`HashTable`)
//! with the explicit `HeapAlloc`, deterministic FNV/content key hashing and
//! equality with fuel charging, and unordered iteration.

use hashbrown::HashTable;
use rut_abi::hash::{fnv1a64_extend, FNV_OFFSET_BASIS};
use rut_abi::shape::TY_NIL;
use rut_abi::static_data::TypeKind;

use super::cells;
use super::heap::{self, HeapAlloc};
use super::sys;

/// Conservative capacity ceiling checked before hashbrown's bucket-count
/// arithmetic can overflow (`capacity_overflow` would panic otherwise).
const MAX_MAP_SLOTS: usize = 1 << 23;

#[derive(Clone, Copy, Debug)]
pub struct MapSlot {
    pub key: u64,
    pub val: u64,
    pub hash: u64,
}

pub struct RMap {
    table: HashTable<MapSlot, HeapAlloc>,
    key_ty: u32,
    val_ty: u32,
}

pub fn hash_key(key_ty: u32, key_bits: u64) -> u64 {
    sys::fuel_check(1);
    match cells::type_kind(key_ty) {
        Some(TypeKind::Str) => {
            let bytes = cells::str_bytes(key_bits as u32 as i32).unwrap_or(&[]);
            cells::hash_bytes_charged(bytes)
        }
        Some(TypeKind::Bytes) => {
            let bytes = cells::bytes_data(key_bits as u32 as i32).unwrap_or(&[]);
            cells::hash_bytes_charged(bytes)
        }
        _ => fnv1a64_extend(FNV_OFFSET_BASIS, &key_bits.to_le_bytes()),
    }
}

pub fn key_eq(key_ty: u32, a: u64, b: u64) -> bool {
    sys::fuel_check(1);
    match cells::type_kind(key_ty) {
        Some(TypeKind::Str) => {
            let (Some(x), Some(y)) = (
                cells::str_bytes(a as u32 as i32),
                cells::str_bytes(b as u32 as i32),
            ) else {
                return a == b;
            };
            cells::bytes_equal_charged(x, y)
        }
        Some(TypeKind::Bytes) => {
            let (Some(x), Some(y)) = (
                cells::bytes_data(a as u32 as i32),
                cells::bytes_data(b as u32 as i32),
            ) else {
                return a == b;
            };
            cells::bytes_equal_charged(x, y)
        }
        _ => a == b,
    }
}

fn check_capacity(slots: usize) {
    if slots > MAX_MAP_SLOTS {
        heap::oom();
    }
}

fn charge_capacity(slots: usize) {
    if slots == 0 {
        return;
    }
    let bytes = slots.saturating_mul(core::mem::size_of::<MapSlot>() + 1);
    let chunks = bytes.div_ceil(64);
    let cost = 1u64
        .saturating_add(slots as u64)
        .saturating_add(chunks as u64)
        .min(i64::MAX as u64);
    sys::fuel_check(cost as i64);
}

impl RMap {
    #[allow(dead_code)] // map constructor API required by the map law
    pub fn new_in(alloc: HeapAlloc, key_ty: u32, val_ty: u32) -> RMap {
        RMap {
            table: HashTable::new_in(alloc),
            key_ty,
            val_ty,
        }
    }

    pub fn with_capacity_in(cap: usize, alloc: HeapAlloc, key_ty: u32, val_ty: u32) -> RMap {
        check_capacity(cap);
        if cap > 0 {
            charge_capacity(cap);
        }
        RMap {
            table: HashTable::with_capacity_in(cap, alloc),
            key_ty,
            val_ty,
        }
    }

    pub fn key_ty(&self) -> u32 {
        self.key_ty
    }

    pub fn val_ty(&self) -> u32 {
        self.val_ty
    }

    #[allow(dead_code)] // map allocator accessor required by the map law
    pub fn alloc(&self) -> HeapAlloc {
        *self.table.allocator()
    }

    pub fn len(&self) -> usize {
        self.table.len()
    }

    #[allow(dead_code)] // map API surface required by the map law
    pub fn is_empty(&self) -> bool {
        self.table.is_empty()
    }

    pub fn reserve(&mut self, additional: usize) {
        if additional == 0 {
            return;
        }
        let needed = match self.len().checked_add(additional) {
            Some(needed) => needed,
            None => heap::oom(),
        };
        if needed <= self.table.capacity() {
            return;
        }
        check_capacity(needed);
        charge_capacity(needed);
        self.table.reserve(additional, |slot| slot.hash);
    }

    pub fn get(&self, key_bits: u64) -> Option<MapSlot> {
        let key_ty = self.key_ty;
        let hash = hash_key(key_ty, key_bits);
        self.table
            .find(hash, |slot| key_eq(key_ty, slot.key, key_bits))
            .copied()
    }

    #[allow(dead_code)] // map API surface required by the map law
    pub fn contains(&self, key_bits: u64) -> bool {
        let key_ty = self.key_ty;
        let hash = hash_key(key_ty, key_bits);
        self.table
            .find(hash, |slot| key_eq(key_ty, slot.key, key_bits))
            .is_some()
    }

    /// Insert or replace. Returns the previous value for an existing key;
    /// the existing key slot (and its stored key bits) is kept on replace.
    pub fn put(&mut self, key_bits: u64, val_bits: u64) -> Option<u64> {
        let key_ty = self.key_ty;
        let stored_val = if self.val_ty == TY_NIL.0 { 0 } else { val_bits };
        let hash = hash_key(key_ty, key_bits);
        if let Some(slot) = self
            .table
            .find_mut(hash, |slot| key_eq(key_ty, slot.key, key_bits))
        {
            let old = slot.val;
            slot.val = stored_val;
            return Some(old);
        }
        self.reserve(1);
        self.table.insert_unique(
            hash,
            MapSlot {
                key: key_bits,
                val: stored_val,
                hash,
            },
            |slot| slot.hash,
        );
        None
    }

    pub fn remove(&mut self, key_bits: u64) -> Option<MapSlot> {
        let key_ty = self.key_ty;
        let hash = hash_key(key_ty, key_bits);
        match self
            .table
            .find_entry(hash, |slot| key_eq(key_ty, slot.key, key_bits))
        {
            Ok(entry) => Some(entry.remove().0),
            Err(_) => None,
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = &MapSlot> {
        self.table.iter()
    }

    #[allow(dead_code)] // map API surface required by the map law
    pub fn entries(&self) -> impl Iterator<Item = MapSlot> + '_ {
        self.table.iter().copied()
    }
}
