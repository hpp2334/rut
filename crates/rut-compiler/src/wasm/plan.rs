//! The compiler-private structured backend plan: typed IR lowered to a
//! three-address, ownership-explicit instruction list. Sync bodies emit
//! this plan with wasm structured control; async bodies lower to the same
//! operation vocabulary inside a state-machine function.

use rut_ir::types::{PrimTy, TypeId};

use crate::keyed::BodyKey;

pub(crate) type Slot = u32;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum WasmTy {
    I32,
    I64,
    F32,
    F64,
}

impl WasmTy {
    pub(crate) fn of_type(ctx: &crate::wasm::ctx::Ctx<'_>, ty: TypeId) -> WasmTy {
        match ctx.kind(ty) {
            Some(rut_ir::types::TyKind::Prim(PrimTy::I64))
            | Some(rut_ir::types::TyKind::Prim(PrimTy::U64)) => WasmTy::I64,
            Some(rut_ir::types::TyKind::Prim(PrimTy::F32)) => WasmTy::F32,
            Some(rut_ir::types::TyKind::Prim(PrimTy::F64)) => WasmTy::F64,
            _ => WasmTy::I32,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct SlotInfo {
    pub(crate) ty: TypeId,
    pub(crate) wasm: WasmTy,
    /// owning slot (ref types cleaned up at frame exit); borrowed capture
    /// slots are excluded from cleanup.
    pub(crate) owned: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UnOp {
    Neg,
    Not,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    And,
    Or,
    Xor,
    Shl,
    Shr,
    Lt,
    Gt,
    Le,
    Ge,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EqMode {
    Eq,
    Ne,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum IndexKind {
    Array,
    Str,
    Bytes,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum IntMethod {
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StrOp {
    Len,
    Slice,
    CodeAt,
    StartsWith,
    FromCode,
    Join,
    Concat,
    ConcatAccum,
    FromVal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BytesOp {
    NewZeroed,
    FromArray,
    Concat,
}

/// One call to a `rut:runtime` export. Arguments are read from slots and
/// converted to the export's wasm ABI as the runtime functions expect:
/// scalar values become i64 ABI bits where the export takes bits, refs
/// become i32 handles, descriptors become i32 constants.
#[derive(Clone, Debug)]
pub(crate) struct RuntimeCall {
    pub(crate) dst: Option<(Slot, RetKind)>,
    pub(crate) name: &'static str,
    pub(crate) args: Vec<RArg>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum RArg {
    /// raw wasm value of the slot (same wasm type as the export param)
    Raw(Slot),
    /// i64 ABI bits of the slot's semantic type
    Bits(Slot, TypeId),
    I32(i32),
    I64(i64),
    Desc(TypeId),
    /// i32 raw value promoted to ABI bits of `ty` (decode opt fields)
    BitsFromI32(Slot, TypeId),
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum RetKind {
    /// raw wasm result matching dst slot's wasm type
    Raw,
    /// i32 handle -> ref slot (owned result)
    OwnedHandle,
    /// i64 ABI bits of `ty` decoded into dst slot (owned if ref)
    Bits(TypeId),
    /// i64 ABI bits of `ty` decoded into dst slot (borrowed if ref: retain)
    BorrowedBits(TypeId),
    /// i32 scalar/bool result normalized into dst slot's type
    Scalar(TypeId),
}

/// One funcref-table entry kind. Indexes are assigned after lowering.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum TableTarget {
    /// closure wrapper for a lambda/child body: `(closure, params..) -> ret`
    Lambda(BodyKey),
    /// zero-capture closure wrapper calling a direct body
    FnValue(BodyKey),
    /// async release thunk `(state_ptr) -> ()`
    Release(BodyKey),
    /// `[disposal]` body thunk `(value_ptr) -> ()`
    Disposal(u32),
    /// uniform interface adapter `(args_ptr, args_len) -> i32`
    Interface(u32),
}

#[derive(Clone, Debug)]
pub(crate) enum Stmt {
    ConstStr {
        dst: Slot,
        val: String,
    },
    ConstI32 {
        dst: Slot,
        val: i32,
    },
    ConstI64 {
        dst: Slot,
        val: i64,
    },
    ConstF32 {
        dst: Slot,
        val: f32,
    },
    ConstF64 {
        dst: Slot,
        val: f64,
    },
    /// write zero as a *releasing* overwrite of dst
    Zero {
        dst: Slot,
    },
    /// write zero and forget the old value (move transfer)
    Clear {
        dst: Slot,
    },
    /// borrow-copy a handle into dst with a retain (ref slots only)
    RetainCopy {
        dst: Slot,
        src: Slot,
    },
    /// dst = src, clearing src without releasing it; releases old dst if ref
    Move {
        dst: Slot,
        src: Slot,
    },
    Unary {
        dst: Slot,
        op: UnOp,
        src: Slot,
        ty: TypeId,
    },
    Binary {
        dst: Slot,
        op: BinOp,
        a: Slot,
        b: Slot,
        ty: TypeId,
    },
    Eq {
        dst: Slot,
        mode: EqMode,
        a: Slot,
        b: Slot,
        ty: TypeId,
    },
    Cast {
        dst: Slot,
        from: TypeId,
        to: TypeId,
        src: Slot,
    },
    CastI64Low {
        dst: Slot,
        src: Slot,
    },
    CastI64High {
        dst: Slot,
        src: Slot,
    },
    TypeId {
        dst: Slot,
        ty: TypeId,
    },
    MakeOpt {
        dst: Slot,
        opt_ty: TypeId,
        src: Slot,
    },
    DerefOpt {
        dst: Slot,
        opt_ty: TypeId,
        src: Slot,
    },
    MakeRecord {
        dst: Slot,
        ty: TypeId,
        fields: Vec<Slot>,
    },
    ArrayNew {
        dst: Slot,
        ty: TypeId,
        cap: Option<Slot>,
    },
    ArrayPush {
        arr: Slot,
        val: Slot,
        elem_ty: TypeId,
    },
    ArrayLen {
        dst: Slot,
        arr: Slot,
        recv_ty: TypeId,
    },
    ArrayGet {
        dst: Slot,
        arr: Slot,
        idx: Slot,
        elem_ty: TypeId,
    },
    ArraySet {
        arr: Slot,
        idx: Slot,
        val: Slot,
        elem_ty: TypeId,
    },
    ArrayPop {
        dst: Slot,
        arr: Slot,
        elem_ty: TypeId,
    },
    ArraySlice {
        dst: Slot,
        arr: Slot,
        from: Slot,
        to: Slot,
    },
    MapNew {
        dst: Slot,
        ty: TypeId,
    },
    MapPut {
        dst: Option<Slot>,
        map: Slot,
        key: Slot,
        val: Option<Slot>,
        key_ty: TypeId,
        val_ty: TypeId,
    },
    MapGet {
        dst: Slot,
        map: Slot,
        key: Slot,
        val_ty: TypeId,
        opt_ty: TypeId,
    },
    MapHas {
        dst: Slot,
        map: Slot,
        key: Slot,
    },
    MapRemove {
        dst: Slot,
        map: Slot,
        key: Slot,
    },
    /// Snapshot a map's entries into the internal reflect pair array.
    MapEntries {
        dst: Slot,
        map: Slot,
        map_ty: TypeId,
        arr_ty: TypeId,
    },
    /// Extract one key/value field from a reflect entry pair.
    MapEntryField {
        dst: Slot,
        pair: Slot,
        field: u32,
        ty: TypeId,
    },
    Str {
        dst: Slot,
        op: StrOp,
        recv: Option<Slot>,
        args: Vec<Slot>,
        arg_ty: Option<TypeId>,
    },
    Bytes {
        dst: Slot,
        op: BytesOp,
        recv: Option<Slot>,
        args: Vec<Slot>,
        arr_ty: Option<TypeId>,
        tuple_ty: Option<TypeId>,
    },
    BytesIndex {
        dst: Slot,
        bytes: Slot,
        idx: Slot,
        elem_ty: TypeId,
    },
    OpaqueBox {
        dst: Slot,
        src: Slot,
        inner_ty: TypeId,
    },
    OpaqueDowncast {
        dst: Slot,
        src: Slot,
        want_ty: TypeId,
    },
    OpaqueUnwrap {
        dst: Slot,
        src: Slot,
        want_ty: TypeId,
    },
    IntMethod {
        dst: Slot,
        method: IntMethod,
        ty: TypeId,
        a: Slot,
        b: Slot,
        tuple_ty: Option<TypeId>,
    },
    FloatMath {
        dst: Slot,
        name: &'static str,
        args: Vec<Slot>,
        prim_ty: TypeId,
    },
    Runtime(RuntimeCall),
    /// Call a linked Rut body directly. Arguments are moved (cleared) into
    /// the callee; result is owned.
    Call {
        dst: Option<Slot>,
        body: BodyKey,
        args: Vec<Slot>,
        ret_ty: TypeId,
    },
    /// Call through a closure cell: table index in closure field 0.
    CallClosure {
        dst: Option<Slot>,
        callee: Slot,
        args: Vec<Slot>,
        fn_ty: TypeId,
    },
    /// Interface dispatch against the linked vtable rows.
    CallInterface {
        dst: Option<Slot>,
        slot: u32,
        recv: Slot,
        args: Vec<Slot>,
        ret_ty: TypeId,
    },
    /// User host row import call; args passed as value slots.
    HostCall {
        dst: Option<Slot>,
        binding_id: u32,
        args: Vec<Slot>,
        inner_ret_ty: TypeId,
        is_async: bool,
        ret_ty: TypeId,
    },
    MakeClosure {
        dst: Slot,
        table_index: u32,
        captures: Vec<Slot>,
        capture_tys: Vec<TypeId>,
        closure_ty: TypeId,
    },
    AsyncStart {
        dst: Slot,
        state_desc: TypeId,
        poll_id: u32,
        release_table: u32,
        capture_offsets: Vec<u32>,
        captures: Vec<Slot>,
    },
    IsZero {
        dst: Slot,
        src: Slot,
        invert: bool,
    },
    Panic {
        msg: Slot,
        trace_meta: u32,
    },
    /// check the runtime fault slot; on set, take it and branch to the
    /// function's fault exit
    CheckFault,
    /// update the current trace frame's call site
    TraceSite {
        site: u32,
    },
    /// a compiler fuel checkpoint rendered inline against the runtime
    /// globals
    FuelTick {
        cost: i64,
    },
    /// a self-cancellation checkpoint on the polling future, with state
    /// release before the future cancels
    CancelCheck,
    /// the guard metadata for subsequent compiler fault guards: source
    /// span bounds and the 1-based trace-site table index
    GuardSite {
        span_start: u32,
        span_end: u32,
        trace_meta: u32,
    },
    /// current async poll status dispatch state
    SetState {
        state: u16,
    },
    /// async poll return statuses
    PollReturn {
        status: i32,
    },
    /// state-machine dispatch over the poll state word
    PollDispatch {
        blocks: Vec<Vec<Stmt>>,
    },
    /// async await suspension helper: saves state and returns pending when
    /// the future is not ready, otherwise produces the awaited value or
    /// branches to failure status.
    Await {
        dst: Slot,
        fut: Slot,
        elem_ty: TypeId,
    },
    Ret {
        val: Option<Slot>,
    },
    If {
        cond: Slot,
        then_body: Vec<Stmt>,
        else_body: Vec<Stmt>,
    },
    Loop {
        cond: Vec<Stmt>,
        cond_slot: Slot,
        body: Vec<Stmt>,
        update: Vec<Stmt>,
    },
    Break,
    Continue,
}

#[derive(Clone, Debug)]
pub(crate) struct FuncPlan {
    pub(crate) kind: FuncKind,
    pub(crate) params: Vec<Slot>,
    pub(crate) slots: Vec<SlotInfo>,
    pub(crate) body: Vec<Stmt>,
    pub(crate) ret_ty: TypeId,
    pub(crate) ret_wasm: WasmTy,
    pub(crate) trace_fn: Option<u32>,
    pub(crate) state: Option<AsyncState>,
    pub(crate) release_offsets: Vec<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FuncKind {
    /// direct root/free/method body with its semantic param/ret wasm types
    Direct,
    /// lambda closure body: hidden closure handle + explicit params
    Lambda { closure_slot: Slot },
    /// async poll function `(fut, state_ptr) -> i32`
    Poll,
    /// async release thunk `(state_ptr) -> ()`
    Release,
    /// release/disposal/interface adapter generated functions
    Adapter,
}

#[derive(Clone, Debug)]
pub(crate) struct AsyncState {
    /// semantic slot -> state record byte offset (None for poll params)
    pub(crate) offsets: Vec<Option<u32>>,
    pub(crate) release_table: u32,
    pub(crate) fut_slot: Slot,
    pub(crate) state_slot: Slot,
}

#[derive(Clone, Debug)]
pub(crate) struct LoweredProgram {
    pub(crate) funcs: Vec<FuncPlan>,
    pub(crate) tables: Vec<TableTarget>,
    pub(crate) offers: Vec<OfferPlan>,
    pub(crate) direct_funcs: std::collections::HashMap<BodyKey, usize>,
    pub(crate) lambda_funcs: std::collections::HashMap<BodyKey, usize>,
    pub(crate) release_funcs: std::collections::HashMap<BodyKey, usize>,
    pub(crate) poll_funcs: Vec<(u32, usize)>,
}

#[derive(Clone, Debug)]
pub(crate) struct OfferPlan {
    pub(crate) name: String,
    pub(crate) export_symbol: String,
    pub(crate) body: BodyKey,
    pub(crate) direct_fn: usize,
    pub(crate) params: Vec<TypeId>,
    pub(crate) ret: TypeId,
}
