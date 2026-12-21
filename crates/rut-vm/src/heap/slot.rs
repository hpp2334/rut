//! The untagged 8-byte `Slot`: bytecode moves and register files.
use super::cell::CellVal;

// ---- slots: untagged 8 bytes; bytecode is typed ----

#[derive(Clone, Copy)]
pub union Slot {
    pub i: i64,
    pub f: f64,
    pub b: bool,
    /// cell handle; null = "no cell". A raw pointer (not `Option<*const _>`)
    /// keeps `Slot` 8 bytes — `Option<*const T>` has no null niche and would
    /// double the slot (and every register file / cell payload with it).
    pub r: *const CellVal,
}

impl Slot {
    pub fn int(v: i64) -> Slot {
        Slot { i: v }
    }
    pub fn float(v: f64) -> Slot {
        Slot { f: v }
    }
    /// NOTE: every constructor writes the FULL 8 bytes — unions leave
    /// stale bytes otherwise, and ops must be able to read `.i` from any
    /// slot.
    pub fn bool(v: bool) -> Slot {
        Slot { i: v as i64 }
    }
    pub fn as_bool(&self) -> bool {
        unsafe { self.i != 0 }
    }
    /// Safe float read: sound whenever the slot holds an f64 — the
    /// compiler guarantees registers hold their declared types, the same trust the float ops run on.
    pub fn as_f64(&self) -> f64 {
        unsafe { self.f }
    }
    pub fn null() -> Slot {
        // write the FULL 8 bytes: the pointer arm is pointer-sized (4
        // bytes on wasm32), and a union field-write leaves the rest
        // stale — `as_bool()` reads `.i`, so a null slot that kept
        // garbage in its upper half read as TRUE on wasm32 and every
        // br-null check took the wrong arm (the async frames' first
        // wasm drive trapped "setf on non-record" exactly here). The
        // constructors' own law, four lines up, said it first.
        Slot { i: 0 }
    }
    /// # Safety
    ///
    /// The caller guarantees the slot is a ref slot (compiler-guaranteed).
    pub unsafe fn get_ref(&self) -> Option<*const CellVal> {
        let r = unsafe { self.r };
        if r.is_null() {
            None
        } else {
            Some(r)
        }
    }
    pub fn same_ref(a: Slot, b: Slot) -> bool {
        unsafe { a.r == b.r } // cell identity
    }
}

impl std::fmt::Debug for Slot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "slot({:#x})", unsafe { self.i as u64 })
    }
}

/// A slot is exactly one machine word. Guarded at compile
/// time: `Option<*const T>` has no null niche, so wrapping `r` in `Option`
/// silently doubled every register file and cell payload.
const _: () = assert!(std::mem::size_of::<Slot>() == 8);
