//! The RC heap: everything except primitives is a heap cell
//! (full semantics: `docs/src/reference/rc-heap.md`);
//! strong count 0 ⇒ immediate destruction; no collector. v1 implementation:
//! cells are `Rc<CellVal>` with *manual* retain/release at the Slot level
//! (the compiler emits ref-aware ops — §5), riding Rust's allocator with
//! byte accounting and pre-alloc budget checks (the self-managed
//! arena is a later milestone; the observable contract — deterministic
//! destruction, identity, `Trap::OutOfMemory` before any write — holds).

use rut_core::types::{PrimTy, TyKind, TypeId, TypeTable};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

mod arena;
pub(crate) mod blocks;
mod cell;
pub mod map;
mod slot;
pub(crate) mod store;
mod trap;
mod value;

pub use arena::OpaqueRef;
pub(crate) use arena::{release_ref_slot, Arena, ReleasePlan};
pub(crate) use blocks::Blocks;

pub use cell::{ArrData, ArrKind, CellData, CellVal, Slots, StrVal, TraceFrame};
// `cell` is the unsafe sibling of `cell_of`; no site names it yet, but the
// heap keeps the pair as one accessor surface.
#[allow(unused_imports)]
pub(crate) use cell::{cell, cell_of};
pub(crate) use map::{KeyKind, KeyRef, KeyVal, MapTable};
pub use slot::Slot;
pub use store::HostPayload;
pub use trap::{Trap, TrapKind};
pub use value::Value;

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

const CELL_OVERHEAD: u64 = 24; // header + Rc box approximation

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
        disposal_impls: Vec<Option<u32>>,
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

    /// The Opaque store (tests probe the live-entry count).
    #[cfg(test)]
    pub(crate) fn arena_store(&self) -> &crate::heap::store::Store {
        &self.arena.store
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

    fn charge(&self, bytes: u64) -> Result<(), Trap> {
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

    fn mint(&self, ty: TypeId, data: CellData, payload_bytes: u64) -> Result<Slot, Trap> {
        let bytes = CELL_OVERHEAD + payload_bytes;
        self.charge(bytes)?;
        let cell = CellVal {
            ty,
            data,
            refs: Cell::new(1),
            bytes: bytes.min(u32::MAX as u64) as u32,
        };
        let p = self.arena.alloc_slot();
        unsafe { p.write(cell) };
        Ok(Slot {
            r: p as *const CellVal,
        })
    }

    /// A `str` cell from owned text — the boundary path (literals at load,
    /// `render`, `own`, host values). The octets move in; `String` is only
    /// the caller's spelling of "these bytes are valid UTF-8".
    pub fn alloc_str(&self, s: String) -> Result<Slot, Trap> {
        self.alloc_str_bytes(s.into_bytes())
    }

    /// A `str` cell from raw octets — the internal assembly path
    /// (`Concat`, `StrJoin`). The bytes must be valid UTF-8; every caller
    /// builds them out of other valid UTF-8 cells, which is what keeps the
    /// invariant.
    pub fn alloc_str_bytes(&self, bytes: Vec<u8>) -> Result<Slot, Trap> {
        let n = bytes.len() as u64;
        let ascii = bytes.is_ascii();
        let block = self.arena.blocks.alloc(bytes.len());
        let cap = self.arena.blocks.cap_of(block) as u32;
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), block, bytes.len()) };
        self.mint(
            rut_core::types::TY_STR,
            CellData::Str(StrVal {
                block,
                len: bytes.len() as u32,
                cap,
                ascii,
            }),
            n,
        )
    }

    /// An array window: `len` elements of `parent`'s run
    /// at element offset `off`, retained. O(1) — no elements move; the
    /// view cell charges only its own header. Writes through the window
    /// hit the parent (the `*T` aliasing law).
    pub fn alloc_arr_view(&self, parent: Slot, off: u32, len: u32) -> Result<Slot, Trap> {
        self.retain(parent);
        let ty = cell_of(parent).ty;
        let r = self.mint(
            ty,
            CellData::ArrView { parent, off, len },
            CELL_OVERHEAD + 8,
        );
        match r {
            Ok(s) => Ok(s),
            Err(e) => {
                // the charge failed — give the retain back
                self.release(parent);
                Err(e)
            }
        }
    }

    /// A one-codepoint `str` cell from a `u32` codepoint — the
    /// `str.from_code(n)` / `{c}` f-string mint (the char exorcism: the
    /// codepoint rides a plain u32; the repr is unchanged — a 1-codepoint
    /// STR cell, as it always was). UTF-8 encodes straight into the block;
    /// no intermediate `String` ever exists. An out-of-range codepoint
    /// renders U+FFFD, lossy like `bytes.decode`.
    pub fn alloc_char(&self, code: u32) -> Result<Slot, Trap> {
        let c = char::from_u32(code).unwrap_or('\u{FFFD}');
        let mut buf = [0u8; 4];
        let s = c.encode_utf8(&mut buf);
        let n = s.len() as u64;
        let block = self.arena.blocks.alloc(s.len());
        let cap = self.arena.blocks.cap_of(block) as u32;
        unsafe { std::ptr::copy_nonoverlapping(s.as_ptr(), block, s.len()) };
        self.mint(
            rut_core::types::TY_STR,
            CellData::Str(StrVal {
                block,
                len: s.len() as u32,
                cap,
                ascii: c.is_ascii(),
            }),
            n,
        )
    }

    /// A str slice view: `len` octets of `parent`'s block at
    /// `off`, retained. O(1) — no octets move. The view cell itself is
    /// tiny and accounted (`CELL_OVERHEAD` + fields); the parent's bytes
    /// stay alive as long as any view does.
    pub fn alloc_str_view(
        &self,
        parent: Slot,
        off: u32,
        len: u32,
        ascii: bool,
    ) -> Result<Slot, Trap> {
        self.retain(parent);
        let r = self.mint(
            rut_core::types::TY_STR,
            CellData::StrView {
                parent,
                off,
                len,
                ascii,
            },
            CELL_OVERHEAD + 8,
        );
        match r {
            Ok(s) => Ok(s),
            Err(e) => {
                // the charge failed — give the retain back
                self.release(parent);
                Err(e)
            }
        }
    }

    /// Append `extra` to a `Str` cell **in place**. The caller must
    /// guarantee the cell is uniquely owned (`rc == 1`): no other slot
    /// aliases it, so mutating behind the shared handle is sound. Growth
    /// is geometric and struct-rounded inside the block store — appending
    /// one byte at a time touches the allocator O(log n) times, which is
    /// what keeps an accumulator loop like `bytes_decode`'s `out = out + c`
    /// linear instead of copying the whole prefix every step. The charge
    /// is the capacity the cell actually holds; a failed charge leaves the
    /// text untouched (only spare capacity was reserved).
    /// Reserve room for `extra` more octets in a `Str` cell — one growth
    /// decision covering a whole multi-part append (the concat fast path).
    #[inline]
    pub fn reserve_append(&self, s: Slot, extra: usize) -> Result<(), Trap> {
        let p = unsafe { s.r } as *mut CellVal;
        if !matches!(unsafe { &(*p).data }, CellData::Str(_)) {
            return Err(Trap::new(TrapKind::Invalid, "reserve_append on non-str"));
        }
        unsafe {
            let cell = &mut *p;
            let CellData::Str(v) = &mut cell.data else {
                unreachable!()
            };
            let need = v.len as usize + extra;
            if need > v.cap as usize {
                v.block = self.arena.blocks.grow(v.block, v.len as usize, need);
                v.cap = self.arena.blocks.cap_of(v.block) as u32;
                let new_bytes = (CELL_OVERHEAD + 8 + v.cap as u64).min(u32::MAX as u64) as u32;
                self.charge((new_bytes as u64).saturating_sub(cell.bytes as u64))?;
                cell.bytes = new_bytes;
            }
        }
        Ok(())
    }

    /// Reserve room for `need` elements in an array cell. A growable
    /// `[T]`'s push calls this BEFORE the element store: the block grows
    /// once, the capacity and the cell's accounted bytes update, and the
    /// charge is the delta over the old accounting. Never grows a view
    /// (the caller traps those before reaching here).
    #[inline]
    pub fn array_reserve(&self, s: Slot, need: usize) -> Result<(), Trap> {
        let p = unsafe { s.r } as *mut CellVal;
        if !matches!(unsafe { &(*p).data }, CellData::Array { .. }) {
            return Err(Trap::new(TrapKind::Invalid, "reserve on non-array"));
        }
        unsafe {
            let cell = &mut *p;
            let old_bytes = cell.bytes;
            let CellData::Array { items, .. } = &mut cell.data else {
                unreachable!()
            };
            let d = items.get_mut();
            if need <= d.cap as usize {
                return Ok(());
            }
            let w = d.kind.width();
            d.block = self
                .arena
                .blocks
                .grow(d.block, d.len as usize * w, need * w);
            d.cap = (self.arena.blocks.cap_of(d.block) / w) as u32;
            let new_bytes = (CELL_OVERHEAD + d.cap as u64 * w as u64).min(u32::MAX as u64) as u32;
            self.charge((new_bytes as u64).saturating_sub(old_bytes as u64))?;
            cell.bytes = new_bytes;
        }
        Ok(())
    }

    /// The block store an array push hands to `ArrData::push` after
    /// [`Heap::array_reserve`] has guaranteed room.
    #[inline]
    pub(crate) fn blocks(&self) -> &Blocks {
        &self.arena.blocks
    }

    #[inline]
    pub fn append_bytes(&self, s: Slot, extra: &[u8]) -> Result<(), Trap> {
        let p = unsafe { s.r } as *mut CellVal;
        if !matches!(unsafe { &(*p).data }, CellData::Str(_)) {
            return Err(Trap::new(TrapKind::Invalid, "append_bytes on non-str"));
        }
        unsafe {
            let cell = &mut *p;
            let CellData::Str(v) = &mut cell.data else {
                unreachable!()
            };
            let need = v.len as usize + extra.len();
            if need > v.cap as usize {
                v.block = self.arena.blocks.grow(v.block, v.len as usize, need);
                v.cap = self.arena.blocks.cap_of(v.block) as u32;
                let new_bytes = (CELL_OVERHEAD + 8 + v.cap as u64).min(u32::MAX as u64) as u32;
                self.charge((new_bytes as u64).saturating_sub(cell.bytes as u64))?;
                cell.bytes = new_bytes;
            }
            v.append(extra);
        }
        Ok(())
    }

    /// Immutable binary buffer — a `u8` array (the `bytes` type
    /// is an array of octets at the engine level).
    pub fn alloc_bytes(&self, b: Vec<u8>) -> Result<Slot, Trap> {
        let n = b.len() as u64;
        let block = self.arena.blocks.alloc(b.len());
        let cap = (self.arena.blocks.cap_of(block)) as u32;
        unsafe { std::ptr::copy_nonoverlapping(b.as_ptr(), block, b.len()) };
        let mut d = ArrData::new(ArrKind::U8, block, cap);
        d.len = b.len() as u32;
        self.mint(
            0,
            CellData::Array {
                elem: rut_core::types::TY_U8,
                items: RefCell::new(d),
            },
            n,
        )
    }

    /// A `CellData::Array` with `n` elements pre-filled with `default` — the
    /// `Array<T>(n)` / `bytes_zeroed` path. Builds the packed store at its
    /// final length in one allocation (no `Vec<Slot>` temporary).
    pub fn alloc_array_filled(
        &self,
        elem: TypeId,
        n: usize,
        default: Slot,
        table: &TypeTable,
    ) -> Result<Slot, Trap> {
        let kind = ArrKind::of(elem, table);
        let w = kind.width();
        let block = self.arena.blocks.alloc(w * n);
        let cap = (self.arena.blocks.cap_of(block) / w) as u32;
        let mut d = ArrData::new(kind, block, cap);
        // An all-zero default (nil, 0, 0.0, false, '\0') needs no
        // per-element push loop — but the block may be RECYCLED (the
        // free lists hand back dirty memory, blocks.rs), so the payload
        // is zeroed with one memset instead of trusted. Non-zero
        // defaults keep the push loop.
        if unsafe { default.i } == 0 {
            unsafe { std::ptr::write_bytes(block, 0, w * n) };
            d.len = n as u32;
        } else {
            for _ in 0..n {
                d.push(default, &self.arena.blocks);
            }
        }
        let bytes = (n as u64) * w as u64;
        self.mint(
            0,
            CellData::Array {
                elem,
                items: RefCell::new(d),
            },
            bytes,
        )
    }

    pub fn alloc_array(
        &self,
        elem: TypeId,
        items: Vec<Slot>,
        table: &TypeTable,
    ) -> Result<Slot, Trap> {
        let kind = ArrKind::of(elem, table);
        let w = kind.width();
        let n = items.len();
        let block = self.arena.blocks.alloc(w * n);
        let cap = (self.arena.blocks.cap_of(block) / w) as u32;
        let mut d = ArrData::new(kind, block, cap);
        if matches!(kind, ArrKind::Opt(_)) {
            // the primitive-optional store DECLINES the incoming references:
            // each element is encoded to raw payload + tag and the box it
            // arrived as is released (the literal's argv slots transferred
            // their reference to the array — the raw store cannot hold it)
            for s in items {
                d.push(s, &self.arena.blocks);
                if !unsafe { s.r.is_null() } {
                    self.release(s);
                }
            }
        } else {
            for s in items {
                d.push(s, &self.arena.blocks);
            }
        }
        let bytes = (n as u64) * w as u64;
        self.mint(
            0,
            CellData::Array {
                elem,
                items: RefCell::new(d),
            },
            bytes,
        )
    }

    /// The `map<K, V>` cell — the table's ONE heap home. `cap` is the
    /// table's reserve (`map::new`'s capacity hint); `val_ty = None` is
    /// the unit map. The charge is the shallow table (keys and entries
    /// are Rust-side data; the table's own growth is its business, the
    /// same shallow accounting a host payload box takes).
    pub fn alloc_map(
        &self,
        ty: TypeId,
        key_ty: TypeId,
        val_ty: Option<TypeId>,
        cap: i32,
    ) -> Result<Slot, Trap> {
        let kind = KeyKind::of_ty(key_ty)?;
        self.mint_map(ty, key_ty, val_ty, MapTable::new(kind, cap))
    }

    fn mint_map(
        &self,
        ty: TypeId,
        key_ty: TypeId,
        val_ty: Option<TypeId>,
        table: MapTable,
    ) -> Result<Slot, Trap> {
        self.mint(
            ty,
            CellData::Map {
                key_ty,
                val_ty,
                table: RefCell::new(Box::new(table)),
            },
            std::mem::size_of::<MapTable>() as u64,
        )
    }

    pub fn alloc_opt_value(&self, opt_ty: TypeId, raw: Slot) -> Result<Slot, Trap> {
        let c = self.alloc_record_zeroed(opt_ty, 1)?;
        if let CellData::Record { fields } = &cell_of(c).data {
            fields.borrow_mut().set(0, raw);
        }
        Ok(c)
    }

    pub fn alloc_record(&self, ty: TypeId, fields: Vec<Slot>) -> Result<Slot, Trap> {
        let n = fields.len() as u64;
        self.mint(
            ty,
            CellData::Record {
                fields: RefCell::new(Slots::from_vec(fields)),
            },
            n * 8,
        )
    }

    /// Record with `n` zeroed fields — the `Self { .. }` / record literal
    /// path (`Op::NewCell`), keeping small payloads inline.
    pub fn alloc_record_zeroed(&self, ty: TypeId, n: usize) -> Result<Slot, Trap> {
        self.mint(
            ty,
            CellData::Record {
                fields: RefCell::new(Slots::zeroed(n)),
            },
            n as u64 * 8,
        )
    }

    pub fn alloc_opaque(&self, val: Slot, val_ty: TypeId) -> Result<Slot, Trap> {
        // the box: a rut value held host-side as a Rut store
        // entry (nmap-hostvals P2) — the anchor cell is gone; the charge
        // matches the old anchor cell's, so the budget reads the same.
        let bytes = CELL_OVERHEAD + 8;
        self.charge(bytes)?;
        Ok(self.arena.store.insert(
            store::OpaqueEntry::Rut(store::RutOpaque { slot: val, val_ty }),
            bytes,
        ))
    }

    /// A host payload box: `val` — any `'static` Rust
    /// value — moves into a `Host` store entry behind an `Opaque`
    /// surface; the payload drops deterministically at rc-0, after its `finalize` hook when it opted into [`HostPayload`]
    /// (`finalize` carries the monomorphized hook; `None` = the no-op
    /// default, the plain-embedder mint). The entry accounts the
    /// payload's shallow `size_of::<T>()` — the same charge
    /// the old anchor cell made; interior allocations a `T` makes are
    /// the host's own business.
    pub fn alloc_host_box<T: 'static>(
        &self,
        val: T,
        finalize: Option<fn(&mut dyn std::any::Any, &Heap)>,
    ) -> Result<Slot, Trap> {
        let n = (std::mem::size_of::<T>() as u64).max(8);
        let bytes = CELL_OVERHEAD + n;
        self.charge(bytes)?;
        Ok(self.arena.store.insert(
            store::OpaqueEntry::Host(store::HostOpaque {
                payload: Box::new(val),
                type_name: std::any::type_name::<T>(),
                finalize,
            }),
            bytes,
        ))
    }

    pub fn alloc_closure(&self, func: u32, captures: Vec<Slot>) -> Result<Slot, Trap> {
        let n = captures.len() as u64;
        self.mint(0, CellData::Closure { func, captures }, n * 8)
    }

    /// A `Weak<T>` side cell — the `builtin::weak_new` payload: the
    /// referent's raw slot word (tagged for store entries), UNRETAINED
    /// (a weak never keeps its referent alive), plus the referent's
    /// runtime type (what `weak_upgrade` seals the recovery box under).
    /// `Cell` for interior mutability: referent death nulls every box in
    /// its weak list through shared `&` handles; null = dead.
    pub fn alloc_weak_box(&self, referent: Slot, val_ty: TypeId) -> Result<Slot, Trap> {
        let word = unsafe { referent.r };
        if word.is_null() {
            return Err(Trap::new(TrapKind::NilDeref, "weak on nil"));
        }
        let boxed = self.alloc_host_box(
            WeakBox {
                referent: Cell::new(referent),
                val_ty,
            },
            None,
        )?;
        self.arena.weak_register(word as usize, unsafe { boxed.r });
        Ok(boxed)
    }

    /// A `Weak` side cell's payload — `None` when the box is not one.
    pub fn weak_payload(&self, boxed: Slot) -> Option<&WeakBox> {
        let e = store::store_entry(boxed)?;
        let store::OpaqueEntry::Host(h) = &e.e else {
            return None;
        };
        h.payload.downcast_ref::<WeakBox>()
    }

    /// Enum member — the immortal singleton cell: the one
    /// place identity quietly behaves as value.
    pub fn enum_member(&self, ty: TypeId, member: u32) -> Result<Slot, Trap> {
        if let Some(p) = self.arena.singletons.borrow().get(&(ty, member)) {
            return Ok(Slot { r: *p });
        }
        // account once, never on drop — immortal
        self.charge(CELL_OVERHEAD + 8)?;
        let cell = CellVal {
            ty,
            data: CellData::Enum { member },
            refs: Cell::new(u32::MAX),
            bytes: 0,
        };
        let p = self.arena.alloc_slot();
        unsafe { p.write(cell) };
        self.arena
            .singletons
            .borrow_mut()
            .insert((ty, member), p as *const CellVal);
        Ok(Slot {
            r: p as *const CellVal,
        })
    }

    // ---- ref discipline ----

    /// rc += 1 (immortal singletons saturate at `u32::MAX`; store entries
    /// — the tagged words — carry their own rc on the entry).
    pub fn retain(&self, s: Slot) {
        let p = unsafe { s.r };
        if p.is_null() {
            return;
        }
        if store::is_entry(s) {
            unsafe {
                let c = &*store::untag_entry(p);
                c.refs.set(c.refs.get().saturating_add(1));
            }
            return;
        }
        unsafe {
            let c = &*p;
            c.refs.set(c.refs.get().saturating_add(1));
        }
    }

    /// rc -= 1; at zero the cell (or store entry — the tagged slot words)
    /// is dropped, its slot recycled, and its ref-typed children
    /// collected and released recursively.
    pub fn release(&self, s: Slot) {
        release_ref_slot(&self.arena, &self.acct, s);
    }

    /// Pop one queued `dispose` call: `(pinned cell, dispose func id)`.
    /// The caller runs `dispose(cell, cx)` with a fresh cx, then
    /// releases the pin.
    pub(crate) fn take_pending_dispose(&self) -> Option<(Slot, u32)> {
        self.arena
            .take_pending_dispose()
            .map(|(p, fid)| (Slot { r: p }, fid))
    }

    /// Build an owning host handle for an `Opaque` slot (retains once).
    pub fn opaque_handle(&self, p: *const CellVal) -> OpaqueRef {
        OpaqueRef::new(&self.arena, &self.acct, p)
    }

    /// The owning variant for a slot minted this instant:
    /// the handle takes over the mint reference instead of adding one, so
    /// `mint -> handle -> Value` accounts exactly one reference. The
    /// embedder equivalent of `Opaque::alloc` — for host fns that
    /// build a box from rut-shaped parts (`alloc_str`/`alloc_opaque`)
    /// and hand it straight back.
    pub fn opaque_handle_take(&self, p: *const CellVal) -> OpaqueRef {
        OpaqueRef::owning(&self.arena, &self.acct, p)
    }

    /// Clone a value deeply (`own(x)`): shallow for handles —
    /// primitive fields copied, handle fields shared.
    pub fn own(&self, s: Slot, ty: TypeId, table: &TypeTable) -> Result<Slot, Trap> {
        match table.kind(ty).clone() {
            // handles: the slot IS the value (the async future's frame
            // record is shared, never copied — one future, one state)
            TyKind::Prim(_) | TyKind::Nil | TyKind::Fn { .. } | TyKind::Opt { .. } => Ok(s),
            // the poison type (unreachable at runtime — nothing mints
            // `Err` yet, no value of it can exist): no cell semantics to
            // clone, the bare slot passes through
            TyKind::Err => Ok(s),
            // the keyed table copies value-semantically: the same keys
            // and births in a fresh cell, every stored `?V` box retained
            // (the Array law's depth — ref elements shared, the cell
            // fresh). A `replace` swaps a box rather than mutating it, so
            // sharing boxes is safe.
            TyKind::Map { .. } => {
                let cell = cell_of(s);
                if let CellData::Map {
                    key_ty,
                    val_ty,
                    table,
                } = &cell.data
                {
                    let table = table.borrow().clone_retaining(self);
                    self.mint_map(ty, *key_ty, *val_ty, table)
                } else {
                    Err(Trap::new(TrapKind::Invalid, "own: not a map"))
                }
            }
            TyKind::Str => {
                let cell = cell_of(s);
                self.alloc_str_bytes(cell.as_bytes().to_vec())
            }
            TyKind::Bytes => {
                let cell = cell_of(s);
                self.alloc_bytes(cell.bytes_copy())
            }
            TyKind::Array { elem } => {
                let cell = cell_of(s);
                if let CellData::Array { items, .. } = &cell.data {
                    let src = items.borrow();
                    // the primitive-optional store copies as raw bytes
                    // (payload + nil tags): it holds no handles, so the
                    // copy is a block memcpy — value semantics by law.
                    if let Some(p) = src.opt_kind() {
                        let n = src.len();
                        let src_block = src.block;
                        let w = p.width() + 1;
                        drop(src);
                        let dst = self.alloc_array_filled(elem, n, Slot::null(), table)?;
                        if let CellData::Array { items: dout, .. } = &cell_of(dst).data {
                            let db = dout.borrow_mut();
                            if n > 0 {
                                unsafe {
                                    std::ptr::copy_nonoverlapping(src_block, db.block, n * w);
                                }
                            }
                        }
                        return Ok(dst);
                    }
                    let mut out = Vec::with_capacity(src.len());
                    for i in 0..src.len() {
                        if let Some(it) = src.get(i) {
                            out.push(self.clone_slot(it, elem, table)?);
                        }
                    }
                    drop(src);
                    self.alloc_array(elem, out, table)
                } else {
                    Err(Trap::new(TrapKind::Invalid, "own: not an array"))
                }
            }
            TyKind::Data { fields } => {
                let cell = cell_of(s);
                if let CellData::Record { fields: src } = &cell.data {
                    let srcb = src.borrow();
                    let mut out = Vec::with_capacity(srcb.len());
                    for (i, f) in fields.iter().enumerate() {
                        if let Some(it) = srcb.get(i) {
                            out.push(self.clone_slot(it, f.ty, table)?);
                        }
                    }
                    drop(srcb);
                    self.alloc_record(ty, out)
                } else {
                    Err(Trap::new(TrapKind::Invalid, "own: not a record"))
                }
            }
            TyKind::Opaque => {
                // box once, share the inner handle. A host
                // payload box has no inner rut value to re-box:
                // own is a plain reference share — the box's identity and
                // its payload Drop timing are unchanged. A rut-value box
                // (a Rut store entry, P2) clones the inner and mints a
                // NEW entry — value semantics for the box identity, the
                // old anchor-cell law verbatim.
                let Some(entry) = store::store_entry(s) else {
                    return Err(Trap::new(TrapKind::Invalid, "own: not a box"));
                };
                match &entry.e {
                    store::OpaqueEntry::Host(_) => {
                        self.retain(s);
                        Ok(s)
                    }
                    store::OpaqueEntry::Rut(r) => {
                        let inner = self.clone_slot(r.slot, r.val_ty, table)?;
                        self.alloc_opaque(inner, r.val_ty)
                    }
                }
            }
            TyKind::Enum { .. } | TyKind::IfaceObj { .. } => {
                // singletons & trait refs alias one cell — own() must mint a
                // new identity; for enums that would break singleton `==`,
                // so enums share (values); trait objects have no
                // standalone own semantics in v1 beyond the cell handle.
                Ok(s)
            }
        }
    }

    fn clone_slot(&self, s: Slot, ty: TypeId, table: &TypeTable) -> Result<Slot, Trap> {
        if table.is_ref(ty) {
            self.retain(s);
        }
        Ok(s)
    }
}
