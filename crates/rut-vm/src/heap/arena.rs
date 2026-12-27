//! The self-managed cell arena (the VM heap: `docs/src/reference/vm-heap.md`).
//!
//! `heap.rs` used to mint every cell as its own `Rc<CellVal>`. This module
//! replaces that allocator: cells are carved from fixed-size chunks and a
//! freed slot returns to a free list. The handle stays a stable
//! `*const CellVal`, so `Slot` and `cell_of` are unchanged; references are
//! counted intrusively on the cell (`CellVal::refs`).
//!
//! `OpaqueRef` is the host-facing handle: it owns one arena
//! reference and holds the shared arena, so it can outlive the `Vm`.

use super::future::{Listener, Source};
use super::store::{self, OpaqueEntry, Store};
use super::{blocks::Blocks, CellData, CellVal, Heap, HeapAcct, Slot, Trap, TrapKind, WeakBox};
use rut_ir::program::Func;
use rut_ir::types::{TyKind, TypeId, TypeTable};
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::mem::MaybeUninit;
use std::rc::Rc;

const ARENA_CHUNK: usize = 1024;

/// What a dying cell must release with itself ("fields are
/// then released in declaration order (recursively)"). Precomputed from
/// the program's type table + func signatures so the release path — a
/// free fn with no VM access — can walk a cell's ref-typed children
/// without touching tag bytes or per-op type lookups.
pub(crate) struct ReleasePlan {
    /// per type row: is a value of the type a cell handle — flat, one
    /// entry per table row: `is_ref[ty.as_bits()]`
    is_ref: Vec<bool>,
    /// per record type row: indices of ref-typed fields — flat like
    /// `is_ref`: `record_refs[ty.as_bits()]` → field indices
    record_refs: Vec<Vec<u16>>,
    /// per func: are its captured slots cell handles
    closure_capture_ref: Vec<Vec<bool>>,
    /// per type row: does a `Future` cell of the type answer a
    /// reference-charged `answer` — flat like `is_ref`:
    /// `future_answer_ref[ty.as_bits()]`
    future_answer_ref: Vec<bool>,
}

impl ReleasePlan {
    pub(crate) fn build(types: &TypeTable, funcs: &[Func]) -> ReleasePlan {
        let is_ref: Vec<bool> = types
            .rows
            .iter()
            .enumerate()
            .map(|(i, _)| types.is_ref(TypeId::from_bits(i as u32)))
            .collect();
        let of = |t: &TypeId| is_ref[t.as_bits() as usize];
        let record_refs: Vec<Vec<u16>> = types
            .rows
            .iter()
            .enumerate()
            .map(|(i, _)| match types.kind(TypeId::from_bits(i as u32)) {
                // record cells
                TyKind::Struct { fields } => fields
                    .iter()
                    .enumerate()
                    .filter(|(_, f)| of(&f.ty))
                    .map(|(i, _)| i as u16)
                    .collect(),
                // `?T`: the one payload slot dies with the nullable
                TyKind::Opt { elem } => {
                    if of(elem) {
                        vec![0]
                    } else {
                        Vec::new()
                    }
                }
                _ => Vec::new(),
            })
            .collect();
        let closure_capture_ref = funcs
            .iter()
            .map(|f| match f {
                Func::Rut(f) => f.params.iter().map(of).collect(),
                Func::Host(h) => h.params.iter().map(of).collect(),
            })
            .collect();
        let future_answer_ref: Vec<bool> = types
            .rows
            .iter()
            .enumerate()
            .map(|(i, _)| match types.kind(TypeId::from_bits(i as u32)) {
                TyKind::Future { elem } => of(elem),
                _ => false,
            })
            .collect();
        ReleasePlan {
            is_ref,
            record_refs,
            closure_capture_ref,
            future_answer_ref,
        }
    }

    /// The per-type `is_ref` answer — one row per type id,
    /// direct-indexed: the compiler never mints an id past the table,
    /// so a violated id panics (there is no `false` to read past it).
    pub(crate) fn is_ref(&self, ty: TypeId) -> bool {
        self.is_ref[ty.as_bits() as usize]
    }
}

/// Chunked cell storage with a free list. Pointers into a chunk are stable,
/// so a `Slot` can hold a raw `*const CellVal` for the cell's lifetime.
pub(crate) struct Arena {
    free: RefCell<Vec<*mut CellVal>>,
    chunks: RefCell<Vec<Box<[MaybeUninit<CellVal>; ARENA_CHUNK]>>>,
    /// slots used in the last chunk
    bump: Cell<usize>,
    /// which of a dying cell's children die with it
    pub(crate) plan: Rc<ReleasePlan>,
    /// the VM-owned block store: variable-size cell payloads.
    /// Living here — not on `Heap` — because the release path (a free fn
    /// holding only `&Arena`) is what frees a cell's blocks, and because
    /// `OpaqueRef` keeps the arena (hence the store) alive for cells that
    /// outlive the `Vm`.
    pub(crate) blocks: Blocks,
    /// enum member singletons — VM-owned state living on
    /// the arena so a `Heap` is a cheap two-`Rc` view (`Heap::view`),
    /// which the release walk builds to run a Host payload's finalize.
    pub(crate) singletons: RefCell<HashMap<(TypeId, u32), *const CellVal>>,
    /// per-type `dispose` func ids (the `Disposal` contract): installed
    /// at program load from the program's rows, flat — one entry per
    /// type row: `disposal_impls[ty.as_bits()]`. The release path (a
    /// free fn holding only `&Arena`) reads it at strong-count zero.
    pub(crate) disposal_impls: Vec<Option<u32>>,
    /// cells whose `dispose` is queued or has run: `(pinned cell,
    /// func id)`. The interpreter drains these at call boundaries and
    /// releases the pin after the call; LIFO — same-frame disposals
    /// fire in reverse binding order.
    pending_drops: RefCell<Vec<(*const CellVal, u32)>>,
    /// cell addresses whose disposal is armed (queued or done) — the
    /// pin's post-`dispose` release must not re-queue (the old drop-fn
    /// map's take-on-read semantics, per-cell). The pin keeps the
    /// address from being reused while the marker lives.
    disposal_armed: RefCell<HashSet<usize>>,
    /// weak-reference lists: referent slot word -> the
    /// WeakBox cells holding an unretained word to it. Lazy, uncharged
    /// engine bookkeeping living on the arena (the same two-`Rc` view
    /// argument). Referent death nulls every box in its list BEFORE
    /// anything that runs user code; box death unregisters itself. Keyed
    /// by the full slot word (tagged for store entries).
    weak_lists: RefCell<HashMap<usize, Vec<*const CellVal>>>,
    /// the Opaque store (nmap-hostvals P2): the ONE home of every rut
    /// `opaque` value — a slab of two-kind entries + free list, rc and
    /// borrow guards on the entry. Same lifetime argument as `blocks`:
    /// `OpaqueRef` keeps the arena (hence the store) alive while a host
    /// holds a box across calls.
    pub(crate) store: Store,
}

impl Arena {
    pub(crate) fn new(plan: Rc<ReleasePlan>, disposal_impls: Vec<Option<u32>>) -> Arena {
        Arena {
            free: RefCell::new(Vec::new()),
            chunks: RefCell::new(Vec::new()),
            bump: Cell::new(ARENA_CHUNK),
            plan,
            disposal_impls,
            pending_drops: RefCell::new(Vec::new()),
            disposal_armed: RefCell::new(HashSet::new()),
            blocks: Blocks::new(),
            singletons: RefCell::new(HashMap::new()),
            weak_lists: RefCell::new(HashMap::new()),
            store: Store::new(),
        }
    }

    /// The dispose func id for a cell type, if its type implements
    /// `Disposal` — the per-type rows installed at program load.
    pub(crate) fn disposal_of(&self, ty: TypeId) -> Option<u32> {
        self.disposal_impls
            .get(ty.as_bits() as usize)
            .copied()
            .flatten()
    }

    /// Arm a cell's disposal: its `dispose` is queued (or has run) —
    /// the next release-to-zero proceeds straight to teardown.
    pub(crate) fn arm_disposal(&self, key: usize) {
        self.disposal_armed.borrow_mut().insert(key);
    }

    /// Consume the armed marker (the post-`dispose` release): `true`
    /// when the cell's disposal had been armed.
    pub(crate) fn take_armed_disposal(&self, key: usize) -> bool {
        self.disposal_armed.borrow_mut().remove(&key)
    }

    /// Take a cell off the disposal queue: (pinned cell pointer, dispose
    /// func id). The caller owns the pin — run `dispose(cell, cx)` and
    /// release the pin afterwards.
    pub(crate) fn take_pending_dispose(&self) -> Option<(*const CellVal, u32)> {
        self.pending_drops.borrow_mut().pop()
    }

    /// Register a fresh WeakBox into its referent's weak list.
    /// `word` is the referent's full slot word.
    pub(crate) fn weak_register(&self, word: usize, box_cell: *const CellVal) {
        self.weak_lists
            .borrow_mut()
            .entry(word)
            .or_default()
            .push(box_cell);
    }

    /// Referent death: null every `WeakBox` in the referent's
    /// list and drop the entry. Runs BEFORE any payload teardown and
    /// everything that runs user code — a `dispose` body that calls
    /// `upgrade()` sees `nil`, deterministically, no window.
    pub(crate) fn weak_null_list(&self, word: usize) {
        if let Some(boxes) = self.weak_lists.borrow_mut().remove(&word) {
            for b in boxes {
                // a weak side cell is an Opaque store entry (the
                // `builtin::weak_new` payload); its referent is the
                // interior-mutable word the upgrade reads
                let Some(entry) = store::store_entry(Slot { r: b }) else {
                    continue;
                };
                let store::OpaqueEntry::Host(h) = &entry.e else {
                    continue;
                };
                if let Some(w) = h.payload.downcast_ref::<WeakBox>() {
                    w.referent.set(Slot::null());
                }
            }
        }
    }

    /// Box death: a dying WeakBox removes itself from its
    /// referent's list (no-op when already dead — the list entry is
    /// gone). Keeps the later nulling walk off freed cells.
    pub(crate) fn weak_unregister(&self, word: usize, box_cell: *const CellVal) {
        let mut lists = self.weak_lists.borrow_mut();
        if let Some(v) = lists.get_mut(&word) {
            if let Some(i) = v.iter().position(|&b| b == box_cell) {
                v.swap_remove(i);
            }
            if v.is_empty() {
                lists.remove(&word);
            }
        }
    }

    /// Hand out a slot (free list first, then bump within the last chunk).
    pub(crate) fn alloc_slot(&self) -> *mut CellVal {
        if let Some(p) = self.free.borrow_mut().pop() {
            return p;
        }
        let mut chunks = self.chunks.borrow_mut();
        let mut bump = self.bump.get();
        if bump >= ARENA_CHUNK {
            chunks.push(Box::new([const { MaybeUninit::uninit() }; ARENA_CHUNK]));
            bump = 0;
        }
        let idx = chunks.len() - 1;
        let p = unsafe { (chunks[idx].as_mut_ptr() as *mut CellVal).add(bump) };
        self.bump.set(bump + 1);
        p
    }
}

impl Drop for Arena {
    fn drop(&mut self) {
        // drop every initialised cell that is not already on the free list
        // (frees its `String`/`Vec` payload); recycled slots are uninitialised
        let free: HashSet<*mut CellVal> = self.free.borrow().iter().copied().collect();
        let chunks = self.chunks.borrow();
        if !chunks.is_empty() {
            let total = (chunks.len() - 1) * ARENA_CHUNK + self.bump.get();
            for (ci, chunk) in chunks.iter().enumerate() {
                let base = chunk.as_ptr() as *mut CellVal;
                for i in 0..ARENA_CHUNK {
                    if ci * ARENA_CHUNK + i >= total {
                        break;
                    }
                    let p = unsafe { base.add(i) };
                    if !free.contains(&p) {
                        // free the cell's payload block(s) first — freeing needs
                        // the &Arena that Drop glue would not have (same rule as
                        // the release path below)
                        let cell = unsafe { &mut *p };
                        match &mut cell.data {
                            CellData::Str(sv) => {
                                let block = sv.blk.block;
                                if self.blocks.release(block) {
                                    self.blocks.free(block);
                                }
                            }
                            CellData::Array { items, .. } => {
                                let block = items.borrow().blk.block;
                                if self.blocks.release(block) {
                                    self.blocks.free(block);
                                }
                            }
                            _ => {}
                        }
                        unsafe { std::ptr::drop_in_place(p) };
                    }
                }
            }
        }
        // the Opaque store's own teardown: entries still live here had no
        // legal owner (an `OpaqueRef` would have kept this arena alive) —
        // they are the trap-torn-frame survivors, and their payload
        // `Box`es drop here. The debug balance check rides with it.
        self.store.teardown();
    }
}

/// One reference gone. At rc-0 the cell dies — and its ref-typed children
/// die with it: `release_cell` collects them and recurses,
/// so a record's `str`/`Opaque`/vec fields no longer pin their children
/// until VM end. A store slot (the tagged word, nmap-hostvals P2) routes
/// to the entry's own rc (`release_entry`) — the same law, new home.
#[inline(always)]
pub(crate) fn release_ref_slot(arena: &Rc<Arena>, acct: &Rc<HeapAcct>, s: Slot) {
    let p = unsafe { s.r };
    if p.is_null() {
        return;
    }
    if store::is_entry(s) {
        unsafe {
            let e = store::untag_entry(p);
            let c = &*e;
            let n = c.refs.get();
            if n <= 1 {
                // weak nulling first: an opaque box's death
                // nulls its weak list before the pin check and before
                // `release_entry`'s finalize — nothing that runs user
                // code observes a live weak to a dying entry
                arena.weak_null_list(p as usize);
                // No disposal pin here: a store entry is an engine box
                // (never a `Disposal` impl target — those are user
                // record cells). A Rut entry HOLDING a record releases
                // the held slot below, and that release lands in the
                // cell arm's disposal check.
                release_entry(arena, acct, e);
            } else {
                c.refs.set(n - 1);
            }
        }
        return;
    }
    unsafe {
        let c = &*p;
        let n = c.refs.get();
        if n == u32::MAX {
            return; // immortal singleton
        }
        if n <= 1 {
            // weak nulling first: the referent's boxes go
            // dead before dispose/user code can run
            arena.weak_null_list(p as usize);
            // Disposal: a type with an `impl ..: Disposal` pins the cell
            // (refs stay 1) and queues `(cell, dispose func id)`; the
            // interpreter runs `dispose(self, cx)` at the next call
            // boundary and releases the pin afterwards. The armed marker
            // makes that post-dispose release fall through to teardown —
            // one dispose per cell death.
            if let Some(fid) = arena.disposal_of(c.ty) {
                if !arena.take_armed_disposal(p as usize) {
                    arena.arm_disposal(p as usize);
                    c.refs.set(1);
                    arena.pending_drops.borrow_mut().push((p, fid));
                    return;
                }
            }
            release_cell(arena, acct, p as *mut CellVal);
        } else {
            c.refs.set(n - 1);
        }
    }
}

/// The cell's ref-typed child slots, in declaration order. The slots are
/// copied out, not taken — the parent is dead memory the moment
/// `drop_in_place` runs, and `Slots`/`Packed` have no drop glue of their
/// own, so nothing double-releases.
#[inline(always)]
unsafe fn collect_ref_children(c: &CellVal, plan: &ReleasePlan) -> Vec<Slot> {
    let mut out = Vec::new();
    match &c.data {
        CellData::Record { fields } => {
            let fb = fields.borrow();
            for &i in &plan.record_refs[c.ty.as_bits() as usize] {
                if let Some(s) = fb.get(i as usize) {
                    out.push(s);
                }
            }
        }
        CellData::Array { elem, items } => {
            // the ELEMENT type decides: a `Vec<str>`'s slots are cell handles
            // (slot-width elements). Handles are COPIED out — the block is
            // freed by the caller right after. The primitive-optional store
            // (`ArrKind::Opt`) holds raw payloads + nil tags — no handles —
            // so it contributes no children (reading its bytes as slots
            // would hand raw payload bits to the release walk).
            let d = items.borrow();
            if !matches!(d.kind, crate::heap::ArrKind::Opt(_)) && plan.is_ref(*elem) {
                out.extend(d.to_slots());
            }
        }
        // a user box stores the inner handle — its release is the box's
        // own (box death drops the boxed value's reference).
        // That anchor cell is GONE at P2 (the rut-value box lives as a
        // store entry now — `release_entry` walks its held slot); a rut
        // `opaque` in a record field / array element is a store slot and
        // routes through `release_ref_slot`'s entry path by its tag.
        // every stored `?V` box is a rut cell the map retains; keys are
        // pure Rust data and drop with the table itself
        CellData::Map { table, .. } => out.extend(table.borrow().values()),
        CellData::Closure { func, captures } => {
            if let Some(flags) = plan.closure_capture_ref.get(*func as usize) {
                for (&cap, &is_ref) in captures.iter().zip(flags.iter()) {
                    if is_ref {
                        out.push(cap);
                    }
                }
            }
        }
        // the future cell: the body thunk, the answer (iff
        // reference-charged), a host source's state box, a race's
        // children, and every race listener slot die with the cell
        CellData::Future(f) => {
            let fc = f.borrow();
            if !unsafe { fc.body.r.is_null() } {
                out.push(fc.body);
            }
            if !unsafe { fc.answer.r.is_null() } && plan.future_answer_ref[c.ty.as_bits() as usize]
            {
                out.push(fc.answer);
            }
            match &fc.source {
                Some(Source::Host { cell, .. }) => {
                    if !unsafe { cell.r.is_null() } {
                        out.push(*cell);
                    }
                }
                Some(Source::Race { children, .. }) => out.extend(children.iter().copied()),
                _ => {}
            }
            for l in &fc.listeners {
                if let Listener::Race(s) = l {
                    if !unsafe { s.r.is_null() } {
                        out.push(*s);
                    }
                }
            }
        }
        // a trace cell's frames are plain (func, pc) words, never handles
        CellData::Enum { .. } | CellData::Str(_) => {}
    }
    out
}

/// Release one reference to a block; at the last reference refund the
/// block's charge and free the block. The one block-death door for live
/// cells (`Arena::drop` releases and frees without the refund).
#[inline]
pub(crate) fn drop_block(arena: &Rc<Arena>, acct: &Rc<HeapAcct>, block: *mut u8) {
    if arena.blocks.release(block) {
        let bytes = arena.blocks.cap_of(block) as u64;
        acct.used.set(acct.used.get().saturating_sub(bytes));
        arena.blocks.free(block);
    }
}

/// Drop a cell whose strong count reached zero: refund its accounting,
/// release its ref-typed children (see `collect_ref_children`), run its
/// destructor, and recycle the slot.
#[inline(always)]
pub(crate) fn release_cell(arena: &Rc<Arena>, acct: &Rc<HeapAcct>, p: *mut CellVal) {
    // children are collected first and released after the parent is
    // freed, so a release cascade can never observe the dying cell.
    // Childless kinds (the churn case: strs, singletons) never build
    // the child vec at all.
    // box death: a WeakBox is an Opaque store entry now, so its
    // unregister rides `release_entry` (the tagged word's walk) — a cell
    // never carries weak state.
    let children = unsafe {
        match (*p).data {
            CellData::Str(_) | CellData::Enum { .. } => None,
            _ => Some(collect_ref_children(&*p, &arena.plan)),
        }
    };
    unsafe {
        // payload blocks die with the cell, explicitly — freeing needs the
        // &Arena this walk holds (payloads carry no Drop glue). Children
        // were collected above, so a ref-typed array's handles are already
        // out before its block goes.
        match &mut (*p).data {
            CellData::Str(sv) => drop_block(arena, acct, sv.blk.block),
            CellData::Array { items, .. } => drop_block(arena, acct, items.borrow().blk.block),
            _ => {}
        }
        let bytes = (*p).bytes as u64;
        acct.used.set(acct.used.get().saturating_sub(bytes));
        std::ptr::drop_in_place(p);
    }
    arena.free.borrow_mut().push(p);
    if let Some(children) = children {
        for s in children {
            release_ref_slot(arena, acct, s);
        }
    }
}

/// Drop a store entry whose rc reached zero (nmap-hostvals P2): the
/// payload is taken out first (the dying entry is dead memory the moment
/// the slot is recycled), the charge refunded, the slot freed — and only
/// THEN the nested work, the record-field pattern: the
/// Host payload's `finalize` hook runs before the Box's own Drop; a Rut
/// entry's held slot releases through the same walk (an entry holding a
/// rut record recurses through it).
#[inline(always)]
pub(crate) fn release_entry(arena: &Rc<Arena>, acct: &Rc<HeapAcct>, p: *mut store::EntryCell) {
    debug_assert_eq!(
        unsafe { (*p).borrows.get() },
        0,
        "entry death under a live borrow — a with_mut view holds an rc"
    );
    let taken = unsafe {
        std::mem::replace(
            &mut (*p).e,
            OpaqueEntry::Rut(store::RutOpaque {
                slot: Slot::null(),
                val_ty: TypeId::from_bits(0),
            }),
        )
    };
    let bytes = unsafe { (*p).bytes } as u64;
    arena.store.note_death(p, bytes);
    acct.used.set(acct.used.get().saturating_sub(bytes));
    match taken {
        OpaqueEntry::Host(h) => {
            // a dying weak side cell removes itself from its referent's
            // list first — the later nulling walk must never touch a
            // freed entry
            if let Some(w) = h.payload.downcast_ref::<WeakBox>() {
                let word = w.referent.get();
                if unsafe { !word.r.is_null() } {
                    arena.weak_unregister(unsafe { word.r } as usize, store::tag_entry(p));
                }
            }
            // the finalize hook first (§0.8 i), the Box's own Drop second;
            // the hook allocates/releases through a two-Rc `Heap` view —
            // the same arena and budget, never a second machine
            if let (Some(f), mut host) = (h.finalize, h) {
                let heap = Heap::view(arena, acct);
                f(host.payload.as_mut(), &heap);
                drop(host);
            }
        }
        OpaqueEntry::Rut(r) => {
            // the held value cell dies with the entry (a prim payload is
            // raw bits — nothing to release; the plan's is_ref table knows)
            if arena.plan.is_ref(r.val_ty) {
                release_ref_slot(arena, acct, r.slot);
            }
        }
    }
}

/// A host-held `Opaque` handle (re-based on the Opaque store
/// at nmap-hostvals P2): owns one store-entry reference. `ptr` is the
/// TAGGED slot word — the same word a rut `opaque` slot carries — so the
/// handle round-trips through `Slot` and the generic rc web routes it.
pub struct OpaqueRef {
    arena: Rc<Arena>,
    acct: Rc<HeapAcct>,
    ptr: *const CellVal,
}

impl OpaqueRef {
    /// The tagged slot word (build a `Slot` from it directly). Only the
    /// tag-aware accessors may deref it — see `heap::store`.
    pub fn ptr(&self) -> *const CellVal {
        self.ptr
    }
    /// The untagged slab pointer — the crate's own entry accessors only.
    pub(crate) fn entry_ptr(&self) -> *mut store::EntryCell {
        store::untag_entry(self.ptr)
    }
    unsafe fn bump(ptr: *const CellVal) {
        let c = unsafe { &*store::untag_entry(ptr) };
        c.refs.set(c.refs.get().saturating_add(1));
    }
    /// Wrap a tagged slot word, retaining once (the caller transfers
    /// ownership).
    pub(crate) fn new(arena: &Rc<Arena>, acct: &Rc<HeapAcct>, ptr: *const CellVal) -> OpaqueRef {
        debug_assert!(
            store::is_entry(Slot { r: ptr }),
            "opaque_handle on a non-store slot"
        );
        unsafe { Self::bump(ptr) };
        OpaqueRef {
            arena: arena.clone(),
            acct: acct.clone(),
            ptr,
        }
    }

    /// Wrap an entry JUST minted (`refs` == 1): the handle takes over the
    /// mint reference instead of adding one. `Opaque::alloc` and the
    /// host-fn return path use this — mint, then hand straight to the
    /// boundary — so the box's first crossing owns exactly one reference.
    pub(crate) fn owning(arena: &Rc<Arena>, acct: &Rc<HeapAcct>, ptr: *const CellVal) -> OpaqueRef {
        OpaqueRef {
            arena: arena.clone(),
            acct: acct.clone(),
            ptr,
        }
    }

    /// Exclusive borrow of a host payload for the closure's duration —
    /// the BORROW_MUT-guarded reach that `Opaque::with_mut` and the
    /// engine's host-future poll ride. A re-entrant borrow of the same
    /// box traps instead of aliasing.
    pub fn with_host_mut<R>(&self, f: impl FnOnce(&mut dyn Any) -> R) -> Result<R, Trap> {
        let cell = unsafe { &mut *self.entry_ptr() };
        let OpaqueEntry::Host(host) = &mut cell.e else {
            return Err(Trap::new(
                TrapKind::Invalid,
                "the box holds a rut value, not a host payload",
            ));
        };
        if cell.borrows.get() != 0 {
            return Err(Trap::new(
                TrapKind::Invalid,
                "host box is borrowed by an outer host call",
            ));
        }
        cell.borrows.set(store::BORROW_MUT);
        let out = f(&mut *host.payload);
        cell.borrows.set(0);
        Ok(out)
    }
}

impl Clone for OpaqueRef {
    fn clone(&self) -> Self {
        unsafe { Self::bump(self.ptr) };
        OpaqueRef {
            arena: self.arena.clone(),
            acct: self.acct.clone(),
            ptr: self.ptr,
        }
    }
}

impl Drop for OpaqueRef {
    fn drop(&mut self) {
        release_ref_slot(&self.arena, &self.acct, Slot { r: self.ptr });
    }
}

impl PartialEq for OpaqueRef {
    fn eq(&self, other: &Self) -> bool {
        self.ptr == other.ptr
    }
}

impl std::fmt::Debug for OpaqueRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Opaque(<cell>)")
    }
}
