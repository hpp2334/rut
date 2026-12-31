//! The runtime heap/value/non-future-`Nat` lowering table and the explicit
//! lowering of every surviving non-future `Nat` variant.
//!
//! Scalars stay wasm locals; heap/reference operations call the rows below
//! (or compiler-inline wasm). Every `Nat` row names exactly one lowering.

use super::{FnSig, S_I32X2_I32, S_I32X2_I64, S_I32X3_I32, S_I32_I32};
use crate::sig::{Sig, Val};

pub const F64: Sig = Sig::new(&[Val::F64], Some(Val::F64));
pub const F64_F64: Sig = Sig::new(&[Val::F64, Val::F64], Some(Val::F64));
pub const F64_F64_F64: Sig = Sig::new(&[Val::F64, Val::F64, Val::F64], Some(Val::F64));
pub const F32: Sig = Sig::new(&[Val::F32], Some(Val::F32));
pub const F32_F32: Sig = Sig::new(&[Val::F32, Val::F32], Some(Val::F32));
pub const F32_F32_F32: Sig = Sig::new(&[Val::F32, Val::F32, Val::F32], Some(Val::F32));

const S_RETAIN: Sig = Sig::new(&[Val::I32], Some(Val::I32));
const S_RELEASE: Sig = Sig::new(&[Val::I32], None);
const S_CLONE: Sig = Sig::new(&[Val::I64, Val::I32], Some(Val::I64));
const S_MOVE: Sig = Sig::new(&[Val::I32, Val::I32, Val::I32], None);
const S_I32_I64: Sig = Sig::new(&[Val::I32, Val::I64], Some(Val::I32));
const S_I32_I32_I64_I32: Sig = Sig::new(&[Val::I32, Val::I32, Val::I64, Val::I32], Some(Val::I32));
const S_I32_I32_I64_VOID: Sig = Sig::new(&[Val::I32, Val::I32, Val::I64], None);

/// Value accessors used by compiler inline argument packing (string/bytes
/// ptr+len, opaque handle, option tag, field getters).
pub const ACCESSORS: &[FnSig] = &[
    FnSig {
        name: "rut_runtime_str_ptr",
        sig: S_I32_I32,
    },
    FnSig {
        name: "rut_runtime_str_byte_len",
        sig: S_I32_I32,
    },
    FnSig {
        name: "rut_runtime_bytes_ptr",
        sig: S_I32_I32,
    },
    FnSig {
        name: "rut_runtime_bytes_len",
        sig: S_I32_I32,
    },
    FnSig {
        name: "rut_runtime_opt_tag",
        sig: S_I32_I32,
    },
    FnSig {
        name: "rut_runtime_field_get",
        sig: S_I32X2_I64,
    },
    FnSig {
        name: "rut_runtime_opaque_handle",
        sig: S_I32_I32,
    },
];

/// Value/heap/Nat runtime exports. Every function here is implemented and
/// tested by the runtime core; the compiler lowers every surviving
/// non-future `Nat` through [`NAT_LOWERING`] onto these rows (or inline
/// wasm for scalar arithmetic).
pub const VALUES: &[FnSig] = &[
    FnSig {
        name: "rut_runtime_value_retain",
        sig: S_RETAIN,
    },
    FnSig {
        name: "rut_runtime_value_release",
        sig: S_RELEASE,
    },
    FnSig {
        name: "rut_runtime_value_clone",
        sig: S_CLONE,
    },
    FnSig {
        name: "rut_runtime_value_move",
        sig: S_MOVE,
    },
    FnSig {
        name: "rut_runtime_value_equal",
        sig: Sig::new(&[Val::I64, Val::I64, Val::I32], Some(Val::I32)),
    },
    FnSig {
        name: "rut_runtime_value_hash",
        sig: Sig::new(&[Val::I64, Val::I32], Some(Val::I64)),
    },
    FnSig {
        name: "rut_runtime_value_new",
        sig: S_I32_I32,
    },
    FnSig {
        name: "rut_runtime_value_new_tuple",
        sig: S_I32X2_I32,
    },
    FnSig {
        name: "rut_runtime_value_new_enum",
        sig: S_I32X2_I32,
    },
    FnSig {
        name: "rut_runtime_value_enum_member",
        sig: S_I32_I32,
    },
    FnSig {
        name: "rut_runtime_value_new_opt",
        sig: S_I32_I64,
    },
    FnSig {
        name: "rut_runtime_value_opt_tag",
        sig: S_I32_I32,
    },
    FnSig {
        name: "rut_runtime_value_opt_inner",
        sig: Sig::new(&[Val::I32], Some(Val::I64)),
    },
    FnSig {
        name: "rut_runtime_value_field_count",
        sig: S_I32_I32,
    },
    FnSig {
        name: "rut_runtime_value_field_get",
        sig: S_I32X2_I64,
    },
    FnSig {
        name: "rut_runtime_value_field_set",
        sig: S_I32_I32_I64_I32,
    },
    FnSig {
        name: "rut_runtime_value_new_str",
        sig: S_I32X2_I32,
    },
    FnSig {
        name: "rut_runtime_value_str_len",
        sig: S_I32_I32,
    },
    FnSig {
        name: "rut_runtime_value_str_byte_len",
        sig: S_I32_I32,
    },
    FnSig {
        name: "rut_runtime_value_str_ptr",
        sig: S_I32_I32,
    },
    FnSig {
        name: "rut_runtime_value_str_code_at",
        sig: S_I32X2_I32,
    },
    FnSig {
        name: "rut_runtime_value_str_slice",
        sig: S_I32X3_I32,
    },
    FnSig {
        name: "rut_runtime_value_str_starts_with",
        sig: S_I32X2_I32,
    },
    FnSig {
        name: "rut_runtime_value_str_from_code",
        sig: S_I32_I32,
    },
    FnSig {
        name: "rut_runtime_value_str_join",
        sig: S_I32_I32,
    },
    FnSig {
        name: "rut_runtime_value_str_concat",
        sig: S_I32X3_I32,
    },
    FnSig {
        name: "rut_runtime_value_to_str",
        sig: Sig::new(&[Val::I64, Val::I32], Some(Val::I32)),
    },
    FnSig {
        name: "rut_runtime_value_new_bytes",
        sig: S_I32X2_I32,
    },
    FnSig {
        name: "rut_runtime_value_bytes_len",
        sig: S_I32_I32,
    },
    FnSig {
        name: "rut_runtime_value_bytes_ptr",
        sig: S_I32_I32,
    },
    FnSig {
        name: "rut_runtime_value_bytes_zeroed",
        sig: S_I32_I32,
    },
    FnSig {
        name: "rut_runtime_value_bytes_slice",
        sig: S_I32X3_I32,
    },
    FnSig {
        name: "rut_runtime_value_bytes_concat",
        sig: S_I32X2_I32,
    },
    FnSig {
        name: "rut_runtime_value_bytes_decode_utf8_lossy",
        sig: S_I32_I32,
    },
    FnSig {
        name: "rut_runtime_value_new_array",
        sig: S_I32X2_I32,
    },
    FnSig {
        name: "rut_runtime_value_array_len",
        sig: S_I32_I32,
    },
    FnSig {
        name: "rut_runtime_value_array_push",
        sig: S_I32_I64,
    },
    FnSig {
        name: "rut_runtime_value_array_pop",
        sig: Sig::new(&[Val::I32], Some(Val::I64)),
    },
    FnSig {
        name: "rut_runtime_value_array_get",
        sig: Sig::new(&[Val::I32, Val::I32], Some(Val::I64)),
    },
    FnSig {
        name: "rut_runtime_value_array_set",
        sig: S_I32_I32_I64_VOID,
    },
    FnSig {
        name: "rut_runtime_value_array_slice",
        sig: S_I32X3_I32,
    },
    FnSig {
        name: "rut_runtime_value_map_new",
        sig: S_I32X2_I32,
    },
    FnSig {
        name: "rut_runtime_value_map_put",
        sig: Sig::new(&[Val::I32, Val::I64, Val::I64], Some(Val::I32)),
    },
    FnSig {
        name: "rut_runtime_value_map_get",
        sig: Sig::new(&[Val::I32, Val::I64, Val::I32], Some(Val::I32)),
    },
    FnSig {
        name: "rut_runtime_value_map_has",
        sig: S_I32_I64,
    },
    FnSig {
        name: "rut_runtime_value_map_remove",
        sig: S_I32_I64,
    },
    FnSig {
        name: "rut_runtime_value_map_len",
        sig: S_I32_I32,
    },
    FnSig {
        name: "rut_runtime_value_opaque_box",
        sig: Sig::new(&[Val::I64, Val::I32], Some(Val::I32)),
    },
    FnSig {
        name: "rut_runtime_value_opaque_downcast",
        sig: S_I32X2_I32,
    },
    FnSig {
        name: "rut_runtime_value_opaque_new_provider",
        sig: S_I32X2_I32,
    },
];

/// Float-math runtime rows for the 27 members at both widths.
pub const FLOAT_OPS: &[(&str, Sig)] = &[
    ("sqrt", F64),
    ("floor", F64),
    ("ceil", F64),
    ("round", F64),
    ("trunc", F64),
    ("exp", F64),
    ("ln", F64),
    ("log2", F64),
    ("log10", F64),
    ("sin", F64),
    ("cos", F64),
    ("tan", F64),
    ("asin", F64),
    ("acos", F64),
    ("atan", F64),
    ("sinh", F64),
    ("cosh", F64),
    ("tanh", F64),
    ("pow", F64_F64),
    ("atan2", F64_F64),
    ("hypot", F64_F64),
    ("copysign", F64_F64),
    ("fma", F64_F64_F64),
    ("abs", F64),
    ("min", F64_F64),
    ("max", F64_F64),
    ("signum", F64),
];

/// Runtime export names for the 54 float rows (`f64` then `f32`).
pub const FLOAT_EXPORTS: &[FnSig] = &[
    FnSig {
        name: FLOAT_F64_NAMES[0],
        sig: F64,
    },
    FnSig {
        name: FLOAT_F64_NAMES[1],
        sig: F64,
    },
    FnSig {
        name: FLOAT_F64_NAMES[2],
        sig: F64,
    },
    FnSig {
        name: FLOAT_F64_NAMES[3],
        sig: F64,
    },
    FnSig {
        name: FLOAT_F64_NAMES[4],
        sig: F64,
    },
    FnSig {
        name: FLOAT_F64_NAMES[5],
        sig: F64,
    },
    FnSig {
        name: FLOAT_F64_NAMES[6],
        sig: F64,
    },
    FnSig {
        name: FLOAT_F64_NAMES[7],
        sig: F64,
    },
    FnSig {
        name: FLOAT_F64_NAMES[8],
        sig: F64,
    },
    FnSig {
        name: FLOAT_F64_NAMES[9],
        sig: F64,
    },
    FnSig {
        name: FLOAT_F64_NAMES[10],
        sig: F64,
    },
    FnSig {
        name: FLOAT_F64_NAMES[11],
        sig: F64,
    },
    FnSig {
        name: FLOAT_F64_NAMES[12],
        sig: F64,
    },
    FnSig {
        name: FLOAT_F64_NAMES[13],
        sig: F64,
    },
    FnSig {
        name: FLOAT_F64_NAMES[14],
        sig: F64,
    },
    FnSig {
        name: FLOAT_F64_NAMES[15],
        sig: F64,
    },
    FnSig {
        name: FLOAT_F64_NAMES[16],
        sig: F64,
    },
    FnSig {
        name: FLOAT_F64_NAMES[17],
        sig: F64,
    },
    FnSig {
        name: FLOAT_F64_NAMES[18],
        sig: F64_F64,
    },
    FnSig {
        name: FLOAT_F64_NAMES[19],
        sig: F64_F64,
    },
    FnSig {
        name: FLOAT_F64_NAMES[20],
        sig: F64_F64,
    },
    FnSig {
        name: FLOAT_F64_NAMES[21],
        sig: F64_F64,
    },
    FnSig {
        name: FLOAT_F64_NAMES[22],
        sig: F64_F64_F64,
    },
    FnSig {
        name: FLOAT_F64_NAMES[23],
        sig: F64,
    },
    FnSig {
        name: FLOAT_F64_NAMES[24],
        sig: F64_F64,
    },
    FnSig {
        name: FLOAT_F64_NAMES[25],
        sig: F64_F64,
    },
    FnSig {
        name: FLOAT_F64_NAMES[26],
        sig: F64,
    },
    FnSig {
        name: FLOAT_F32_NAMES[0],
        sig: F32,
    },
    FnSig {
        name: FLOAT_F32_NAMES[1],
        sig: F32,
    },
    FnSig {
        name: FLOAT_F32_NAMES[2],
        sig: F32,
    },
    FnSig {
        name: FLOAT_F32_NAMES[3],
        sig: F32,
    },
    FnSig {
        name: FLOAT_F32_NAMES[4],
        sig: F32,
    },
    FnSig {
        name: FLOAT_F32_NAMES[5],
        sig: F32,
    },
    FnSig {
        name: FLOAT_F32_NAMES[6],
        sig: F32,
    },
    FnSig {
        name: FLOAT_F32_NAMES[7],
        sig: F32,
    },
    FnSig {
        name: FLOAT_F32_NAMES[8],
        sig: F32,
    },
    FnSig {
        name: FLOAT_F32_NAMES[9],
        sig: F32,
    },
    FnSig {
        name: FLOAT_F32_NAMES[10],
        sig: F32,
    },
    FnSig {
        name: FLOAT_F32_NAMES[11],
        sig: F32,
    },
    FnSig {
        name: FLOAT_F32_NAMES[12],
        sig: F32,
    },
    FnSig {
        name: FLOAT_F32_NAMES[13],
        sig: F32,
    },
    FnSig {
        name: FLOAT_F32_NAMES[14],
        sig: F32,
    },
    FnSig {
        name: FLOAT_F32_NAMES[15],
        sig: F32,
    },
    FnSig {
        name: FLOAT_F32_NAMES[16],
        sig: F32,
    },
    FnSig {
        name: FLOAT_F32_NAMES[17],
        sig: F32,
    },
    FnSig {
        name: FLOAT_F32_NAMES[18],
        sig: F32_F32,
    },
    FnSig {
        name: FLOAT_F32_NAMES[19],
        sig: F32_F32,
    },
    FnSig {
        name: FLOAT_F32_NAMES[20],
        sig: F32_F32,
    },
    FnSig {
        name: FLOAT_F32_NAMES[21],
        sig: F32_F32,
    },
    FnSig {
        name: FLOAT_F32_NAMES[22],
        sig: F32_F32_F32,
    },
    FnSig {
        name: FLOAT_F32_NAMES[23],
        sig: F32,
    },
    FnSig {
        name: FLOAT_F32_NAMES[24],
        sig: F32_F32,
    },
    FnSig {
        name: FLOAT_F32_NAMES[25],
        sig: F32_F32,
    },
    FnSig {
        name: FLOAT_F32_NAMES[26],
        sig: F32,
    },
];
/// Canonical names for the float rows (used by the runtime core exports
/// and the lowering table); kept as generated slices below.
pub const FLOAT_F64_NAMES: [&str; 27] = [
    "rut_runtime_float_f64_sqrt",
    "rut_runtime_float_f64_floor",
    "rut_runtime_float_f64_ceil",
    "rut_runtime_float_f64_round",
    "rut_runtime_float_f64_trunc",
    "rut_runtime_float_f64_exp",
    "rut_runtime_float_f64_ln",
    "rut_runtime_float_f64_log2",
    "rut_runtime_float_f64_log10",
    "rut_runtime_float_f64_sin",
    "rut_runtime_float_f64_cos",
    "rut_runtime_float_f64_tan",
    "rut_runtime_float_f64_asin",
    "rut_runtime_float_f64_acos",
    "rut_runtime_float_f64_atan",
    "rut_runtime_float_f64_sinh",
    "rut_runtime_float_f64_cosh",
    "rut_runtime_float_f64_tanh",
    "rut_runtime_float_f64_pow",
    "rut_runtime_float_f64_atan2",
    "rut_runtime_float_f64_hypot",
    "rut_runtime_float_f64_copysign",
    "rut_runtime_float_f64_fma",
    "rut_runtime_float_f64_abs",
    "rut_runtime_float_f64_min",
    "rut_runtime_float_f64_max",
    "rut_runtime_float_f64_signum",
];
pub const FLOAT_F32_NAMES: [&str; 27] = [
    "rut_runtime_float_f32_sqrt",
    "rut_runtime_float_f32_floor",
    "rut_runtime_float_f32_ceil",
    "rut_runtime_float_f32_round",
    "rut_runtime_float_f32_trunc",
    "rut_runtime_float_f32_exp",
    "rut_runtime_float_f32_ln",
    "rut_runtime_float_f32_log2",
    "rut_runtime_float_f32_log10",
    "rut_runtime_float_f32_sin",
    "rut_runtime_float_f32_cos",
    "rut_runtime_float_f32_tan",
    "rut_runtime_float_f32_asin",
    "rut_runtime_float_f32_acos",
    "rut_runtime_float_f32_atan",
    "rut_runtime_float_f32_sinh",
    "rut_runtime_float_f32_cosh",
    "rut_runtime_float_f32_tanh",
    "rut_runtime_float_f32_pow",
    "rut_runtime_float_f32_atan2",
    "rut_runtime_float_f32_hypot",
    "rut_runtime_float_f32_copysign",
    "rut_runtime_float_f32_fma",
    "rut_runtime_float_f32_abs",
    "rut_runtime_float_f32_min",
    "rut_runtime_float_f32_max",
    "rut_runtime_float_f32_signum",
];

/// One lowering entry for a surviving non-future `Nat` variant.
#[derive(Clone, Copy, Debug)]
pub enum Lowering {
    /// call a runtime row export
    Runtime(&'static str),
    /// compiler emits inline wasm (scalar arithmetic / wasm instruction)
    Inline(&'static str),
}

#[derive(Clone, Copy, Debug)]
pub struct NatLowering {
    pub nat: &'static str,
    pub lowering: Lowering,
}

/// The complete non-future `Nat` lowering table. Future launcher variants
/// are in [`super::IntrinsicTable`]; trace and float members are covered here.
pub const NAT_LOWERING: &[NatLowering] = &[
    NatLowering {
        nat: "Str",
        lowering: Lowering::Runtime("rut_runtime_value_to_str"),
    },
    NatLowering {
        nat: "Concat",
        lowering: Lowering::Runtime("rut_runtime_value_str_concat"),
    },
    NatLowering {
        nat: "StrLen",
        lowering: Lowering::Runtime("rut_runtime_value_str_len"),
    },
    NatLowering {
        nat: "ArrLen",
        lowering: Lowering::Runtime("rut_runtime_value_array_len"),
    },
    NatLowering {
        nat: "StrJoin",
        lowering: Lowering::Runtime("rut_runtime_value_str_join"),
    },
    NatLowering {
        nat: "StrSlice",
        lowering: Lowering::Runtime("rut_runtime_value_str_slice"),
    },
    NatLowering {
        nat: "ArrSlice",
        lowering: Lowering::Runtime("rut_runtime_value_array_slice"),
    },
    NatLowering {
        nat: "CaptureTrace",
        lowering: Lowering::Runtime("rut_runtime_stack_trace_capture"),
    },
    NatLowering {
        nat: "TraceLen",
        lowering: Lowering::Runtime("rut_runtime_stack_trace_length"),
    },
    NatLowering {
        nat: "TraceName",
        lowering: Lowering::Runtime("rut_runtime_stack_trace_name"),
    },
    NatLowering {
        nat: "TraceLine",
        lowering: Lowering::Runtime("rut_runtime_stack_trace_line"),
    },
    NatLowering {
        nat: "TraceCol",
        lowering: Lowering::Runtime("rut_runtime_stack_trace_column"),
    },
    NatLowering {
        nat: "TraceRender",
        lowering: Lowering::Runtime("rut_runtime_stack_trace_render"),
    },
    NatLowering {
        nat: "StrStartsWith",
        lowering: Lowering::Runtime("rut_runtime_value_str_starts_with"),
    },
    NatLowering {
        nat: "StrFromCode",
        lowering: Lowering::Runtime("rut_runtime_value_str_from_code"),
    },
    NatLowering {
        nat: "BytesConcat",
        lowering: Lowering::Runtime("rut_runtime_value_bytes_concat"),
    },
    NatLowering {
        nat: "DecodeUtf8Lossy",
        lowering: Lowering::Runtime("rut_runtime_value_bytes_decode_utf8_lossy"),
    },
    NatLowering {
        nat: "ArrPush",
        lowering: Lowering::Runtime("rut_runtime_value_array_push"),
    },
    NatLowering {
        nat: "ArrPop",
        lowering: Lowering::Runtime("rut_runtime_value_array_pop"),
    },
    NatLowering {
        nat: "TablePut",
        lowering: Lowering::Runtime("rut_runtime_value_map_put"),
    },
    NatLowering {
        nat: "TableGet",
        lowering: Lowering::Runtime("rut_runtime_value_map_get"),
    },
    NatLowering {
        nat: "TableHas",
        lowering: Lowering::Runtime("rut_runtime_value_map_has"),
    },
    NatLowering {
        nat: "TableRemove",
        lowering: Lowering::Runtime("rut_runtime_value_map_remove"),
    },
    NatLowering {
        nat: "TableLen",
        lowering: Lowering::Runtime("rut_runtime_value_map_len"),
    },
    // F64 float math rows
    NatLowering {
        nat: "F64Sqrt",
        lowering: Lowering::Inline("f64.sqrt"),
    },
    NatLowering {
        nat: "F64Floor",
        lowering: Lowering::Inline("f64.floor"),
    },
    NatLowering {
        nat: "F64Ceil",
        lowering: Lowering::Inline("f64.ceil"),
    },
    NatLowering {
        nat: "F64Round",
        lowering: Lowering::Runtime("rut_runtime_float_f64_round"),
    },
    NatLowering {
        nat: "F64Trunc",
        lowering: Lowering::Inline("f64.trunc"),
    },
    NatLowering {
        nat: "F64Exp",
        lowering: Lowering::Runtime("rut_runtime_float_f64_exp"),
    },
    NatLowering {
        nat: "F64Ln",
        lowering: Lowering::Runtime("rut_runtime_float_f64_ln"),
    },
    NatLowering {
        nat: "F64Log2",
        lowering: Lowering::Runtime("rut_runtime_float_f64_log2"),
    },
    NatLowering {
        nat: "F64Log10",
        lowering: Lowering::Runtime("rut_runtime_float_f64_log10"),
    },
    NatLowering {
        nat: "F64Sin",
        lowering: Lowering::Runtime("rut_runtime_float_f64_sin"),
    },
    NatLowering {
        nat: "F64Cos",
        lowering: Lowering::Runtime("rut_runtime_float_f64_cos"),
    },
    NatLowering {
        nat: "F64Tan",
        lowering: Lowering::Runtime("rut_runtime_float_f64_tan"),
    },
    NatLowering {
        nat: "F64Asin",
        lowering: Lowering::Runtime("rut_runtime_float_f64_asin"),
    },
    NatLowering {
        nat: "F64Acos",
        lowering: Lowering::Runtime("rut_runtime_float_f64_acos"),
    },
    NatLowering {
        nat: "F64Atan",
        lowering: Lowering::Runtime("rut_runtime_float_f64_atan"),
    },
    NatLowering {
        nat: "F64Sinh",
        lowering: Lowering::Runtime("rut_runtime_float_f64_sinh"),
    },
    NatLowering {
        nat: "F64Cosh",
        lowering: Lowering::Runtime("rut_runtime_float_f64_cosh"),
    },
    NatLowering {
        nat: "F64Tanh",
        lowering: Lowering::Runtime("rut_runtime_float_f64_tanh"),
    },
    NatLowering {
        nat: "F64Pow",
        lowering: Lowering::Runtime("rut_runtime_float_f64_pow"),
    },
    NatLowering {
        nat: "F64Atan2",
        lowering: Lowering::Runtime("rut_runtime_float_f64_atan2"),
    },
    NatLowering {
        nat: "F64Hypot",
        lowering: Lowering::Runtime("rut_runtime_float_f64_hypot"),
    },
    NatLowering {
        nat: "F64Copysign",
        lowering: Lowering::Inline("f64.copysign"),
    },
    NatLowering {
        nat: "F64Fma",
        lowering: Lowering::Runtime("rut_runtime_float_f64_fma"),
    },
    NatLowering {
        nat: "F64Abs",
        lowering: Lowering::Inline("f64.abs"),
    },
    NatLowering {
        nat: "F64Min",
        lowering: Lowering::Inline("f64.min"),
    },
    NatLowering {
        nat: "F64Max",
        lowering: Lowering::Inline("f64.max"),
    },
    NatLowering {
        nat: "F64Signum",
        lowering: Lowering::Runtime("rut_runtime_float_f64_signum"),
    },
    // F32 float math rows
    NatLowering {
        nat: "F32Sqrt",
        lowering: Lowering::Inline("f32.sqrt"),
    },
    NatLowering {
        nat: "F32Floor",
        lowering: Lowering::Inline("f32.floor"),
    },
    NatLowering {
        nat: "F32Ceil",
        lowering: Lowering::Inline("f32.ceil"),
    },
    NatLowering {
        nat: "F32Round",
        lowering: Lowering::Runtime("rut_runtime_float_f32_round"),
    },
    NatLowering {
        nat: "F32Trunc",
        lowering: Lowering::Inline("f32.trunc"),
    },
    NatLowering {
        nat: "F32Exp",
        lowering: Lowering::Runtime("rut_runtime_float_f32_exp"),
    },
    NatLowering {
        nat: "F32Ln",
        lowering: Lowering::Runtime("rut_runtime_float_f32_ln"),
    },
    NatLowering {
        nat: "F32Log2",
        lowering: Lowering::Runtime("rut_runtime_float_f32_log2"),
    },
    NatLowering {
        nat: "F32Log10",
        lowering: Lowering::Runtime("rut_runtime_float_f32_log10"),
    },
    NatLowering {
        nat: "F32Sin",
        lowering: Lowering::Runtime("rut_runtime_float_f32_sin"),
    },
    NatLowering {
        nat: "F32Cos",
        lowering: Lowering::Runtime("rut_runtime_float_f32_cos"),
    },
    NatLowering {
        nat: "F32Tan",
        lowering: Lowering::Runtime("rut_runtime_float_f32_tan"),
    },
    NatLowering {
        nat: "F32Asin",
        lowering: Lowering::Runtime("rut_runtime_float_f32_asin"),
    },
    NatLowering {
        nat: "F32Acos",
        lowering: Lowering::Runtime("rut_runtime_float_f32_acos"),
    },
    NatLowering {
        nat: "F32Atan",
        lowering: Lowering::Runtime("rut_runtime_float_f32_atan"),
    },
    NatLowering {
        nat: "F32Sinh",
        lowering: Lowering::Runtime("rut_runtime_float_f32_sinh"),
    },
    NatLowering {
        nat: "F32Cosh",
        lowering: Lowering::Runtime("rut_runtime_float_f32_cosh"),
    },
    NatLowering {
        nat: "F32Tanh",
        lowering: Lowering::Runtime("rut_runtime_float_f32_tanh"),
    },
    NatLowering {
        nat: "F32Pow",
        lowering: Lowering::Runtime("rut_runtime_float_f32_pow"),
    },
    NatLowering {
        nat: "F32Atan2",
        lowering: Lowering::Runtime("rut_runtime_float_f32_atan2"),
    },
    NatLowering {
        nat: "F32Hypot",
        lowering: Lowering::Runtime("rut_runtime_float_f32_hypot"),
    },
    NatLowering {
        nat: "F32Copysign",
        lowering: Lowering::Inline("f32.copysign"),
    },
    NatLowering {
        nat: "F32Fma",
        lowering: Lowering::Runtime("rut_runtime_float_f32_fma"),
    },
    NatLowering {
        nat: "F32Abs",
        lowering: Lowering::Inline("f32.abs"),
    },
    NatLowering {
        nat: "F32Min",
        lowering: Lowering::Inline("f32.min"),
    },
    NatLowering {
        nat: "F32Max",
        lowering: Lowering::Inline("f32.max"),
    },
    NatLowering {
        nat: "F32Signum",
        lowering: Lowering::Runtime("rut_runtime_float_f32_signum"),
    },
];

/// Look up the lowering of a value/Nat runtime row.
pub fn nat_lowering(nat: &str) -> Option<&'static NatLowering> {
    NAT_LOWERING.iter().find(|r| r.nat == nat)
}
