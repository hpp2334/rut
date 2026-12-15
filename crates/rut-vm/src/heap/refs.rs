//! The heap's ref discipline: retain, release, the queued `dispose` drain,
//! and the owning `Opaque` handles. Death itself (the release walk and its
//! child collection) lives on the arena.
use super::*;

impl Heap {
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
}
