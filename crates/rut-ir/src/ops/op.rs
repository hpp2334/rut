use super::nat::Nat;
use super::{Label, Reg};
use crate::types::{ElemRepr, OptLaw, PrimTy, Repr, TypeId};

#[derive(Clone, Debug, PartialEq)]

pub enum Op {
    /// untyped move (compiler-guaranteed: non-ref type)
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
    /// `==`/`!=` on two `?U` operands — the optional compare: nil equals
    /// only nil; two present values compare by `U`'s law (`law`). One
    /// optional layer; a `??V` chain is composed by the compiler.
    OptCmp {
        eq: bool,
        dst: Reg,
        a: Reg,
        b: Reg,
        law: OptLaw,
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
    /// discards. The pool span IS the callee's parameter list: a method's
    /// receiver is `argv[0]` and arrives as the callee's param 0 (a
    /// uniform copy loop, no special-cased slot).
    Call {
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
    /// `map<K, V>::new()` / `with_capacity(cap)` / the map literal — the
    /// table cell of the map type `ty`, reserved for `cap` entries. An op
    /// carries its type; a native carries values.
    MapNew {
        dst: Reg,
        ty: TypeId,
        cap: Reg,
    },
    /// the `for..of` snapshot: `map`'s live entries as a fresh array of
    /// `ty` — the `(K, V)` pair record — in birth order
    MapEntries {
        dst: Reg,
        map: Reg,
        ty: TypeId,
    },

    ArrNew {
        dst: Reg,
        ty: TypeId,
        len: Reg,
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
        /// `repr` is the element repr — how this op's register meets one
        /// backing element (see `ElemRepr`); the compiler guarantees it
        /// against `TypeTable::elem_of` of the element type.
        repr: ElemRepr,
    }, // bounds trap
    ArrSet {
        arr: Reg,
        idx: Reg,
        val: Reg,
        repr: ElemRepr,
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
        repr: ElemRepr,
    },
    ArrSetF {
        obj: Reg,
        field: u32,
        idx: Reg,
        val: Reg,
        repr: ElemRepr,
    },

    /// enum member value (immortal singleton cell)
    EnumNew {
        dst: Reg,
        ty: TypeId,
        member: u32,
    },

    /// does the box hold a rut value whose runtime type is `ty` → bool
    /// (pure load); a host payload box holds no rut value — false for
    /// every `ty`
    Holds {
        dst: Reg,
        obj: Reg,
        ty: TypeId,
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

    // ---- the future family (the parked-stack law): an op carries its
    // type, a native carries values — the future MINTS are ops, the
    // launch/abort/sleep/race/completer vocabulary are natives. ----
    /// mint a cold `Future<T>` over the body `func` — the thunk is a
    /// closure cell over the pooled argument registers (the
    /// MakeClosure law); `dst`'s declared type is `Future<T>` where `T`
    /// is the body's return type.
    MakeFuture {
        dst: Reg,
        func: u32,
        argv_off: u32,
        argc: u16,
    },
    /// the interface twin of `MakeFuture` — `func` is read from
    /// `vtables[recv_ty][slot]` by `CallI`'s receiver law.
    MakeFutureI {
        dst: Reg,
        slot: u32,
        argv_off: u32,
        argc: u16,
    },
    /// the await: park the running task's call stack on the future;
    /// `dst` takes the answer.
    Await {
        fut: Reg,
        dst: Reg,
    },
    /// mint a RUNNING future over a host async fn's state cell (the
    /// `opaque` a `<name>__start` row answered) and its three rows.
    HostFuture {
        dst: Reg,
        cell: Reg,
        poll: u32,
        take: u32,
        cancel: u32,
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
    /// `StrCharAt`): answers the u32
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

// ---- operand-pool spans ----

impl Op {
    /// The `(off, argc)` span this op reads from its function's `argv`
    /// pool, if it has one.
    pub fn argv_span(&self) -> Option<(u32, u16)> {
        Some(match self {
            Op::Call { argv_off, argc, .. }
            | Op::CallI { argv_off, argc, .. }
            | Op::CallNat { argv_off, argc, .. }
            | Op::CallFn { argv_off, argc, .. }
            | Op::MakeRecord { argv_off, argc, .. }
            | Op::ArrLit { argv_off, argc, .. }
            | Op::MakeClosure { argv_off, argc, .. }
            | Op::MakeFuture { argv_off, argc, .. }
            | Op::MakeFutureI { argv_off, argc, .. } => (*argv_off, *argc),
            _ => return None,
        })
    }

    /// Mutable span — for the rewriter that re-interns a remapped list.
    pub fn argv_span_mut(&mut self) -> Option<(&mut u32, &mut u16)> {
        Some(match self {
            Op::Call { argv_off, argc, .. }
            | Op::CallI { argv_off, argc, .. }
            | Op::CallNat { argv_off, argc, .. }
            | Op::CallFn { argv_off, argc, .. }
            | Op::MakeRecord { argv_off, argc, .. }
            | Op::ArrLit { argv_off, argc, .. }
            | Op::MakeClosure { argv_off, argc, .. }
            | Op::MakeFuture { argv_off, argc, .. }
            | Op::MakeFutureI { argv_off, argc, .. } => (argv_off, argc),
            _ => return None,
        })
    }
}

/// The narrow-op law: no variant owns a heap allocation, so the dispatch
/// stream stays dense.
/// The narrow-op law: pooled operands, no per-op heap allocation, and a
/// stride that measures clean in the dispatch loop (see `Op::Pad`).
const _: () = assert!(std::mem::size_of::<Op>() == 24, "Op must stay 24 bytes");
