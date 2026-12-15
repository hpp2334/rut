//! The Opaque store (nmap-hostvals P2) — the ONE home of every rut
//! `opaque` value. TWO kinds, TWO identity worlds:
//!
//! - [`OpaqueEntry::Host`] — a HOST payload (the Rust `TypeId` world):
//!   [`HostOpaque`], a boxed `'static` value behind the
//!   [`HostPayload`] release hook (one per map/logger, never per-op —
//!   the Box is plain Rust malloc, relaxed call).
//! - [`OpaqueEntry::Rut`] — a RUT value held host-side ([`RutOpaque`],
//!   the box shape): the payload slot moves into the entry and
//!   its runtime type rides along, so `downcast<T>` reads the cell's
//!   kind and never a Rust `TypeId`.
//!
//! The repr law: the rut-side `opaque` value addresses a store entry
//! DIRECTLY — the arena anchor cell (`CellData::HostBoxed` /
//! `CellData::OpaqueBox`) is gone, one allocation and one indirection
//! fewer per opaque. The slab is chunked like the cell arena (entries
//! never move, a freed slot returns to the free list), and the entry's
//! slot word is the entry pointer TAGGED with bit 0 — a store slot is
//! self-identifying, so the generic rc web (`Heap::retain` /
//! `release_ref_slot`, register/frame/record-field release) routes
//! store slots to the entry's own rc without knowing any types.
//!
//! `rc` and the borrow guard live ON the entry: the BORROW_MUT law
//! moved here from the old anchor cell — same guard
//! semantics, new home. Death is rc-0 inside the release walk: the
//! Host payload's `finalize` hook runs BEFORE the Box's own Drop
//!, the Rut entry's held slot releases with the
//! record-field pattern (children after the parent is freed).

use super::*;
use std::any::Any;
use std::cell::Cell;
use std::mem;

/// Exclusive-borrow sentinel: 0 = free, `BORROW_MUT` = one
/// exclusive borrow live, else the shared-borrow count.
pub(crate) const BORROW_MUT: u32 = u32::MAX;

/// The slot-word tag (bit 0) marking a store entry — every entry pointer
/// is 8-aligned, so the bit is free. A tagged slot word routes retain/
/// release to the entry's rc; an untagged one stays a cell pointer.
pub(crate) const STORE_TAG: usize = 1;

/// The release hook (nmap-hostvals P2; the finalizer arm).
/// Runs at store-entry death — rc-0 inside the release walk — BEFORE the
/// payload's own `Drop`. The no-op default is the P2 posture: payloads
/// opt in. (P5's `NativeTable` fills it: release every held value cell.)
pub trait HostPayload: Any {
    fn finalize(&mut self, _heap: &Heap) {}
}

/// A HOST payload — the Rust `TypeId` world. `type_name` survives for
/// diagnostics (unrecoverable from the erased box), the borrow guard
/// rides the entry, and the finalize hook is captured at mint iff the
/// payload opted into [`HostPayload`].
///
/// The payload itself is `Box<dyn Any>` (directive 9: "HostOpaque can
/// use Box Any if needed"); the optional monomorphized finalize thunk
/// is what makes it a [`HostPayload`] without forcing every minted type
/// to implement the trait — the embedder mints plain `'static` values
/// (`Opaque::alloc(vm, 42i64)`), and a foreign-foreign impl could never
/// be written for those.
pub struct HostOpaque {
    pub(crate) payload: Box<dyn Any>,
    pub(crate) type_name: &'static str,
    pub(crate) finalize: Option<fn(&mut dyn Any, &Heap)>,
}

/// A RUT value held host-side (the box): identity IS the held
/// slot; the rut-side downcast reads the cell's runtime kind via
/// `val_ty` — never a Rust `TypeId`. `val_ty` rides the entry because a
/// prim payload is raw bits in `slot` (the only type info there is).
pub struct RutOpaque {
    pub(crate) slot: Slot,
    pub(crate) val_ty: TypeId,
}

/// What a rut `opaque` value addresses — the ONE store's two kinds.
pub enum OpaqueEntry {
    /// a HOST payload — the Rust TypeId world
    Host(HostOpaque),
    /// a RUT value held host-side — the box shape
    Rut(RutOpaque),
}

/// One slab element: the entry + its rc + the borrow guard. `bytes` is
/// the charge the mint made, refunded at death.
pub(crate) struct EntryCell {
    pub(crate) e: OpaqueEntry,
    pub(crate) refs: Cell<u32>,
    pub(crate) borrows: Cell<u32>,
    pub(crate) bytes: u32,
}

/// Tag a slab pointer into its slot-word form.
pub(crate) fn tag_entry(p: *mut EntryCell) -> *const CellVal {
    (p as usize | STORE_TAG) as *const CellVal
}

/// The untagged slab pointer behind a slot word. Only legal on tagged
/// words (`is_entry`).
pub(crate) fn untag_entry(p: *const CellVal) -> *mut EntryCell {
    (p as usize & !STORE_TAG) as *mut EntryCell
}

/// Is this slot word a store entry (vs an arena cell pointer)?
#[inline(always)]
pub(crate) fn is_entry(s: Slot) -> bool {
    unsafe { (s.r as usize) & STORE_TAG == STORE_TAG }
}

/// The entry behind a tagged slot word — `None` for any cell slot.
#[inline(always)]
pub(crate) fn store_entry(s: Slot) -> Option<&'static EntryCell> {
    if !is_entry(s) {
        return None;
    }
    Some(unsafe { &*(untag_entry(s.r) as *const EntryCell) })
}

/// The VM-side slab: fixed-size chunks (entries never move) + a free
/// list, shaped like the cell arena. Counters feed the debug VM-exit
/// balance check (§0.8 i).
pub(crate) struct Store {
    free: std::cell::RefCell<Vec<*mut EntryCell>>,
    chunks: std::cell::RefCell<Vec<Box<[mem::MaybeUninit<EntryCell>; STORE_CHUNK]>>>,
    bump: Cell<usize>,
    live: Cell<usize>,
    charged: Cell<u64>,
    inserts: Cell<u64>,
    deaths: Cell<u64>,
}

const STORE_CHUNK: usize = 1024;

impl Store {
    pub(crate) fn new() -> Store {
        Store {
            free: std::cell::RefCell::new(Vec::new()),
            chunks: std::cell::RefCell::new(Vec::new()),
            bump: Cell::new(STORE_CHUNK),
            live: Cell::new(0),
            charged: Cell::new(0),
            inserts: Cell::new(0),
            deaths: Cell::new(0),
        }
    }

    /// Insert an entry owning one reference. The caller did the
    /// charge (`bytes` rides the entry for the death refund).
    pub(crate) fn insert(&self, e: OpaqueEntry, bytes: u64) -> Slot {
        let p = {
            let popped = self.free.borrow_mut().pop();
            match popped {
                Some(p) => p,
                None => {
                    let mut chunks = self.chunks.borrow_mut();
                    let mut bump = self.bump.get();
                    if bump >= STORE_CHUNK {
                        chunks.push(Box::new(
                            [const { mem::MaybeUninit::uninit() }; STORE_CHUNK],
                        ));
                        bump = 0;
                    }
                    let idx = chunks.len() - 1;
                    let p = unsafe { (chunks[idx].as_mut_ptr() as *mut EntryCell).add(bump) };
                    self.bump.set(bump + 1);
                    p
                }
            }
        };
        unsafe {
            p.write(EntryCell {
                e,
                refs: Cell::new(1),
                borrows: Cell::new(0),
                bytes: bytes.min(u32::MAX as u64) as u32,
            });
        }
        self.live.set(self.live.get() + 1);
        self.charged.set(self.charged.get() + bytes);
        self.inserts.set(self.inserts.get() + 1);
        Slot { r: tag_entry(p) }
    }

    /// Death bookkeeping — the caller took the payload out; the slot
    /// returns to the free list and the charge is refunded by the
    /// release walk (`release_entry`, arena.rs).
    pub(crate) fn note_death(&self, p: *mut EntryCell, bytes: u64) {
        self.free.borrow_mut().push(p);
        self.live.set(self.live.get().saturating_sub(1));
        self.charged.set(self.charged.get().saturating_sub(bytes));
        self.deaths.set(self.deaths.get() + 1);
    }

    /// Live entries — the test-only leak probe (`Heap::opaque_live`).
    #[cfg(feature = "test-internal")]
    pub(crate) fn live(&self) -> usize {
        self.live.get()
    }

    /// Teardown: drop every entry still live (the trap-torn-frame / leak
    /// survivors — no legal owner exists, or the `Rc`s would have kept
    /// the arena alive). The finalize hook is the release walk's and the
    /// walk is over; the payload `Box`es drop here. The debug balance
    /// check pins the counters: every insert was refunded exactly once.
    pub(crate) fn teardown(&self) {
        let free: std::collections::HashSet<*mut EntryCell> =
            self.free.borrow().iter().copied().collect();
        let chunks = self.chunks.borrow();
        let mut freed = 0u64;
        let mut refund = 0u64;
        for (ci, chunk) in chunks.iter().enumerate() {
            let total = if ci + 1 == chunks.len() {
                self.bump.get()
            } else {
                STORE_CHUNK
            };
            let base = chunk.as_ptr() as *mut EntryCell;
            for i in 0..total {
                let p = unsafe { base.add(i) };
                if free.contains(&p) {
                    continue;
                }
                freed += 1;
                refund += unsafe { (*p).bytes } as u64;
                let taken = mem::replace(
                    unsafe { &mut (*p).e },
                    OpaqueEntry::Rut(RutOpaque {
                        slot: Slot::null(),
                        val_ty: TypeId::from_bits(0),
                    }),
                );
                drop(taken);
            }
        }
        // the balance law (§0.8 i): every minted entry died exactly once
        // (walk or teardown), and the charges outstanding are exactly the
        // entries the teardown just freed — nothing was double-counted or
        // lost on the way.
        debug_assert_eq!(
            self.inserts.get(),
            self.deaths.get() + freed,
            "store balance: every entry minted must die exactly once (walk or teardown)"
        );
        debug_assert_eq!(
            self.charged.get(),
            refund,
            "store balance: the outstanding charges must be exactly the live entries' own"
        );
        self.charged.set(0);
        self.live.set(0);
    }
}
