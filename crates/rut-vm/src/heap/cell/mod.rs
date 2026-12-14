//! Heap cells: the fixed-size cell record (`CellVal`), its payload union
//! (`CellData`), the raw `cell`/`cell_of` accessors, and the payload-family
//! modules — inline slots, strings, arrays, records.
use super::*;
use std::cell::{Cell, RefCell};

mod array;
mod record;
mod slots;
mod string;

pub use array::{ArrData, ArrKind};
pub use slots::Slots;
pub use string::StrVal;

// ---- cells ----

pub struct CellVal {
    pub ty: TypeId,
    pub data: CellData,
    /// intrusive strong count; `u32::MAX`
    /// marks an immortal enum singleton
    pub(crate) refs: Cell<u32>,
    /// accounted bytes, refunded on release
    pub(crate) bytes: u32,
}

pub enum CellData {
    Str(StrVal),
    Array {
        elem: TypeId,
        items: RefCell<ArrData>,
    },
    /// the keyed table `map<K, V>` — a reference cell like `Array`.
    /// `key_ty`/`val_ty` are the static halves the natives read back
    /// (`val_ty = None` is the unit map, `map<K, nil>`); the table
    /// itself holds the Rust-side keys and the stored `?V` boxes. The
    /// table is boxed so the cell stays one fixed-size record (the
    /// `CellVal` size guard).
    Map {
        key_ty: TypeId,
        val_ty: Option<TypeId>,
        table: RefCell<Box<MapTable>>,
    },
    /// str slice view: a window into an OWNED str cell,
    /// retained by `parent`. `off`/`len` are byte offsets into the
    /// parent's block; codepoint bounds were resolved to bytes at
    /// creation, and view-of-view flattens onto the root, so `parent`
    /// is always an owned `Str`.
    StrView {
        parent: Slot,
        off: u32,
        len: u32,
        ascii: bool,
    },
    /// array window: a fixed-length view over a backing
    /// `Array` cell, retained by `parent`. Element `i` of the window is
    /// element `off + i` of the parent — WRITES GO THROUGH (the `*T`
    /// aliasing law): the window is a pointer, not a copy. Fixed-length
    /// by construction; `push`/`pop` on a window trap.
    ArrView {
        parent: Slot,
        off: u32,
        len: u32,
    },
    /// enum member — immortal singleton per (ty, member)
    Enum {
        member: u32,
    },
    /// struct/struct instance — the payload as one slot per field
    Record {
        fields: RefCell<Slots>,
    },
    /// closure value — v1 captures by value. The callee's
    /// signature (`params`/`ret`/capture types) is static program data in
    /// `prog.funcs[func]`; the cell carries only the function id and the
    /// per-instance captured values, so it stays small.
    Closure {
        func: u32,
        captures: Vec<Slot>,
    },
}

/// One captured frame — the `RawFrame`, rut-or-host shape: the
/// frame's function id and the CALL-SITE pc (the op that pushed the
/// frame; for the innermost rut frame, the capture op itself; a host
/// crossing carries no pc — it reads 0). No name, no source position —
/// capture is a raw walk of `vm.frames` (the one unified stack) and
/// symbolication pays for the lookups only when someone reads them.
/// A `TraceBox` (the `core` trace rows' opaque payload) owns the
/// vector; the struct cell only holds the box.
#[derive(Clone, Copy, Debug)]
pub struct TraceFrame {
    pub func: u32,
    pub pc: u32,
}

/// # Safety
///
/// `s` must hold a live cell pointer.
// `cell` is the unsafe sibling of `cell_of`; the heap keeps the pair as one
// accessor surface, though no site names this one yet.
#[allow(dead_code)]
pub(crate) unsafe fn cell<'a>(s: Slot) -> &'a CellVal {
    unsafe { &*s.r }
}

pub(crate) fn cell_of(s: Slot) -> &'static CellVal {
    unsafe { &*s.r }
}

/// Every cell is one fixed-size record, so its size is set by the largest
/// `CellData` variant. Guard it at compile time: a bulky variant silently
/// taxes every allocation in the arena. `Closure` is deliberately
/// minimal — its signature lives in `prog.funcs`, not the cell.
const _: () = assert!(std::mem::size_of::<CellVal>() <= 72);
