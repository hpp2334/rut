//! The keyed table `map<K, V>` — the engine's ONE map representation.
//!
//! Ported bit-for-bit from the retired `rut-std` `nmap` experiment: a
//! real `hashbrown::HashTable` whose entries are pure Rust keys plus a
//! stored `?V` box. The SwissTable machinery (control bytes, buckets,
//! the load factor, grow) stays the code std runs; THERE IS NO HASHER
//! TRAIT — every lane hands the table the hash word it computed itself
//! ([`hash_payload`] through [`KeyRef`]): the pinned FNV-1a-based words
//! for the integer/bool lane and FNV-1a 64 over the octets for
//! `str`/`bytes`. The grow hasher re-derives them from the stored key, so
//! growth's rehash changes nothing. `eq` is content equality over the
//! borrowed window, so a `str` view key and the equal-content owned
//! `str` key are ONE key with ONE entry.
//!
//! THE COPY LAW: probes BORROW — [`KeyRef`] is a `Bits` word or a
//! `&str`/`&[u8]` window straight out of the cell — and the owned
//! [`KeyVal`] is materialized ONLY at a fresh insert
//! (`KeyRef::to_keyval`). `find`/`find_entry`/`entry` never allocate;
//! the grow is `HashTable`'s.
//!
//! The key set is CLOSED (i8..i64, u8..u64, bool, str, bytes), fixed by
//! the table's first insert and admitted thereafter: a mismatch is an
//! engine bug and traps, never a silent absent.
//!
//! Handles are BIRTH indices — monotonic, never recycled, immune to
//! growth. The `for..of` snapshot sorts by them, so the walk is the
//! insertion order of live entries and a remove-then-reinsert moves the
//! key to the end.
//!
//! Values: `Entry { handle, val: Option<Slot> }` — `Some` is the stored
//! `?V` box (a one-field record cell), `None` is the unit map. The box
//! is retained on store and released on replace/remove/cell death; keys
//! are pure Rust data and drop with the table.

use hashbrown::hash_table;
use hashbrown::HashTable;

use super::{Heap, Slot, Trap, TrapKind};
use rut_core::types::{
    TypeId, TY_BOOL, TY_BYTES, TY_I16, TY_I32, TY_I64, TY_I8, TY_STR, TY_U16, TY_U32, TY_U64, TY_U8,
};

/// Which payload flavor the table stores — fixed by the first inserted
/// key and admitted thereafter (the type checker keeps keys homogeneous
/// per map by construction; the check is defense, and a mismatch is a
/// trap rather than a silent absent).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyKind {
    /// nothing stored yet
    Unset,
    /// integer primitives and `bool` — equality is the payload bits
    Bits,
    /// `str` — owned copy, equality is octet equality
    Str,
    /// `bytes` — owned copy, equality is octet equality
    Bytes,
}

impl KeyKind {
    /// The closed key set's flavor for a static key type. The boot ids
    /// are fixed in every linked table (the dense prefix), so no
    /// `TypeTable` is needed here. Anything outside the set — floats,
    /// records, user types — traps by name; the checker's key admission
    /// is the compile-time gate, this is the engine's defense.
    pub(crate) fn of_ty(ty: TypeId) -> Result<KeyKind, Trap> {
        match ty {
            TY_I8 | TY_I16 | TY_I32 | TY_I64 | TY_U8 | TY_U16 | TY_U32 | TY_U64 | TY_BOOL => {
                Ok(KeyKind::Bits)
            }
            TY_STR => Ok(KeyKind::Str),
            TY_BYTES => Ok(KeyKind::Bytes),
            _ => Err(Trap::new(
                TrapKind::Invalid,
                format!(
                    "map: key type #{ty} outside the closed key set — the integer primitives, `bool`, `str`, `bytes`"
                ),
            )),
        }
    }
}

/// A stored key: the closed native set as owned Rust data. `Eq` is
/// content equality (the derive) — a key's identity in the map is WHAT
/// IT SAYS, never where it lives. No `Hasher` trait touches it: the
/// lanes hand the table [`hash_payload`]'s word directly, and probes
/// borrow through [`KeyRef`] (the owned copy is materialized only at a
/// fresh insert).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyVal {
    /// the slot word's raw bits (a negative integer crosses
    /// sign-extended, exactly as it hashed wrapper-side)
    Bits(u64),
    /// an owned `str` copy — fresh inserts only
    Str(String),
    /// an owned `bytes` copy — fresh inserts only
    Bytes(Vec<u8>),
}

/// The BORROWED probe key: what every crossing hands the table — the
/// register word's raw bits, or a `&str`/`&[u8]` window straight from
/// the cell. `hash()` is [`hash_payload`]'s word by construction (both
/// spellings funnel through `hash_bits`/`hash_bytes`, so a probe and its
/// stored key bucket identically — the pinned bits); `eq_val` is content
/// equality against the stored key; `to_keyval` is THE materialization —
/// called only at a fresh insert, the whole copy law.
#[derive(Clone, Copy, Debug)]
pub enum KeyRef<'a> {
    /// the slot word's raw bits (the sign/zero-extension law rides the
    /// lane's cast, exactly as the typed h-family lanes spell it)
    Bits(u64),
    /// a borrowed str window — zero-copy probes
    Str(&'a str),
    /// a borrowed bytes window — zero-copy probes
    Bytes(&'a [u8]),
}

impl<'a> KeyRef<'a> {
    /// The key's flavor — what `admit` checks.
    pub fn kind(&self) -> KeyKind {
        match self {
            KeyRef::Bits(_) => KeyKind::Bits,
            KeyRef::Str(_) => KeyKind::Str,
            KeyRef::Bytes(_) => KeyKind::Bytes,
        }
    }

    /// The table's hash word over the borrowed window (no copy to hash
    /// through).
    pub fn hash(&self) -> u64 {
        match self {
            KeyRef::Bits(v) => hash_bits(*v),
            KeyRef::Str(s) => hash_bytes(s.as_bytes()),
            KeyRef::Bytes(b) => hash_bytes(b),
        }
    }

    /// Content equality against the stored owned key.
    pub(crate) fn eq_val(&self, stored: &KeyVal) -> bool {
        match (self, stored) {
            (KeyRef::Bits(a), KeyVal::Bits(b)) => a == b,
            (KeyRef::Str(a), KeyVal::Str(b)) => *a == b.as_str(),
            (KeyRef::Bytes(a), KeyVal::Bytes(b)) => *a == b.as_slice(),
            _ => false,
        }
    }

    /// THE one materialization — a FRESH insert only (the copy law).
    fn to_keyval(self) -> KeyVal {
        match self {
            KeyRef::Bits(v) => KeyVal::Bits(v),
            KeyRef::Str(s) => KeyVal::Str(s.to_owned()),
            KeyRef::Bytes(b) => KeyVal::Bytes(b.to_vec()),
        }
    }
}

impl<'a> From<&'a KeyVal> for KeyRef<'a> {
    fn from(k: &'a KeyVal) -> Self {
        match k {
            KeyVal::Bits(v) => KeyRef::Bits(*v),
            KeyVal::Str(s) => KeyRef::Str(s.as_str()),
            KeyVal::Bytes(b) => KeyRef::Bytes(b.as_slice()),
        }
    }
}

/// One entry: the never-recycled birth index and the stored `?V` box
/// (`None` = unit map).
pub(crate) struct Entry {
    /// the key's stable birth index — monotonic, never recycled
    pub(crate) handle: i32,
    pub(crate) val: Option<Slot>,
}

/// The keyed table's SwissTable core (the `map<K, V>` cell's payload):
/// a real `HashTable` with borrowed probes plus the admission kind and
/// the birth counter.
pub struct MapTable {
    kind: KeyKind,
    /// the borrowed-probe table — one probe per op over the lane's own
    /// hash word (no hasher trait, no key materialization)
    entries: HashTable<(KeyVal, Entry)>,
    /// the next birth index — the table's lifetime insertion count,
    /// bounded by BIRTHS not capacity
    next: i32,
}

/// The stored bucket's hash word — the grow hasher's closure (rehash
/// re-derives exactly what the lane wrote, so growth moves no bucket).
fn stored_hash(it: &(KeyVal, Entry)) -> u64 {
    hash_payload(&it.0)
}

impl MapTable {
    /// `cap` is the table's reserve: a lower bound on the bucket
    /// capacity, honored by `with_capacity`.
    pub(crate) fn new(kind: KeyKind, cap: i32) -> MapTable {
        let cap = cap.clamp(0, i32::MAX) as usize;
        MapTable {
            kind,
            entries: HashTable::with_capacity(cap),
            next: 0,
        }
    }

    /// The put crossing: the entry API with the value INSIDE.
    /// `Occupied` → release the displaced box and store the new one
    /// (same handle, `newly = false`, no key copy); `Vacant` → a fresh
    /// monotonic birth with THE one owned key copy (`newly = true`).
    /// `val` arrives BORROWED — this method retains the box it stores
    /// (the retain-on-store law); the displaced box releases through the
    /// heap first (the release-context law). Admission runs BEFORE any
    /// retain, so a trapped crossing strands nothing.
    pub(crate) fn put(
        &mut self,
        heap: &Heap,
        key: KeyRef<'_>,
        val: Option<Slot>,
    ) -> Result<bool, Trap> {
        self.admit(key.kind())?;
        let h = key.hash();
        match self.entries.entry(h, |it| key.eq_val(&it.0), stored_hash) {
            hash_table::Entry::Occupied(mut e) => {
                let ent = &mut e.get_mut().1;
                if let Some(old) = ent.val {
                    heap.release(old);
                }
                if let Some(v) = val {
                    heap.retain(v);
                }
                ent.val = val;
                Ok(false)
            }
            hash_table::Entry::Vacant(v) => {
                if let Some(s) = val {
                    heap.retain(s);
                }
                let handle = self.next;
                self.next += 1;
                v.insert((key.to_keyval(), Entry { handle, val }));
                Ok(true)
            }
        }
    }

    /// The get probe: the stored `?V` box (`None` = miss or the unit
    /// map) — the caller retains what it stores.
    pub(crate) fn get(&self, key: KeyRef<'_>) -> Result<Option<Slot>, Trap> {
        self.admit(key.kind())?;
        Ok(self
            .entries
            .find(key.hash(), |it| key.eq_val(&it.0))
            .and_then(|it| it.1.val))
    }

    /// The membership probe.
    pub(crate) fn has(&self, key: KeyRef<'_>) -> Result<bool, Trap> {
        self.admit(key.kind())?;
        Ok(self
            .entries
            .find(key.hash(), |it| key.eq_val(&it.0))
            .is_some())
    }

    /// The remove crossing: the entry leaves the map, its held box
    /// releasing through the heap first (the entry-death law; dropping a
    /// cell handle bare would leak it). Answers whether it was present.
    pub(crate) fn remove(&mut self, heap: &Heap, key: KeyRef<'_>) -> Result<bool, Trap> {
        self.admit(key.kind())?;
        match self.entries.find_entry(key.hash(), |it| key.eq_val(&it.0)) {
            Ok(occupied) => {
                let ((_, entry), _slot) = occupied.remove();
                if let Some(v) = entry.val {
                    heap.release(v);
                }
                Ok(true)
            }
            Err(_) => Ok(false),
        }
    }

    /// The live entry count.
    pub(crate) fn len(&self) -> i32 {
        self.entries.len() as i32
    }

    /// THE SNAPSHOT (the `for..of` law): the live entries in BIRTH order
    /// — the never-recycled handle IS the order. The walk IS this Vec:
    /// puts/removes after the snapshot never touch it.
    pub(crate) fn iter_snapshot(&self) -> Vec<(KeyVal, Option<Slot>)> {
        let mut births: Vec<(i32, KeyVal, Option<Slot>)> = self
            .entries
            .iter()
            .map(|it| (it.1.handle, it.0.clone(), it.1.val))
            .collect();
        births.sort_by_key(|(h, _, _)| *h);
        births.into_iter().map(|(_, k, v)| (k, v)).collect()
    }

    /// Every live stored box — the release walk's child list.
    pub(crate) fn values(&self) -> Vec<Slot> {
        self.entries.iter().filter_map(|it| it.1.val).collect()
    }

    /// A value-semantics copy (`own`): the same keys and births in a
    /// fresh table, every stored box retained. The boxes are shared —
    /// exactly the depth `Array`'s own runs (ref elements shared), and
    /// safe because a replace swaps the box rather than mutating it.
    pub(crate) fn clone_retaining(&self, heap: &Heap) -> MapTable {
        let mut entries = HashTable::with_capacity(self.entries.capacity());
        for (k, e) in self.entries.iter() {
            if let Some(v) = e.val {
                heap.retain(v);
            }
            entries.insert_unique(
                hash_payload(k),
                (
                    k.clone(),
                    Entry {
                        handle: e.handle,
                        val: e.val,
                    },
                ),
                stored_hash,
            );
        }
        MapTable {
            kind: self.kind,
            entries,
            next: self.next,
        }
    }

    /// Kind admission: homogeneous per table by construction; a mismatch
    /// is an engine bug and traps instead of silently missing.
    fn admit(&self, kind: KeyKind) -> Result<(), Trap> {
        if self.kind != KeyKind::Unset && self.kind != kind {
            return Err(Trap::new(
                TrapKind::Invalid,
                format!("map: mixed key kinds in one table (table holds {kind:?} keys)"),
            ));
        }
        Ok(())
    }
}

impl std::fmt::Debug for MapTable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MapTable")
            .field("kind", &self.kind)
            .field("len", &self.entries.len())
            .finish()
    }
}

/// FNV-1a 64's offset basis and prime — the checksum law, ported
/// BIT-FOR-BIT from the removed pure-rut `mapset` pkg, so the map's
/// bucket hashing equals the bench checksums pinned in `expected.json`.
/// A one-ulp difference here breaks the gate; the unit test pins the
/// exact outputs as literals.
const FNV_OFFSET: u64 = 14695981039346656037;
const FNV_PRIME: u64 = 1099511628211;

/// FNV-1a 64 over an octet range — the ONE str/bytes hasher. The
/// s/sv lanes hash OVER the borrowed range and it answers the same bits
/// [`hash_payload`] answers for the same octets, by construction.
pub fn hash_bytes(bytes: &[u8]) -> u64 {
    let mut h = FNV_OFFSET;
    for b in bytes {
        h = (h ^ *b as u64).wrapping_mul(FNV_PRIME);
    }
    h
}

/// The integer/bool lane's word — the pinned mix64 spelling
/// `(offset ^ bits) * prime` (both hash spellings funnel through this
/// and [`hash_bytes`], so a borrowed probe and its stored key are
/// bit-identical by construction).
fn hash_bits(v: u64) -> u64 {
    (FNV_OFFSET ^ v).wrapping_mul(FNV_PRIME)
}

/// The ONE shared payload hasher — the exact word the table buckets a
/// stored [`KeyVal`] on. No `Hasher` trait involved: lanes hand this
/// word to `HashTable::{find, entry}` directly, and [`KeyRef::hash`]
/// answers the same bits over the borrowed window.
pub fn hash_payload(k: &KeyVal) -> u64 {
    KeyRef::from(k).hash()
}
