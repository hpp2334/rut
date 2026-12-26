//! The heap's mint family: every cell constructor, its growth helpers, and
//! the enum singleton. The accounting gate is [`Heap::charge`]; every
//! allocation charges before it writes.
use super::*;
use rut_ir::types::TypeTable;
use std::cell::RefCell;

impl Heap {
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
        let ascii = bytes.is_ascii();
        let charge = Blocks::charge_of(bytes.len()) as u64;
        self.charge(charge)?;
        let block = self.arena.blocks.alloc(bytes.len());
        let cap = self.arena.blocks.cap_of(block) as u32;
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), block, bytes.len()) };
        let r = self.mint(
            rut_ir::types::TY_STR,
            CellData::Str(StrVal {
                blk: Blk {
                    block,
                    off: 0,
                    len: bytes.len() as u32,
                    cap,
                },
                ascii,
            }),
            0,
        );
        match r {
            Ok(s) => Ok(s),
            Err(e) => {
                drop_block(&self.arena, &self.acct, block);
                Err(e)
            }
        }
    }

    /// An array slice: `from..to` are element offsets into `parent`'s own
    /// window. The new cell is an ordinary array sharing the parent's
    /// block (O(1) for primitive stores; a reference-element store
    /// retains each element in its window): the cell charges only its
    /// header. There is no parent chain — `off` adds.
    pub(crate) fn alloc_arr_slice(&self, parent: Slot, from: u32, to: u32) -> Result<Slot, Trap> {
        let (block, blk, kind, elem, ty, ref_elems) = {
            let pcell = cell_of(parent);
            let CellData::Array { elem, items } = &pcell.data else {
                return Err(Trap::new(TrapKind::Invalid, "slice on non-sequence"));
            };
            let p = items.borrow();
            debug_assert!(from <= to && to <= p.blk.len);
            let blk = Blk {
                block: p.blk.block,
                off: p.blk.off + from,
                len: to - from,
                cap: p.blk.cap,
            };
            let is_ref = self.arena.plan.is_ref(*elem) && !matches!(p.kind, ArrKind::Opt(_));
            let ref_elems = if is_ref {
                (0..to.saturating_sub(from) as usize)
                    .map(|i| p.get(from as usize + i).expect("slice window in bounds"))
                    .collect::<Vec<_>>()
            } else {
                Vec::new()
            };
            (p.blk.block, blk, p.kind, *elem, pcell.ty, ref_elems)
        };
        let cell = self.mint(
            ty,
            CellData::Array {
                elem,
                items: RefCell::new(ArrData { blk, kind }),
            },
            0,
        )?;
        for s in ref_elems {
            self.retain(s);
        }
        self.arena.blocks.retain(block);
        Ok(cell)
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
        let charge = Blocks::charge_of(s.len()) as u64;
        self.charge(charge)?;
        let block = self.arena.blocks.alloc(s.len());
        let cap = self.arena.blocks.cap_of(block) as u32;
        unsafe { std::ptr::copy_nonoverlapping(s.as_ptr(), block, s.len()) };
        let r = self.mint(
            rut_ir::types::TY_STR,
            CellData::Str(StrVal {
                blk: Blk {
                    block,
                    off: 0,
                    len: s.len() as u32,
                    cap,
                },
                ascii: c.is_ascii(),
            }),
            0,
        );
        match r {
            Ok(cell) => Ok(cell),
            Err(e) => {
                drop_block(&self.arena, &self.acct, block);
                Err(e)
            }
        }
    }

    /// A `str` slice: `from..to` are byte offsets into `parent`'s own
    /// window. The new cell is an ordinary `str` sharing the parent's
    /// block (O(1), no octets move): the cell charges only its header and
    /// takes one block reference.
    pub(crate) fn alloc_str_slice(&self, parent: Slot, from: u32, to: u32) -> Result<Slot, Trap> {
        let (block, blk, ascii) = match &cell_of(parent).data {
            CellData::Str(v) => {
                debug_assert!(from <= to && to <= v.blk.len);
                (
                    v.blk.block,
                    Blk {
                        block: v.blk.block,
                        off: v.blk.off + from,
                        len: to - from,
                        cap: v.blk.cap,
                    },
                    v.ascii,
                )
            }
            _ => return Err(Trap::new(TrapKind::Invalid, "slice on non-string")),
        };
        let cell = self.mint(
            rut_ir::types::TY_STR,
            CellData::Str(StrVal { blk, ascii }),
            0,
        )?;
        self.arena.blocks.retain(block);
        Ok(cell)
    }

    /// Copy this window into a fresh block of `want` units (`stride` bytes
    /// per unit), releasing the old block reference. Charges the fresh
    /// block before it allocates (a failed charge leaves the window
    /// untouched).
    pub(crate) fn reown(&self, blk: &mut Blk, stride: usize, want: usize) -> Result<(), Trap> {
        let bytes = want * stride;
        let charge = Blocks::charge_of(bytes) as u64;
        self.charge(charge)?;
        let np = self.arena.blocks.alloc(bytes);
        let old = blk.block;
        let copy_len = blk.len as usize * stride;
        if copy_len > 0 {
            unsafe { std::ptr::copy_nonoverlapping(blk.data(stride), np, copy_len) };
        }
        blk.block = np;
        blk.off = 0;
        blk.cap = (self.arena.blocks.cap_of(np) / stride) as u32;
        drop_block(&self.arena, &self.acct, old);
        Ok(())
    }

    /// Reserve room for `extra` more octets in a `Str` cell — one growth
    /// decision covering a whole multi-part append (the concat fast path).
    /// The caller guarantees the cell is uniquely owned (`rc == 1`). A
    /// shared block (a slice shares it) or a non-zero window with no room
    /// is copied out first; a sole block at offset 0 grows in place.
    #[inline]
    pub fn reserve_append(&self, s: Slot, extra: usize) -> Result<(), Trap> {
        let p = unsafe { s.r } as *mut CellVal;
        unsafe {
            let cell = &mut *p;
            // the concat fast path's own match picked an owned str cell
            let CellData::Str(v) = &mut cell.data else {
                unreachable!("reserve_append: the caller's match chose an owned str cell")
            };
            let need = v.blk.len as usize + extra;
            let shared = self.arena.blocks.refs_of(v.blk.block) > 1;
            let has_room = v.blk.off as usize + need <= v.blk.cap as usize;
            if shared || (!has_room && v.blk.off > 0) {
                let want = need.max(2 * v.blk.len as usize);
                self.reown(&mut v.blk, 1, want)?;
            } else if !has_room {
                let target = need.max(2 * v.blk.cap as usize);
                let new_charge = Blocks::charge_of(target) as u64;
                self.charge(new_charge.saturating_sub(v.blk.cap as u64))?;
                let np = self
                    .arena
                    .blocks
                    .grow(v.blk.block, v.blk.len as usize, need);
                v.blk.block = np;
                v.blk.cap = self.arena.blocks.cap_of(np) as u32;
            }
        }
        Ok(())
    }

    /// Reserve room for `need` elements in an array cell. A growable
    /// `[T]`'s push calls this BEFORE the element store: a shared block
    /// (any live slice) or a nonzero window without room copies the
    /// window out first (`reown`); otherwise a sole block at offset 0
    /// grows in place. The gate charges the capacity delta before it
    /// grows. `cap` is absolute from the block base, in elements.
    #[inline]
    pub fn array_reserve(&self, s: Slot, need: usize) -> Result<(), Trap> {
        let p = unsafe { s.r } as *mut CellVal;
        unsafe {
            let cell = &mut *p;
            let CellData::Array { items, .. } = &mut cell.data else {
                unreachable!(
                    "array_reserve: the receiver is a growable array (compiler-guaranteed)"
                )
            };
            let d = items.get_mut();
            let w = d.kind.width();
            let off = d.blk.off as usize;
            let cap = d.blk.cap as usize;
            let len = d.blk.len as usize;
            let shared = self.arena.blocks.refs_of(d.blk.block) > 1;
            let room = cap.saturating_sub(off);
            if shared || (need > room && off > 0) {
                let want = need.max(2 * len);
                self.reown(&mut d.blk, w, want)?;
            } else if need > cap {
                // off == 0 here: the off > 0 no-room case took `reown`
                let c_bytes = self.arena.blocks.cap_of(d.blk.block) as u64;
                let target_bytes = (need * w).max((c_bytes as usize).saturating_mul(2));
                let new_charge = Blocks::charge_of(target_bytes) as u64;
                self.charge(new_charge.saturating_sub(c_bytes))?;
                let np = self.arena.blocks.grow(d.blk.block, len * w, need * w);
                d.blk.block = np;
                d.blk.cap = (self.arena.blocks.cap_of(np) / w) as u32;
            }
        }
        Ok(())
    }

    /// Make `cell`'s array window the sole owner of its block: a shared
    /// block (another live cell holds a reference) is copied into a fresh
    /// block of the window's own length first. A `set`/`pop` write gate —
    /// bounds are checked before calling this, and the copy is charged
    /// before it writes. A sole block is left in place.
    pub(crate) fn arr_unshare(&self, cell: &CellVal) -> Result<(), Trap> {
        let CellData::Array { items, .. } = &cell.data else {
            return Err(Trap::new(TrapKind::Invalid, "unshare on non-array"));
        };
        let mut d = items.borrow_mut();
        if self.arena.blocks.refs_of(d.blk.block) > 1 {
            let w = d.kind.width();
            let len = d.blk.len as usize;
            self.reown(&mut d.blk, w, len)?;
        }
        Ok(())
    }

    #[inline]
    pub fn append_bytes(&self, s: Slot, extra: &[u8]) -> Result<(), Trap> {
        let p = unsafe { s.r } as *mut CellVal;
        unsafe {
            let cell = &mut *p;
            // the concat fast path's own match picked an owned str cell
            let CellData::Str(v) = &mut cell.data else {
                unreachable!("append_bytes: the caller's match chose an owned str cell")
            };
            let need = v.blk.len as usize + extra.len();
            debug_assert_eq!(
                self.arena.blocks.refs_of(v.blk.block),
                1,
                "append_bytes needs a sole block"
            );
            debug_assert!(
                v.blk.off as usize + need <= v.blk.cap as usize,
                "append_bytes needs reserve"
            );
            v.append(extra);
        }
        Ok(())
    }

    /// Immutable binary buffer — a `u8` array (the `bytes` type
    /// is an array of octets at the engine level). Failure contract: a
    /// failed block charge allocates nothing; a failed header charge
    /// frees the block and refunds its charge.
    pub fn alloc_bytes(&self, b: Vec<u8>) -> Result<Slot, Trap> {
        let charge = Blocks::charge_of(b.len()) as u64;
        self.charge(charge)?;
        let block = self.arena.blocks.alloc(b.len());
        let cap = self.arena.blocks.cap_of(block) as u32;
        unsafe { std::ptr::copy_nonoverlapping(b.as_ptr(), block, b.len()) };
        let d = ArrData::new(ArrKind::U8, block, b.len() as u32, cap);
        let r = self.mint(
            TypeId::from_bits(0),
            CellData::Array {
                elem: rut_ir::types::TY_U8,
                items: RefCell::new(d),
            },
            0,
        );
        match r {
            Ok(s) => Ok(s),
            Err(e) => {
                drop_block(&self.arena, &self.acct, block);
                Err(e)
            }
        }
    }

    /// A `CellData::Array` with `n` zeroed elements — the `Array<T>(n)` /
    /// `bytes_zeroed` path. The zero word IS every element's zero (0, 0.0,
    /// false, a null handle, an all-nil tag byte), so the fill is one memset
    /// over the packed store at its final length. Failure contract: a
    /// failed block charge allocates nothing; a failed header charge
    /// frees the block and refunds its charge.
    pub fn alloc_array_filled(
        &self,
        elem: TypeId,
        n: usize,
        table: &TypeTable,
    ) -> Result<Slot, Trap> {
        let kind = ArrKind::of(elem, table);
        let w = kind.width();
        let bytes = w * n;
        let charge = Blocks::charge_of(bytes) as u64;
        self.charge(charge)?;
        let block = self.arena.blocks.alloc(bytes);
        let cap = (self.arena.blocks.cap_of(block) / w) as u32;
        // the block may be RECYCLED (the free lists hand back dirty
        // memory, blocks.rs), so the payload is zeroed instead of trusted
        unsafe { std::ptr::write_bytes(block, 0, bytes) };
        let d = ArrData::new(kind, block, n as u32, cap);
        let r = self.mint(
            TypeId::from_bits(0),
            CellData::Array {
                elem,
                items: RefCell::new(d),
            },
            0,
        );
        match r {
            Ok(s) => Ok(s),
            Err(e) => {
                drop_block(&self.arena, &self.acct, block);
                Err(e)
            }
        }
    }

    /// Release the incoming references a failed [`Heap::alloc_array`]
    /// consumed: the same set the success path owns (or, for the
    /// primitive-optional store, declines and releases).
    fn release_array_items(&self, items: &[Slot], is_opt: bool, ref_elem: bool) {
        if is_opt {
            for &s in items {
                if !unsafe { s.r.is_null() } {
                    self.release(s);
                }
            }
        } else if ref_elem {
            for &s in items {
                self.release(s);
            }
        }
    }

    /// Build an array cell from `items`. **Consume-on-error contract:**
    /// the call consumes `items`' references on EVERY outcome — on
    /// success the array owns the ref-typed elements (and the
    /// primitive-optional store releases its incoming boxes); on any
    /// failure (block charge or header charge) the same references are
    /// released exactly once and a charged block is freed and refunded.
    /// Callers must not release `items` again after an error.
    pub fn alloc_array(
        &self,
        elem: TypeId,
        items: Vec<Slot>,
        table: &TypeTable,
    ) -> Result<Slot, Trap> {
        let kind = ArrKind::of(elem, table);
        let w = kind.width();
        let n = items.len();
        let bytes = w * n;
        let is_opt = matches!(kind, ArrKind::Opt(_));
        let ref_elem = !is_opt && table.is_ref(elem);
        let charge = Blocks::charge_of(bytes) as u64;
        if let Err(e) = self.charge(charge) {
            self.release_array_items(&items, is_opt, ref_elem);
            return Err(e);
        }
        let block = self.arena.blocks.alloc(bytes);
        let cap = (self.arena.blocks.cap_of(block) / w) as u32;
        let mut d = ArrData::new(kind, block, 0, cap);
        if is_opt {
            // the primitive-optional store DECLINES the incoming references:
            // each element is encoded to raw payload + tag and the box it
            // arrived as is released (the literal's argv slots transferred
            // their reference to the array — the raw store cannot hold it)
            for s in &items {
                d.push(*s, &self.arena.blocks);
                if !unsafe { s.r.is_null() } {
                    self.release(*s);
                }
            }
        } else {
            for s in &items {
                d.push(*s, &self.arena.blocks);
            }
        }
        let r = self.mint(
            TypeId::from_bits(0),
            CellData::Array {
                elem,
                items: RefCell::new(d),
            },
            0,
        );
        match r {
            Ok(s) => Ok(s),
            Err(e) => {
                // the opt store already released its incoming boxes; the
                // plain ref-element store still holds its items' references
                if !is_opt {
                    self.release_array_items(&items, is_opt, ref_elem);
                }
                drop_block(&self.arena, &self.acct, block);
                Err(e)
            }
        }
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
        let kind = KeyKind::of_ty(key_ty);
        self.mint_map(ty, key_ty, val_ty, MapTable::new(kind, cap))
    }

    pub(super) fn mint_map(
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
        self.mint(
            TypeId::from_bits(0),
            CellData::Closure { func, captures },
            n * 8,
        )
    }

    /// The future cell — the ONE mint (the parked-stack law): `ty` is
    /// the cell's `Future<T>` row, `body` the cold body thunk (a
    /// closure cell the future owns; null for a source future),
    /// `source` the non-body wait (`None` for a body future). Cold
    /// unless the caller flips the state (a source future is born
    /// running). The slot owns one reference, mirroring
    /// [`Heap::alloc_closure`].
    pub fn alloc_future(
        &self,
        ty: TypeId,
        body: Slot,
        source: Option<Source>,
    ) -> Result<Slot, Trap> {
        self.mint(
            ty,
            CellData::Future(RefCell::new(Box::new(FutureCell {
                state: FutureState::Cold,
                body,
                source,
                answer: Slot::null(),
                listeners: Vec::new(),
            }))),
            std::mem::size_of::<FutureCell>() as u64,
        )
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
}
