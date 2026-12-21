//! Array payloads: the compact element store (`ArrKind`/`ArrData`) and the
//! sequence/bytes accessors on a cell.
use super::*;
use rut_ir::types::{PrimTy, TyKind, TypeId, TypeTable};

/// Compact element storage for a sequence cell ("flat for
/// primitive elem"). Sub-slot-width primitives pack to their machine
/// width — a `Vec<u8>` costs one byte per element instead of eight —
/// while 8-byte primitives and every reference-typed element keep an
/// 8-byte slot.
///
/// The elements live in a VM-owned block (`heap::blocks`) at
/// `width`-byte stride; the `kind` says how a stored element reads back
/// into a `Slot`. One fixed-size cell field replaces the ten typed
/// `Vec` variants the enum used to have — the kind tag is what varied,
/// the storage was Rust's.
///
/// `Opt(p)` is the primitive-optional store: a `[?p]`
/// backing holds each element as the raw `p` payload plus a one-byte nil
/// tag — stride `p.width() + 1`, the tag byte last, so one fixed-stride
/// region serves payload and tags and every block-size computation rides
/// `width()` unchanged. No element is a cell handle: nil is the tag (a
/// zeroed block is all-nil, cohering with the nil-is-the-zero
/// word), and a nil store also zeroes the payload so raw-byte views of
/// the block stay deterministic. The release walk contributes no
/// children for these arrays, and reads mint a fresh opt VALUE
/// (value semantics — see `Heap::alloc_opt_value`).
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ArrKind {
    Slots,
    U8,
    I8,
    U16,
    I16,
    U32,
    I32,
    F32,
    Bool,
    Opt(PrimTy),
}

impl ArrKind {
    /// Pick the storage kind for `elem`; ids naming no type row (e.g. the
    /// absence sentinel `TY_ABSENT`) fall back to slots.
    pub fn of(elem: TypeId, table: &TypeTable) -> ArrKind {
        if table.try_type_at(elem).is_none() {
            return ArrKind::Slots;
        }
        match table.kind(elem) {
            TyKind::Prim(PrimTy::U8) => ArrKind::U8,
            TyKind::Prim(PrimTy::I8) => ArrKind::I8,
            TyKind::Prim(PrimTy::U16) => ArrKind::U16,
            TyKind::Prim(PrimTy::I16) => ArrKind::I16,
            TyKind::Prim(PrimTy::U32) => ArrKind::U32,
            TyKind::Prim(PrimTy::I32) => ArrKind::I32,
            TyKind::Prim(PrimTy::F32) => ArrKind::F32,
            TyKind::Prim(PrimTy::Bool) => ArrKind::Bool,
            // the primitive-optional store: `?prim` elements ride the raw
            // payload + nil tag; `?str`/`?record`/`??T` keep cell slots
            TyKind::Opt { elem } => match table.kind(*elem) {
                TyKind::Prim(p) => ArrKind::Opt(*p),
                _ => ArrKind::Slots,
            },
            _ => ArrKind::Slots,
        }
    }

    /// Bytes per element. The opt store strides payload + tag.
    pub fn width(self) -> usize {
        match self {
            ArrKind::U8 | ArrKind::I8 | ArrKind::Bool => 1,
            ArrKind::U16 | ArrKind::I16 => 2,
            ArrKind::U32 | ArrKind::I32 | ArrKind::F32 => 4,
            ArrKind::Slots => 8,
            ArrKind::Opt(p) => p.width() + 1,
        }
    }
}

/// The element run of one array cell: a window on a refcounted block and
/// how to read the bytes back. The block is freed by the release path
/// (never by `Drop` glue — freeing needs the `&Arena` the release walk
/// already holds); blocks never move, so element reads are plain offset
/// math off the window base.
pub struct ArrData {
    pub(crate) blk: Blk,
    pub(crate) kind: ArrKind,
}

impl ArrData {
    /// An empty run with room for `cap` elements — the block arrives
    /// zeroed, which IS the zero-fill for `Array<T>(n)`.
    pub(crate) fn new(kind: ArrKind, block: *mut u8, len: u32, cap: u32) -> ArrData {
        ArrData {
            blk: Blk {
                block,
                off: 0,
                len,
                cap,
            },
            kind,
        }
    }

    pub fn len(&self) -> usize {
        self.blk.len as usize
    }

    pub fn is_empty(&self) -> bool {
        self.blk.len == 0
    }

    fn width(&self) -> usize {
        self.kind.width()
    }

    #[inline]
    fn slot_at(&self, i: usize) -> Slot {
        let w = self.width();
        let p = unsafe { self.blk.data(w).add(i * w) } as *const Slot;
        match self.kind {
            ArrKind::Slots => unsafe { std::ptr::read(p) },
            ArrKind::U8 => Slot::int(unsafe { *(p as *const u8) } as i64),
            ArrKind::I8 => Slot::int(unsafe { *(p as *const i8) } as i64),
            ArrKind::U16 => Slot::int(unsafe { std::ptr::read_unaligned(p as *const u16) } as i64),
            ArrKind::I16 => Slot::int(unsafe { std::ptr::read_unaligned(p as *const i16) } as i64),
            ArrKind::U32 => Slot::int(unsafe { std::ptr::read_unaligned(p as *const u32) } as i64),
            ArrKind::I32 => Slot::int(unsafe { std::ptr::read_unaligned(p as *const i32) } as i64),
            ArrKind::F32 => {
                Slot::float(unsafe { std::ptr::read_unaligned(p as *const f32) } as f64)
            }
            ArrKind::Bool => Slot::bool(unsafe { *(p as *const u8) } != 0),
            // the primitive-optional store: the generic slot decode yields
            // the null slot for nil, the RAW payload for some. This raw form
            // serves the block-level paths (raw copies, raw compares); the
            // interpreter's element ops decode through `read_opt_raw` +
            // `Heap::alloc_opt_value` instead, so a proper `?prim` value
            // (a cell) is minted per read and the raw bits never masquerade
            // as a cell handle in a ref-typed register.
            ArrKind::Opt(p) => {
                let w = p.width();
                let e = unsafe { self.blk.data(self.width()).add(i * self.width()) };
                if unsafe { *e.add(w) } == 0 {
                    Slot::null()
                } else {
                    Self::prim_payload(e, p)
                }
            }
        }
    }

    /// The RAW payload of an `Opt(p)` element at `e` (the element's stride
    /// base), decoded as its prim slot.
    #[inline]
    fn prim_payload(e: *const u8, p: PrimTy) -> Slot {
        let q = e as *const Slot;
        unsafe {
            match p {
                PrimTy::U8 => Slot::int(*e as i64),
                PrimTy::I8 => Slot::int(*(e as *const i8) as i64),
                PrimTy::U16 => Slot::int(std::ptr::read_unaligned(e as *const u16) as i64),
                PrimTy::I16 => Slot::int(std::ptr::read_unaligned(e as *const i16) as i64),
                PrimTy::U32 => Slot::int(std::ptr::read_unaligned(e as *const u32) as i64),
                PrimTy::I32 => Slot::int(std::ptr::read_unaligned(e as *const i32) as i64),
                PrimTy::U64 | PrimTy::I64 => Slot::int(std::ptr::read_unaligned(q as *const i64)),
                PrimTy::F32 => Slot::float(std::ptr::read_unaligned(e as *const f32) as f64),
                PrimTy::F64 => Slot::float(std::ptr::read_unaligned(q as *const f64)),
                PrimTy::Bool => Slot::bool(*e != 0),
            }
        }
    }

    /// The nil tag of element `i` of the primitive-optional store.
    #[inline]
    fn opt_tag(&self, i: usize) -> bool {
        let ArrKind::Opt(p) = self.kind else {
            unreachable!("opt_tag on a non-opt store (mint law)");
        };
        let w = p.width();
        let e = unsafe { self.blk.data(self.width()).add(i * self.width()) };
        unsafe { *e.add(w) != 0 }
    }

    #[inline]
    fn write_slot(&mut self, i: usize, s: Slot) {
        let w = self.width();
        let p = unsafe { self.blk.data(w).add(i * w) } as *mut Slot;
        unsafe {
            match self.kind {
                ArrKind::Slots => std::ptr::write(p, s),
                ArrKind::U8 => *(p as *mut u8) = s.i as u8,
                ArrKind::I8 => *(p as *mut i8) = s.i as i8,
                ArrKind::U16 => std::ptr::write_unaligned(p as *mut u16, s.i as u16),
                ArrKind::I16 => std::ptr::write_unaligned(p as *mut i16, s.i as i16),
                ArrKind::U32 => std::ptr::write_unaligned(p as *mut u32, s.i as u32),
                ArrKind::I32 => std::ptr::write_unaligned(p as *mut i32, s.i as i32),
                ArrKind::F32 => std::ptr::write_unaligned(p as *mut f32, s.f as f32),
                ArrKind::Bool => *(p as *mut u8) = s.as_bool() as u8,
                // the primitive-optional store ENCODES the incoming proper
                // `?prim` value (cell or null): nil stores tag 0 (payload
                // zeroed — determinism for raw-byte views), some stores the
                // payload's bits plus tag 1. The box itself is never stored;
                // nothing here retains or releases.
                ArrKind::Opt(pt) => {
                    let pw = pt.width();
                    let e = self.blk.data(w).add(i * w);
                    if s.r.is_null() {
                        std::ptr::write_bytes(e, 0, pw + 1);
                    } else {
                        let raw = cell_of(s).record_get(0);
                        let q = e as *mut Slot;
                        match pt {
                            PrimTy::U8 => *(e) = raw.i as u8,
                            PrimTy::I8 => *(e as *mut i8) = raw.i as i8,
                            PrimTy::U16 => std::ptr::write_unaligned(e as *mut u16, raw.i as u16),
                            PrimTy::I16 => std::ptr::write_unaligned(e as *mut i16, raw.i as i16),
                            PrimTy::U32 => std::ptr::write_unaligned(e as *mut u32, raw.i as u32),
                            PrimTy::I32 => std::ptr::write_unaligned(e as *mut i32, raw.i as i32),
                            PrimTy::U64 | PrimTy::I64 => {
                                std::ptr::write_unaligned(q as *mut i64, raw.i)
                            }
                            PrimTy::F32 => {
                                std::ptr::write_unaligned(e as *mut f32, raw.as_f64() as f32)
                            }
                            PrimTy::F64 => std::ptr::write_unaligned(q as *mut f64, raw.as_f64()),
                            PrimTy::Bool => *e = raw.as_bool() as u8,
                        }
                        *e.add(pw) = 1;
                    }
                }
            }
        }
    }

    pub fn get(&self, i: usize) -> Option<Slot> {
        if i < self.len() {
            Some(self.slot_at(i))
        } else {
            None
        }
    }

    /// Direct element read with no bounds check — the caller guarantees
    /// `i < len` (the `seq_get` fast path folds negative + overflow into
    /// ONE unsigned compare before calling this). Never routed for a
    /// primitive-optional store: its raw payload must not masquerade as a
    /// `?prim` value in a register (the element ops decode through
    /// `opt_raw` + `Heap::alloc_opt_value`).
    #[inline]
    pub(crate) unsafe fn read_unchecked(&self, i: usize) -> Slot {
        debug_assert!(
            !matches!(self.kind, ArrKind::Opt(_)),
            "read_unchecked on the opt store — decode through opt_raw"
        );
        self.slot_at(i)
    }

    /// Direct element write with no bounds check — same contract as
    /// `read_unchecked`; returns the displaced element. Never routed for a
    /// primitive-optional store (`write_opt`/`write_opt_raw` encode there).
    #[inline]
    pub(crate) unsafe fn write_unchecked(&mut self, i: usize, s: Slot) -> Slot {
        debug_assert!(
            !matches!(self.kind, ArrKind::Opt(_)),
            "write_unchecked on the opt store — encode through write_opt"
        );
        let old = self.slot_at(i);
        self.write_slot(i, s);
        old
    }

    pub fn set(&mut self, i: usize, s: Slot) -> Option<Slot> {
        if i >= self.len() {
            return None;
        }
        let old = self.slot_at(i);
        self.write_slot(i, s);
        Some(old)
    }

    // ---- the primitive-optional store (`ArrKind::Opt`) ----
    //
    // The element ops decode/encode through these; the displaced value of a
    // write is raw bits and is intentionally NOT returned as a Slot — a raw
    // store holds no handles, so there is nothing to release.

    /// Raw payload decode: `None` = the element is nil.
    #[inline]
    pub fn opt_raw(&self, i: usize) -> Option<Slot> {
        let p = match self.kind {
            ArrKind::Opt(p) => p,
            _ => return None,
        };
        if !self.opt_tag(i) {
            return None;
        }
        let e = unsafe { self.blk.data(self.width()).add(i * self.width()) };
        Some(ArrData::prim_payload(e, p))
    }

    /// Encode a proper `?prim` value (cell or null) into element `i`.
    #[inline]
    pub fn write_opt(&mut self, i: usize, v: Slot) {
        debug_assert!(matches!(self.kind, ArrKind::Opt(_)));
        self.write_slot(i, v);
    }

    /// Store a RAW payload into element `i` — the some-tag implied form the
    /// MakeOpt elision bakes into `ArrSet{repr: OptRaw}`.
    #[inline]
    pub fn write_opt_raw(&mut self, i: usize, raw: Slot) {
        let (pw, e) = match self.kind {
            ArrKind::Opt(p) => (p.width(), unsafe {
                self.blk.data(self.width()).add(i * self.width())
            }),
            _ => return,
        };
        let q = e as *mut Slot;
        unsafe {
            match self.kind {
                ArrKind::Opt(PrimTy::U8) => *e = raw.i as u8,
                ArrKind::Opt(PrimTy::I8) => *(e as *mut i8) = raw.i as i8,
                ArrKind::Opt(PrimTy::U16) => std::ptr::write_unaligned(e as *mut u16, raw.i as u16),
                ArrKind::Opt(PrimTy::I16) => std::ptr::write_unaligned(e as *mut i16, raw.i as i16),
                ArrKind::Opt(PrimTy::U32) => std::ptr::write_unaligned(e as *mut u32, raw.i as u32),
                ArrKind::Opt(PrimTy::I32) => std::ptr::write_unaligned(e as *mut i32, raw.i as i32),
                ArrKind::Opt(PrimTy::U64) | ArrKind::Opt(PrimTy::I64) => {
                    std::ptr::write_unaligned(q as *mut i64, raw.i)
                }
                ArrKind::Opt(PrimTy::F32) => {
                    std::ptr::write_unaligned(e as *mut f32, raw.as_f64() as f32)
                }
                ArrKind::Opt(PrimTy::F64) => std::ptr::write_unaligned(q as *mut f64, raw.as_f64()),
                ArrKind::Opt(PrimTy::Bool) => *e = raw.as_bool() as u8,
                _ => {}
            }
            *e.add(pw) = 1;
        }
    }

    /// The array's prim-optional element kind, if it has one.
    ///
    /// The audit keeps the `Option`: the backing's store flavor is a
    /// run-time fact of the mint (the gate row types only the register),
    /// and `own`'s array copy (`heap/own.rs`) classifies it to pick the
    /// memcpy lane — a question, not a shape door.
    pub fn opt_kind(&self) -> Option<PrimTy> {
        match self.kind {
            ArrKind::Opt(p) => Some(p),
            _ => None,
        }
    }

    /// Append one element. Growth needs the block store; the runtime
    /// `push` native reserves first (`Heap::array_reserve`), so this
    /// grows only on construction paths that push past their own
    /// declared capacity — those windows always start at offset 0 with a
    /// sole block.
    pub(crate) fn push(&mut self, s: Slot, blocks: &Blocks) {
        let off = self.blk.off as usize;
        let len = self.blk.len as usize;
        let cap = self.blk.cap as usize;
        if off + len >= cap {
            debug_assert_eq!(
                off, 0,
                "push grows only the construction window at offset 0"
            );
            debug_assert_eq!(
                blocks.refs_of(self.blk.block),
                1,
                "push in place needs a sole block"
            );
            let w = self.width();
            self.blk.block = blocks.grow(self.blk.block, len * w, (len + 1) * w);
            self.blk.cap = (blocks.cap_of(self.blk.block) / w) as u32;
        }
        self.write_slot(len, s);
        self.blk.len += 1;
    }

    pub fn pop(&mut self) -> Option<Slot> {
        if self.blk.len == 0 {
            return None;
        }
        let v = self.slot_at(self.blk.len as usize - 1);
        self.blk.len -= 1;
        Some(v)
    }

    pub fn to_slots(&self) -> Vec<Slot> {
        (0..self.len()).map(|i| self.slot_at(i)).collect()
    }
}

impl CellVal {
    /// The octets of a `bytes` cell as a BORROWED window — the key probe
    /// path (no per-crossing copy; `bytes` is immutable in the language,
    /// so the block cannot move under the borrow). A window reads through
    /// its block's offset. `None` for any other shape.
    ///
    /// The audit keeps the `Option`: the reflect lane's key probe
    /// (`host/reflect/dispatch.rs::key_ref_of`) classifies the key cell
    /// at run time and answers its own nil-miss trap — the engine's own
    /// probe (`engine/native/map.rs::key_ref`) is static and extracts.
    pub fn bytes_ref(&self) -> Option<&[u8]> {
        match &self.data {
            CellData::Array { items, .. } => {
                let b = items.borrow();
                match b.kind {
                    ArrKind::U8 => Some(unsafe {
                        std::slice::from_raw_parts(b.blk.data(1), b.blk.len as usize)
                    }),
                    _ => None,
                }
            }
            _ => None,
        }
    }
    /// The raw octets of a `bytes` cell — `bytes` is a `u8` array at the
    /// engine level. Panics on any other shape: every caller holds the
    /// `Bytes` fact (the gate's `Bytes` row, a declared crossing type,
    /// or `Own`'s `bytes` arm).
    pub fn bytes_copy(&self) -> Vec<u8> {
        self.seq_bytes_copy()
    }
    /// Content equality of two sequences (`bytes` compares by
    /// content — it is a `u8` array). Element-wise, shallow; each side
    /// reads through its own window.
    pub fn array_eq(&self, other: &CellVal) -> bool {
        let (a, b) = match (&self.data, &other.data) {
            (CellData::Array { items: a, .. }, CellData::Array { items: b, .. }) => {
                (a.borrow(), b.borrow())
            }
            _ => unreachable!("ArrayCmp over non-sequence cells (compiler-guaranteed)"),
        };
        if a.len() != b.len() || a.kind != b.kind {
            return false;
        }
        match a.kind {
            // same kind, same width: narrow kinds compare their packed
            // bytes; the slot kind compares handles/64-bit raw
            ArrKind::Slots => (0..a.len()).all(|i| {
                let (x, y) = (a.slot_at(i), b.slot_at(i));
                Slot::same_ref(x, y)
            }),
            _ => {
                let w = a.width();
                unsafe {
                    std::slice::from_raw_parts(a.blk.data(w), a.len() * w)
                        == std::slice::from_raw_parts(b.blk.data(w), b.len() * w)
                }
            }
        }
    }
    /// A sequence cell's elements, copied. Panics on any other shape:
    /// every caller holds the sequence fact (the gate's array row, the
    /// cohort's own type, or the test's fixture).
    pub fn seq_items_copy(&self) -> Vec<Slot> {
        match &self.data {
            CellData::Array { items, .. } => items.borrow().to_slots(),
            _ => unreachable!("seq_items_copy on a non-array cell (compiler-guaranteed)"),
        }
    }
    /// Copy a `Vec<u8>`/`Array<u8>` cell's packed payload to a flat byte
    /// vector (the `bytes` conversion path); avoids widening through `Slot`.
    /// A window copies its own octets out of the block (the read-through
    /// the clone/concat/host lane rides).
    pub fn seq_bytes_copy(&self) -> Vec<u8> {
        match &self.data {
            CellData::Array { items, .. } => {
                let b = items.borrow();
                match b.kind {
                    ArrKind::U8 => unsafe {
                        std::slice::from_raw_parts(b.blk.data(1), b.blk.len as usize).to_vec()
                    },
                    _ => (0..b.len())
                        .map(|i| b.get(i).map(|s| unsafe { s.i } as u8).unwrap_or(0))
                        .collect(),
                }
            }
            _ => unreachable!("bytes copy on a non-array cell (compiler-guaranteed)"),
        }
    }
}
