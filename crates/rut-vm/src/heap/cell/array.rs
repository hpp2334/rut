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

/// The element run of one array cell: a block, a length, an element
/// capacity, and how to read the bytes back. The block is freed by the
/// release path (never by `Drop` glue — freeing needs the `&Arena` the
/// release walk already holds); blocks never move, so element reads are
/// plain offset math off the block pointer.
pub struct ArrData {
    pub(crate) block: *mut u8,
    pub(crate) len: u32,
    /// element capacity (struct-rounded via the block header)
    pub(crate) cap: u32,
    pub(crate) kind: ArrKind,
}

impl ArrData {
    /// An empty run with room for `cap` elements — the block arrives
    /// zeroed, which IS the zero-fill for `Array<T>(n)`.
    pub(crate) fn new(kind: ArrKind, block: *mut u8, cap: u32) -> ArrData {
        ArrData {
            block,
            len: 0,
            cap,
            kind,
        }
    }

    pub fn len(&self) -> usize {
        self.len as usize
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    fn width(&self) -> usize {
        self.kind.width()
    }

    #[inline]
    fn slot_at(&self, i: usize) -> Slot {
        let p = unsafe { self.block.add(i * self.width()) } as *const Slot;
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
                let e = unsafe { self.block.add(i * self.width()) };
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
        unsafe { *self.block.add(i * self.width() + w) != 0 }
    }

    #[inline]
    fn write_slot(&mut self, i: usize, s: Slot) {
        let p = unsafe { self.block.add(i * self.width()) } as *mut Slot;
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
                    let w = pt.width();
                    let e = self.block.add(i * self.width());
                    if s.r.is_null() {
                        std::ptr::write_bytes(e, 0, w + 1);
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
                        *e.add(w) = 1;
                    }
                }
            }
        }
    }

    pub fn get(&self, i: usize) -> Option<Slot> {
        if i < self.len as usize {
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
        if i >= self.len as usize {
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
        let e = unsafe { self.block.add(i * self.width()) };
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
        let (w, e) = match self.kind {
            ArrKind::Opt(p) => (p.width(), unsafe { self.block.add(i * self.width()) }),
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
            *e.add(w) = 1;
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
    /// declared capacity.
    pub(crate) fn push(&mut self, s: Slot, blocks: &Blocks) {
        if self.len == self.cap {
            let old_len = self.len as usize;
            self.block = blocks.grow(
                self.block,
                old_len * self.width(),
                (old_len + 1) * self.width(),
            );
            self.cap = (blocks.cap_of(self.block) / self.width()) as u32;
        }
        self.write_slot(self.len as usize, s);
        self.len += 1;
    }

    pub fn pop(&mut self) -> Option<Slot> {
        if self.len == 0 {
            return None;
        }
        let v = self.slot_at(self.len as usize - 1);
        self.len -= 1;
        Some(v)
    }

    pub fn to_slots(&self) -> Vec<Slot> {
        (0..self.len as usize).map(|i| self.slot_at(i)).collect()
    }
}

impl CellVal {
    /// The octets of a `bytes` cell as a BORROWED window — the key probe
    /// path (no per-crossing copy; `bytes` is immutable in the language,
    /// so the block cannot move under the borrow). A window reads through
    /// to its backing array. `None` for any other shape.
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
                    ArrKind::U8 => {
                        Some(unsafe { std::slice::from_raw_parts(b.block, b.len as usize) })
                    }
                    _ => None,
                }
            }
            CellData::ArrView { parent, off, len } => {
                let p = cell_of(*parent);
                let CellData::Array { items, .. } = &p.data else {
                    return None;
                };
                let b = items.borrow();
                match b.kind {
                    ArrKind::U8 => Some(unsafe {
                        std::slice::from_raw_parts(b.block.add(*off as usize), *len as usize)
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
    /// content — it is a `u8` array). Element-wise, shallow. Windows
    /// read through (the str view law's content-equality arm,
    /// mirrored): a window side flattens onto its backing, so a
    /// window equals an owned cell with the same octets.
    pub fn array_eq(&self, other: &CellVal) -> bool {
        if matches!(&self.data, CellData::ArrView { .. })
            || matches!(&other.data, CellData::ArrView { .. })
        {
            return self.window_eq(other);
        }
        let (a, b) = match (&self.data, &other.data) {
            (CellData::Array { items: a, .. }, CellData::Array { items: b, .. }) => {
                (a.borrow(), b.borrow())
            }
            _ => unreachable!("ArrayCmp over non-sequence cells (verifier)"),
        };
        if a.len() != b.len() || a.kind != b.kind {
            return false;
        }
        match a.kind {
            // same kind, same width: narrow kinds compare their packed
            // bytes; the slot kind compares handles/64-bit raw
            ArrKind::Slots => (0..a.len as usize).all(|i| {
                let (x, y) = (a.slot_at(i), b.slot_at(i));
                Slot::same_ref(x, y)
            }),
            _ => {
                let w = a.width();
                unsafe {
                    std::slice::from_raw_parts(a.block, a.len as usize * w)
                        == std::slice::from_raw_parts(b.block, b.len as usize * w)
                }
            }
        }
    }
    /// The window side of content equality: each side flattens to
    /// (backing items, offset, length), then element `i` compares
    /// through the bounds-checked accessors — packed stores widen to
    /// slots, the same shallow compare the owned path's slot arm runs.
    fn window_eq(&self, other: &CellVal) -> bool {
        let (a, b) = (Self::seq_parts(self), Self::seq_parts(other));
        a.2 == b.2
            && (0..a.2 as usize).all(|i| {
                let x = a.0.borrow().get(a.1 as usize + i);
                let y = b.0.borrow().get(b.1 as usize + i);
                match (x, y) {
                    (Some(x), Some(y)) => Slot::same_ref(x, y),
                    // both sides are live windows over equal lengths —
                    // the read never leaves the backing (the mint's
                    // bounds law)
                    _ => unreachable!("window_eq read past a live window"),
                }
            })
    }
    /// A sequence side flattened for a read: the backing items, the
    /// element offset, and the length. A window's parent is always the
    /// root backing array (the minting law flattens view-of-view), and
    /// both sides of `array_eq` are sequence cells (its own arm is the
    /// verifier's unreachable).
    fn seq_parts(cell: &CellVal) -> (&std::cell::RefCell<ArrData>, u32, u32) {
        match &cell.data {
            CellData::Array { items, .. } => (items, 0, items.borrow().len() as u32),
            CellData::ArrView { parent, off, len } => match &cell_of(*parent).data {
                CellData::Array { items, .. } => (items, *off, *len),
                _ => unreachable!("a view's parent is the backing array (mint law)"),
            },
            _ => unreachable!("array_eq over non-sequence cells (verifier)"),
        }
    }
    /// A sequence cell's elements, copied. Panics on any other shape:
    /// every caller holds the sequence fact (the gate's array row, the
    /// cohort's own type, or the test's fixture).
    pub fn seq_items_copy(&self) -> Vec<Slot> {
        match &self.data {
            CellData::Array { items, .. } => items.borrow().to_slots(),
            _ => unreachable!("seq_items_copy on a non-array cell (verifier)"),
        }
    }
    /// The element type the array cell was minted under. Panics on any
    /// other shape (see `seq_items_copy`).
    pub fn elem_ty(&self) -> TypeId {
        match &self.data {
            CellData::Array { elem, .. } => *elem,
            _ => unreachable!("elem_ty on a non-array cell (verifier)"),
        }
    }
    /// Copy a `Vec<u8>`/`Array<u8>` cell's packed payload to a flat byte
    /// vector (the `bytes` conversion path); avoids widening through `Slot`.
    /// A window copies its own octets out of the parent's block (offset
    /// ..offset+len) — the read-through the clone/concat/host lane rides.
    /// Panics on any other shape (see `bytes_copy`).
    pub fn seq_bytes_copy(&self) -> Vec<u8> {
        match &self.data {
            CellData::Array { items, .. } => {
                let b = items.borrow();
                match b.kind {
                    ArrKind::U8 => unsafe {
                        std::slice::from_raw_parts(b.block, b.len as usize).to_vec()
                    },
                    _ => (0..b.len())
                        .map(|i| b.get(i).map(|s| unsafe { s.i } as u8).unwrap_or(0))
                        .collect(),
                }
            }
            CellData::ArrView { parent, off, len } => {
                let p = cell_of(*parent);
                let CellData::Array { items, .. } = &p.data else {
                    unreachable!("a view's parent is the backing array (mint law)");
                };
                let b = items.borrow();
                match b.kind {
                    // the window bounds were validated against the
                    // parent's live length at slice time, so off+len
                    // never runs past the block (blocks never move)
                    ArrKind::U8 => unsafe {
                        std::slice::from_raw_parts(b.block.add(*off as usize), *len as usize)
                            .to_vec()
                    },
                    _ => (0..*len as usize)
                        .map(|i| {
                            b.get(*off as usize + i)
                                .map(|s| unsafe { s.i } as u8)
                                .unwrap_or(0)
                        })
                        .collect(),
                }
            }
            _ => unreachable!("bytes copy on a non-array cell (verifier)"),
        }
    }
    /// The raw octets of a `bytes` cell WITHOUT copying — the block
    /// store's own slice (the borrowed key probe, nmap-borrow-probe).
    /// Same lifetime contract as `as_str`/`as_bytes`: blocks never move,
    /// and a crossing's arg register retains the cell for the call's
    /// scope. Answers for a `str` cell or a `u8` array (owned or
    /// windowed — the crossing's `&[u8]` view) and panics otherwise.
    pub fn bytes_view(&self) -> &[u8] {
        match &self.data {
            CellData::Str(v) => v.bytes(),
            CellData::Array { items, .. } if items.borrow().kind == ArrKind::U8 => {
                let d = items.borrow();
                // SAFETY: the block lives as long as the cell (the same
                // contract boundary's `&[u8]` crossing runs on)
                unsafe { std::slice::from_raw_parts(d.block, d.len as usize) }
            }
            CellData::ArrView { parent, off, len } => {
                let p = cell_of(*parent);
                match &p.data {
                    CellData::Array { items, .. } if items.borrow().kind == ArrKind::U8 => {
                        let d = items.borrow();
                        // SAFETY: the block lives as long as the cell —
                        // the view retains the parent, and the window
                        // bounds were validated at slice time
                        unsafe {
                            std::slice::from_raw_parts(d.block.add(*off as usize), *len as usize)
                        }
                    }
                    _ => unreachable!("bytes_view over a non-u8 backing (verifier)"),
                }
            }
            _ => unreachable!("bytes_view on a non-str/bytes cell (verifier)"),
        }
    }
}
