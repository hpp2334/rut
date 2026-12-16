//! The RC heap: everything except primitives is a heap cell
//! (full semantics: `docs/src/reference/rc-heap.md`);
//! strong count 0 ⇒ immediate destruction; no collector. v1 implementation:
//! cells are `Rc<CellVal>` with *manual* retain/release at the Slot level
//! (the compiler emits ref-aware ops — §5), riding Rust's allocator with
//! byte accounting and pre-alloc budget checks (the self-managed
//! arena is a later milestone; the observable contract — deterministic
//! destruction, identity, `Trap::OutOfMemory` before any write — holds).
//!
//! `mod.rs` is the ring's surface: the [`Heap`] manager and its accounting,
//! plus the module declarations. The cell constructors live in `alloc`,
//! the ref discipline in `refs`, and the deep copy in `own`.

use rut_ir::types::TypeId;
use std::cell::Cell;
use std::rc::Rc;

mod alloc;
mod arena;
pub(crate) mod blocks;
pub(crate) mod cell;
pub mod map;
mod own;
mod refs;
mod slot;
pub(crate) mod store;
mod trap;

pub use arena::OpaqueRef;
pub(crate) use arena::{drop_block, release_ref_slot, Arena, ReleasePlan};
pub(crate) use blocks::{Blk, Blocks};

pub use cell::{ArrData, ArrKind, CellData, CellVal, Slots, StrVal, TraceFrame};
// `cell` is the unsafe sibling of `cell_of`; no site names it yet, but the
// heap keeps the pair as one accessor surface.
#[allow(unused_imports)]
pub(crate) use cell::{cell, cell_of};
pub(crate) use map::{KeyKind, KeyRef, KeyVal, MapTable};
pub use slot::Slot;
pub use store::HostPayload;
pub use trap::{Trap, TrapKind};

// ---- accounting (check BEFORE any write) ----

pub struct HeapAcct {
    pub used: Cell<u64>,
    /// high-water mark of `used` — never decreases,
    /// so a host can read the peak live-heap after a run
    pub peak: Cell<u64>,
    pub limit: Cell<Option<u64>>,
}

// ---- heap ----

pub struct Heap {
    acct: Rc<HeapAcct>,
    arena: Rc<Arena>,
}

pub(super) const CELL_OVERHEAD: u64 = 24; // header + Rc box approximation

/// The weak side cell's opaque payload (the `builtin::weak_new`
/// rows' box): the referent's raw slot word, UNRETAINED, plus the
/// referent's own runtime type so `weak_upgrade` seals the recovery box
/// under it. Referent death nulls `referent` through the arena's weak
/// list (shared `&` access) — `Cell` is the interior mutability that
/// makes the deterministic death observable.
pub struct WeakBox {
    pub(crate) referent: Cell<Slot>,
    pub(crate) val_ty: TypeId,
}

impl Heap {
    pub(crate) fn new(
        limit: Option<u64>,
        plan: ReleasePlan,
        disposal_impls: Vec<Vec<Option<u32>>>,
    ) -> Heap {
        Heap {
            acct: Rc::new(HeapAcct {
                used: Cell::new(0),
                peak: Cell::new(0),
                limit: Cell::new(limit),
            }),
            arena: Rc::new(Arena::new(Rc::new(plan), disposal_impls)),
        }
    }

    /// A two-`Rc` view over the same arena and budget — the release walk
    /// builds it to run a Host payload's finalize hook, so the hook sees
    /// a real `Heap` (alloc/release route into the SAME machine, never a
    /// copy; the enum-singleton map lives on the arena, shared by view).
    pub(crate) fn view(arena: &Rc<Arena>, acct: &Rc<HeapAcct>) -> Heap {
        Heap {
            acct: acct.clone(),
            arena: arena.clone(),
        }
    }

    /// Live opaque-store entries — the test-only leak probe: every
    /// living `Opaque` handle pins one entry, a settled machine reads 0.
    #[cfg(feature = "test-internal")]
    pub fn opaque_live(&self) -> usize {
        self.arena.store.live()
    }

    /// Set (`Some`) or clear (`None`) the heap budget — the test-only
    /// door beside `opaque_live`.
    #[cfg(feature = "test-internal")]
    pub fn set_limit(&self, bytes: Option<u64>) {
        self.acct.limit.set(bytes);
    }

    pub fn used_bytes(&self) -> u64 {
        self.acct.used.get()
    }
    /// High-water mark of `used_bytes` since the heap was created — the
    /// VM-heap peak (the probe/bencher reads this after a run).
    pub fn peak_bytes(&self) -> u64 {
        self.acct.peak.get()
    }

    /// Public growth accounting — array growth charges the budget
    /// before the write; never refunded on shrink (v1 overcounts rather
    /// than undercounts).
    pub fn charge_public(&self, bytes: u64) -> Result<(), Trap> {
        self.charge(bytes)
    }

    pub(super) fn charge(&self, bytes: u64) -> Result<(), Trap> {
        let a = &*self.acct;
        let next = a.used.get() + bytes;
        if let Some(l) = a.limit.get() {
            if next > l {
                return Err(Trap::new(
                    TrapKind::OutOfMemory,
                    format!("heap budget exceeded: {next} > {l} bytes"),
                ));
            }
        }
        a.used.set(next);
        if next > a.peak.get() {
            a.peak.set(next);
        }
        Ok(())
    }

    /// The block store an array push hands to `ArrData::push` after
    /// [`Heap::array_reserve`] has guaranteed room.
    #[inline]
    pub(crate) fn blocks(&self) -> &Blocks {
        &self.arena.blocks
    }
}
