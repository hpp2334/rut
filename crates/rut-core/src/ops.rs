//! Typed bytecode ops. Registers are u16 indices into a
//! per-frame `Vec<Slot>`; every register has a static type in the function
//! signature; the verifier re-checks at load.
//!
//! ## Operand pools
//!
//! Ops are exactly 24 bytes (a deliberate pin — see `Op::Pad`): no
//! variant owns a heap allocation, and the stride stays off the pow2
//! collision path in the dispatch loop. The
//! variadic operand lists — call arguments, record/array/capture element
//! registers, branch tables — live in **per-function pools**
//! (`FuncCode::argv` for `Reg` lists, `FuncCode::labels` for `Label`
//! tables); the op carries an `(off, argc)` span into its owning
//! function's pool. Pools are append-only and deduplicated at build
//! time, so repeated argument shapes share one entry, and the empty
//! list is always the span `(0, 0)` (never stored). `argc` is u16
//! because a list can name at most as many registers as the u16
//! register file holds; the emitter rejects literals beyond that.
//!
//! Scalar operations are one opcode *per operation*, with the kind (int vs
//! float) in the opcode and the width in the `prim` operand — `addf`/`addi`,
//! not a generic `arith{op, ty}` the VM has to switch on. The frontend
//! resolves `prim`, so there is no `specialize` pass and no runtime `op`
//! selector ("the opcode selects the type").

use crate::types::{PrimTy, Repr, TypeId};

pub type Reg = u16;
pub type Label = u32;

/// Sentinel for "no register" in optional operands (call `dst`, native
/// `recv`): a function's register file can never reach index u16::MAX
/// (the emitter caps it), so the value is unambiguous. Mandatory
/// operands never carry it — the load verifier rejects any register
/// index ≥ the file size, which `NOREG` always is.
pub const NOREG: Reg = u16::MAX;

/// `Option<Reg>` → sentinel (for building ops).
pub fn opt_reg(o: Option<Reg>) -> Reg {
    o.unwrap_or(NOREG)
}

/// Sentinel → `Option<Reg>` (for consuming ops).
pub fn reg_opt(r: Reg) -> Option<Reg> {
    if r == NOREG {
        None
    } else {
        Some(r)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArithOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CmpOp {
    Eq,
    Ne,
    Lt,
    Gt,
    Le,
    Ge,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BitOp {
    And,
    Or,
    Xor,
    Shl,
    Shr,
    /// wrapping `calc::wrapping_shl`: left shift
    /// truncated to the operand width — never traps, unlike `Shl`
    WrapShl,
}

/// Compiler-lowered native methods: the operations
/// the integer primitives' own `primitive` bodies declare and the frontend expands
/// inline at the method call (`x.wrapping_add(y)`) instead of calling —
/// wrapping, saturating and checked integer arithmetic. The id travels in
/// the module surface (no `FuncCode`); `rut-lir` owns the lowering,
/// keyed off the receiver's primitive width.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Intrinsic {
    WrappingAdd,
    WrappingSub,
    WrappingMul,
    WrappingShl,
    SaturatingAdd,
    SaturatingSub,
    SaturatingMul,
    CheckedAdd,
    CheckedSub,
    CheckedMul,
}

/// Internal natives reached via `CallNat` — things rut
/// spells with a name are natives, never ops (str/concat, `[T]`'s named API,
/// the host print sink).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Nat {
    /// per-type formatting (the `f""` desugaring)
    Str,
    /// str.concat(parts...)
    Concat,
    StrLen, // s.len() — the codepoint count
    ArrLen, // Array<T>.len()/bytes.len() — the heap sequence's runtime length
    /// join every element of an `Array<str>` (one sizing pass, one alloc)
    StrJoin,
    /// `s.slice(from, to)` — an O(1) view into the string's octets:
    /// codepoint-indexed bounds, byte offsets inside
    StrSlice,
    /// `v.slice(from, to)` — an O(1) array window:
    /// recv = the backing array, args = [from, to, live_len]; the result
    /// is an `ArrView` cell the caller boxes as the `?[T]`
    ArrSlice,
    /// `capture_stacktrace()`: the
    /// frame walk — RAW frames into a fresh `StackTrace` cell at dst,
    /// no recv, no args
    CaptureTrace,
    /// `StackTrace.len(self)` — the frame count (O(1))
    TraceLen,
    /// `StackTrace.name(self, i)` — frame i's function name, resolved
    /// lazily against the loaded program's interner
    TraceName,
    /// `StackTrace.line(self, i)` — frame i's call-site line (0 when
    /// stripped)
    TraceLine,
    /// `StackTrace.col(self, i)` — frame i's call-site column (0 when
    /// stripped)
    TraceCol,
    /// `StackTrace.render(self)` — the symbolication string,
    /// one whole-trace pass
    TraceRender,
    /// `s.starts_with(head)` — the prefix test at the string's start,
    /// compared host-side (no per-char str cells)
    StrStartsWith,
    /// `str.from_code(n)` — the 1-codepoint `str` for codepoint `n`
    /// (the char exorcism: the old `Nat::Str` char arm keyed on the now
    /// dead `PrimTy::Char` static type; the codepoint rides a plain u32
    /// register, so the native says what it is)
    StrFromCode,
    /// `bytes.concat(a, b)` — the fresh owned join: concatenation
    /// materializes, both operands' window bytes copy out (views
    /// flatten to owned). recv = the first operand, args = [the
    /// second], dst = the fresh buffer. Appended LAST — nat tags are
    /// positional (`as u8` is the wire encoding; v19's shift law).
    /// The copy escapes retired with the ambient-vocabulary flip: the
    /// old `Nat::BytesClone` (the `b.clone()` member) and `Nat::StrScan`
    /// (the fused json tokenizer scan) left the enum mid-run and every
    /// later tag shifted down — the v28 bump refuses the artifacts that
    /// carry the old tags.
    BytesConcat,
    /// `decode_utf8_lossy(b) -> str` — the lossy decode: invalid bytes
    /// yield U+FFFD, one replacement per maximal invalid subsequence
    /// (`String::from_utf8_lossy`'s law). recv = the bytes,
    /// no args, dst = the fresh str. Appended LAST — nat tags are
    /// positional (`as u8` is the wire encoding; v19's shift law).
    /// (The strict decode rides `Op::DecodeUtf8` — it needs the error
    /// channel, and an op carries its type.)
    DecodeUtf8Lossy,
    /// `a.push(v)` on a growable `[T]` — append + grow: the receiver is
    /// the array cell, args = [the element], dst = a dead nil temp. A
    /// ref element is retained by the native; growth is charged against
    /// the heap budget and keeps `CellVal::bytes` in sync. Appended LAST
    /// — nat tags are positional (`as u8` is the wire encoding; v19's
    /// shift law).
    ArrPush,
    /// `a.pop()` on a growable `[T]` — remove last; empty traps. recv =
    /// the array cell, no args, dst = the removed element (a ref is
    /// transferred to the caller; the primitive-optional store mints a
    /// proper `?prim`). Appended LAST — nat tags are positional (`as u8`
    /// is the wire encoding; v19's shift law).
    ArrPop,
    // ---- the keyed table `map<K, V>` family (appended LAST: nat tags
    // are positional; the wire encodes `as u8`) -----------------------
    /// mint a map cell — argv `[cap: i32, ty: u32]`, the map type id
    /// carrying `K`/`V`; `dst` is the map
    TableNew,
    /// insert or replace — argv `[key]` (unit map) or `[key, val_box]`;
    /// `dst` answers `newly`
    TablePut,
    /// lookup — argv `[key]`; `dst` is the stored `?V` box, null on a miss
    TableGet,
    /// membership — argv `[key]`; `dst` is bool
    TableHas,
    /// remove — argv `[key]`; `dst` answers whether it was present
    TableRemove,
    /// live entry count — `dst` is i32
    TableLen,
    /// the `for..of` snapshot — argv `[tuple_ty: u32]`; `dst` is a fresh
    /// `[(K, V)]` array in birth order
    TableEntries,
    // ---- the float math surface (appended LAST: nat tags are
    // positional; the wire encodes `as u8`) --------------------------
    // 27 members × two widths: `F64Sqrt..F64Signum` then the f32
    // twins. Per-width because the f32 slot is WIDENED at rest (a
    // register holds an f64) — the width rides the op, never the
    // value, exactly the `AddF { prim }` law. The one execution home
    // is `rut-vm`'s `native/float.rs`; the one lowering table is
    // `rut_core::binary::float_member`.
    /// `x.sqrt()` through `x.signum()` — the f64 rows: the Rust method
    /// on the widened slot (`pow` → `powf`, `fma` → `mul_add`,
    /// `signum` keeps the JS `Math.sign` law). recv = the receiver,
    /// args = the member's operand tail, `dst` is the f64 answer.
    F64Sqrt,
    F64Floor,
    F64Ceil,
    F64Round,
    F64Trunc,
    F64Exp,
    F64Ln,
    F64Log2,
    F64Log10,
    F64Sin,
    F64Cos,
    F64Tan,
    F64Asin,
    F64Acos,
    F64Atan,
    F64Sinh,
    F64Cosh,
    F64Tanh,
    /// `x.pow(y)` — `f64::powf(y)`
    F64Pow,
    /// `x.atan2(y)` — the receiver is the `y` of `atan2(y, x)`
    /// (`f64::atan2(y)`; the old host row's operand order)
    F64Atan2,
    F64Hypot,
    F64Copysign,
    /// `x.fma(y, z)` — `x.mul_add(y, z)`
    F64Fma,
    F64Abs,
    F64Min,
    F64Max,
    /// JS `Math.sign` law: ±0 stay 0, NaN passes through
    F64Signum,
    /// the f32 twins: the same members, computed through the `f32`
    /// method and stored WIDENED (read the slot, round through `f32`,
    /// `Slot::float` the widened answer — the arithmetic law)
    F32Sqrt,
    F32Floor,
    F32Ceil,
    F32Round,
    F32Trunc,
    F32Exp,
    F32Ln,
    F32Log2,
    F32Log10,
    F32Sin,
    F32Cos,
    F32Tan,
    F32Asin,
    F32Acos,
    F32Atan,
    F32Sinh,
    F32Cosh,
    F32Tanh,
    F32Pow,
    F32Atan2,
    F32Hypot,
    F32Copysign,
    F32Fma,
    F32Abs,
    F32Min,
    F32Max,
    F32Signum,
}

#[derive(Clone, Debug, PartialEq)]

pub enum Op {
    /// untyped move (verifier: non-ref type)
    Mov {
        dst: Reg,
        src: Reg,
    },
    /// ref move: retain new, release old
    MovRef {
        dst: Reg,
        src: Reg,
    },
    /// const-pool load
    Const {
        dst: Reg,
        k: u32,
    },
    /// raw scalar const (i64 bits / f64 bits / bool) — folded form
    ConstRaw {
        dst: Reg,
        bits: u64,
    },

    Not {
        dst: Reg,
        a: Reg,
    }, // bool !
    /// Scalar arithmetic/bitwise/compare are one opcode *per operation*,
    /// with the kind (int vs float) in the opcode and the width in `prim`
    /// ("the opcode selects the type"). The VM never consults the
    /// type table, and there is no runtime `op` selector.
    AddF {
        prim: PrimTy,
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    SubF {
        prim: PrimTy,
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    MulF {
        prim: PrimTy,
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    DivF {
        prim: PrimTy,
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    ModF {
        prim: PrimTy,
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    NegF {
        prim: PrimTy,
        dst: Reg,
        a: Reg,
    },
    EqF {
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    NeF {
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    LtF {
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    GtF {
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    LeF {
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    GeF {
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    AddI {
        prim: PrimTy,
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    SubI {
        prim: PrimTy,
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    MulI {
        prim: PrimTy,
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    DivI {
        prim: PrimTy,
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    ModI {
        prim: PrimTy,
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    WAddI {
        prim: PrimTy,
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    WSubI {
        prim: PrimTy,
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    WMulI {
        prim: PrimTy,
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    AndI {
        prim: PrimTy,
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    OrI {
        prim: PrimTy,
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    XorI {
        prim: PrimTy,
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    ShlI {
        prim: PrimTy,
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    ShrI {
        prim: PrimTy,
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    WrapShlI {
        prim: PrimTy,
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    /// int compare — `prim` selects signed vs unsigned ordering; bool/char
    /// compare through here as well (their slot is an integer)
    EqI {
        prim: PrimTy,
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    NeI {
        prim: PrimTy,
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    LtI {
        prim: PrimTy,
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    GtI {
        prim: PrimTy,
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    LeI {
        prim: PrimTy,
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    GeI {
        prim: PrimTy,
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    NegI {
        prim: PrimTy,
        dst: Reg,
        a: Reg,
    },
    /// string content compare — used for ==/!= on string
    StrCmp {
        eq: bool,
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    /// bytes content compare — used for ==/!= on bytes
    ArrayCmp {
        eq: bool,
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    /// cell identity compare — used for ==/!= on ref types
    RefEq {
        eq: bool,
        dst: Reg,
        a: Reg,
        b: Reg,
    },

    Jmp {
        target: Label,
    },
    Br {
        cond: Reg,
        then_t: Label,
        else_t: Label,
    },
    /// `when` on enums / downcast chains — arms in the
    /// function's `labels` pool: `labels[table_off..table_off + count]`
    BrTable {
        idx: Reg,
        table_off: u32,
        count: u16,
        default: Label,
    },

    /// direct call (free fns + struct methods + closure-entry direct calls)
    /// — argument registers in the function's `argv` pool; `dst == NOREG`
    /// discards
    Call {
        func: u32,
        argv_off: u32,
        argc: u16,
        dst: Reg,
    },
    /// direct method call — the receiver is `argv[0]`: it arrives as the
    /// callee's param 0, so the pool entry is exactly the callee's
    /// parameter list (a uniform copy loop, no special-cased slot)
    CallM {
        func: u32,
        argv_off: u32,
        argc: u16,
        dst: Reg,
    },
    /// trait vtable call — the vtable form of the two-rule dispatch law:
    /// origins multiple, the call consults the value's
    /// descriptor; `slot` is a global trait-method
    /// slot id; the receiver is `argv[0]`
    CallI {
        slot: u32,
        argv_off: u32,
        argc: u16,
        dst: Reg,
    },
    /// native module call — `recv == NOREG` for free
    /// functions
    CallNat {
        nat: Nat,
        recv: Reg,
        argv_off: u32,
        argc: u16,
        dst: Reg,
    },
    /// call through an fn-typed value (closures)
    CallFn {
        fval: Reg,
        argv_off: u32,
        argc: u16,
        dst: Reg,
    },
    Ret {
        val: Option<Reg>,
    },

    /// mint a value cell (the `Self { .. }` / record literal)
    /// — fields follow via SetF
    NewCell {
        dst: Reg,
        ty: TypeId,
    },
    /// fused record literal: allocate and initialize every field in one op
    /// (`argv[argv_off + i]` is field `i`, in declaration order). Replaces
    /// the `NewCell` + N×`SetF` + `MovRef` sequence.
    MakeRecord {
        dst: Reg,
        ty: TypeId,
        argv_off: u32,
        argc: u16,
    },
    /// `repr` is the field's baked representation (removes the runtime
    /// field-type lookup + `is_ref`); `field` is the declaration index.
    GetF {
        dst: Reg,
        obj: Reg,
        field: u32,
        repr: Repr,
    },
    SetF {
        obj: Reg,
        field: u32,
        val: Reg,
        repr: Repr,
    },
    /// `own(x)` payload copy: data payload memcpy with
    /// handle-field retains; buffers clone; strings clone
    Own {
        dst: Reg,
        src: Reg,
        ty: TypeId,
    },
    /// `T → ?T`: box `v` into a fresh one-slot cell — the
    /// result is a nil-able `?T` (`ty` is the nullable's own type). The
    /// box ALIASES `v`'s cell (share, never copy); primitives copy bits.
    MakeOpt {
        dst: Reg,
        src: Reg,
        ty: TypeId,
    },
    /// `Weak.new(v)`: mint a WeakBox side cell holding an
    /// UNRETAINED slot word to `v`'s cell. `ty` is the instantiated
    /// `Weak<elem>` id (the MakeOpt law: the op carries its type — the
    /// natives' CallNat form cannot). Traps on a nil `v` ("weak on nil").
    WeakNew {
        dst: Reg,
        src: Reg,
        ty: TypeId,
    },
    /// `w.upgrade()`: the live referent retained into a
    /// fresh `?elem` box (`ty` is the `?elem` id), or the NULL SLOT when
    /// the referent died — a true `nil`, never a box containing nil.
    WeakUpgrade {
        recv: Reg,
        dst: Reg,
        ty: TypeId,
    },
    /// `decode_utf8(b) -> (?str, ?str)` — the STRICT decode with an
    /// error channel: success is `(Some str, nil)`, failure is
    /// `(nil, "invalid UTF-8 at octet {i}")` — exactly one leg non-nil.
    /// `ty` is the tuple's own id (the MakeOpt law: the op carries its
    /// type — the natives' CallNat form cannot).
    DecodeUtf8 {
        dst: Reg,
        src: Reg,
        ty: TypeId,
    },

    ArrNew {
        dst: Reg,
        ty: TypeId,
        len: Reg,
        repr: Repr,
    }, // Array<T>(n) zeroed
    ArrLit {
        dst: Reg,
        ty: TypeId,
        argv_off: u32,
        argc: u16,
    }, // array literal
    ArrGet {
        dst: Reg,
        arr: Reg,
        idx: Reg,
        repr: Repr,
    }, // bounds trap
    ArrSet {
        arr: Reg,
        idx: Reg,
        val: Reg,
        repr: Repr,
    },
    /// fused `obj.field[idx]` / `obj.field[idx] = val` — `field` is a known
    /// `Array<T>` handle, read as a *borrow* (no retain/release): the owner
    /// record keeps it alive for the duration of the access. This is the
    /// `record.field[i]` element path, so indexing a field-array costs one
    /// op, not a field read per element.
    ArrGetF {
        dst: Reg,
        obj: Reg,
        field: u32,
        idx: Reg,
        repr: Repr,
    },
    ArrSetF {
        obj: Reg,
        field: u32,
        idx: Reg,
        val: Reg,
        repr: Repr,
    },

    /// enum member value (immortal singleton cell)
    EnumNew {
        dst: Reg,
        ty: TypeId,
        member: u32,
    },

    /// read a handle's runtime TypeId → u32 (pure load)
    TidOf {
        dst: Reg,
        obj: Reg,
    },
    /// extract an Opaque box's payload as the statically known T — traps
    /// on TypeId mismatch; the compiler guards
    Unbox {
        dst: Reg,
        box_: Reg,
        ty: TypeId,
    },
    /// opaque(v) — box mint (internal native in RFC terms; an op here
    /// because it needs no name resolution)
    Box {
        dst: Reg,
        val: Reg,
        ty: TypeId,
    },

    /// closure literal: { func, captures } (v1 captures by
    /// value; by-ref capture lands with coroutine frames) —
    /// capture registers in the function's `argv` pool
    MakeClosure {
        dst: Reg,
        func: u32,
        argv_off: u32,
        argc: u16,
    },

    /// panic(msg) — the engine abort
    Panic {
        msg: Reg,
    },

    /// explicit numeric conversion `i32(x)` etc — always a call, never an
    /// operator; narrowing traps when the value doesn't fit
    Conv {
        dst: Reg,
        src: Reg,
        from: PrimTy,
        to: PrimTy,
    },
    /// string codepoint read (the char exorcism's re-spell of the old
    /// `StrCharAt`, which moved the wire at VERSION 12): answers the u32
    /// CODEPOINT directly — the dst register is a u32 (never a char
    /// intermediate; the slot already carried the codepoint as bits).
    /// Bounds trap (the `slice` law). Used by `s.code()`, `s.code_at(i)`,
    /// the encode walker, and str indexing.
    StrCodeAt {
        dst: Reg,
        s: Reg,
        idx: Reg,
    },

    /// fuel-check no-op back-edge marker (loop back-edges are
    /// natural checkpoints) — emitted at loop heads
    LoopHead,
    /// Layout pin — never constructed. The enum is deliberately 24 bytes,
    /// not the natural 16: in the threaded dispatch loop the op-stream
    /// loads alias against the register-file stores when the op stride is
    /// a small power of two (measured on this µarch: 16/32-byte ops cost
    /// intloop +13%; 24/40/64 are clean). 24 keeps the pooled form 40%
    /// narrower than the array-carrying layout it replaces while staying
    /// off the collision stride. The size assert below pins it.
    #[allow(dead_code)]
    Pad {
        p: [u32; 5],
    },
}

// ---- specialized scalar-op constructors ----
//
// The frontend resolves `prim` before emitting, so it names the exact opcode
// directly — no separate `specialize` pass and no runtime `op` selector.
// `is_float` picks the int/float family; `prim` carries the width.

/// Trapping arithmetic (`+ - * / %`) for int or float `prim`.
pub fn arith(op: ArithOp, prim: PrimTy, dst: Reg, a: Reg, b: Reg) -> Op {
    if prim.is_float() {
        match op {
            ArithOp::Add => Op::AddF { prim, dst, a, b },
            ArithOp::Sub => Op::SubF { prim, dst, a, b },
            ArithOp::Mul => Op::MulF { prim, dst, a, b },
            ArithOp::Div => Op::DivF { prim, dst, a, b },
            ArithOp::Mod => Op::ModF { prim, dst, a, b },
        }
    } else {
        match op {
            ArithOp::Add => Op::AddI { prim, dst, a, b },
            ArithOp::Sub => Op::SubI { prim, dst, a, b },
            ArithOp::Mul => Op::MulI { prim, dst, a, b },
            ArithOp::Div => Op::DivI { prim, dst, a, b },
            ArithOp::Mod => Op::ModI { prim, dst, a, b },
        }
    }
}

/// Wrapping arithmetic (`calc::wrapping_add/sub/mul`) — a no-op for
/// floats. `&/`/`&%` were never spellable, so there is no wrapping div/rem.
pub fn wrap_arith(op: ArithOp, prim: PrimTy, dst: Reg, a: Reg, b: Reg) -> Op {
    if prim.is_float() {
        return arith(op, prim, dst, a, b);
    }
    match op {
        ArithOp::Add => Op::WAddI { prim, dst, a, b },
        ArithOp::Sub => Op::WSubI { prim, dst, a, b },
        ArithOp::Mul => Op::WMulI { prim, dst, a, b },
        ArithOp::Div | ArithOp::Mod => unreachable!("no wrapping division"),
    }
}

pub fn bitop(op: BitOp, prim: PrimTy, dst: Reg, a: Reg, b: Reg) -> Op {
    match op {
        BitOp::And => Op::AndI { prim, dst, a, b },
        BitOp::Or => Op::OrI { prim, dst, a, b },
        BitOp::Xor => Op::XorI { prim, dst, a, b },
        BitOp::Shl => Op::ShlI { prim, dst, a, b },
        BitOp::Shr => Op::ShrI { prim, dst, a, b },
        BitOp::WrapShl => Op::WrapShlI { prim, dst, a, b },
    }
}

/// Compare. Floats compare in the f64 slot (no width); ints carry `prim` so
/// unsigned widths order unsigned; bool/char compare as their integer slot.
pub fn cmpop(op: CmpOp, prim: PrimTy, dst: Reg, a: Reg, b: Reg) -> Op {
    if prim.is_float() {
        match op {
            CmpOp::Eq => Op::EqF { dst, a, b },
            CmpOp::Ne => Op::NeF { dst, a, b },
            CmpOp::Lt => Op::LtF { dst, a, b },
            CmpOp::Gt => Op::GtF { dst, a, b },
            CmpOp::Le => Op::LeF { dst, a, b },
            CmpOp::Ge => Op::GeF { dst, a, b },
        }
    } else {
        match op {
            CmpOp::Eq => Op::EqI { prim, dst, a, b },
            CmpOp::Ne => Op::NeI { prim, dst, a, b },
            CmpOp::Lt => Op::LtI { prim, dst, a, b },
            CmpOp::Gt => Op::GtI { prim, dst, a, b },
            CmpOp::Le => Op::LeI { prim, dst, a, b },
            CmpOp::Ge => Op::GeI { prim, dst, a, b },
        }
    }
}

pub fn negop(prim: PrimTy, dst: Reg, a: Reg) -> Op {
    if prim.is_float() {
        Op::NegF { prim, dst, a }
    } else {
        Op::NegI { prim, dst, a }
    }
}

// ---- operand-pool spans ----

impl Op {
    /// The `(off, argc)` span this op reads from its function's `argv`
    /// pool, if it has one.
    pub fn argv_span(&self) -> Option<(u32, u16)> {
        Some(match self {
            Op::Call { argv_off, argc, .. }
            | Op::CallM { argv_off, argc, .. }
            | Op::CallI { argv_off, argc, .. }
            | Op::CallNat { argv_off, argc, .. }
            | Op::CallFn { argv_off, argc, .. }
            | Op::MakeRecord { argv_off, argc, .. }
            | Op::ArrLit { argv_off, argc, .. }
            | Op::MakeClosure { argv_off, argc, .. } => (*argv_off, *argc),
            _ => return None,
        })
    }

    /// Mutable span — for the rewriter that re-interns a remapped list.
    pub fn argv_span_mut(&mut self) -> Option<(&mut u32, &mut u16)> {
        Some(match self {
            Op::Call { argv_off, argc, .. }
            | Op::CallM { argv_off, argc, .. }
            | Op::CallI { argv_off, argc, .. }
            | Op::CallNat { argv_off, argc, .. }
            | Op::CallFn { argv_off, argc, .. }
            | Op::MakeRecord { argv_off, argc, .. }
            | Op::ArrLit { argv_off, argc, .. }
            | Op::MakeClosure { argv_off, argc, .. } => (argv_off, argc),
            _ => return None,
        })
    }

    /// The `(off, count)` span this op reads from its function's `labels`
    /// pool (`BrTable` only).
    pub fn label_span(&self) -> Option<(u32, u16)> {
        match self {
            Op::BrTable {
                table_off, count, ..
            } => Some((*table_off, *count)),
            _ => None,
        }
    }
}

/// The narrow-op law: no variant owns a heap allocation, so the dispatch
/// stream stays dense.
/// The narrow-op law: pooled operands, no per-op heap allocation, and a
/// stride that measures clean in the dispatch loop (see `Op::Pad`).
const _: () = assert!(std::mem::size_of::<Op>() == 24, "Op must stay 24 bytes");
