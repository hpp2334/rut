//! The runtime heap/value and float runtime export tables.
//!
//! Scalars stay wasm locals; heap/reference operations call the rows below
//! (or compiler-inline wasm).

use super::{FnSig, S_I32X2_I32, S_I32X2_I64, S_I32X3_I32, S_I32_I32};
use crate::wire::sig::{Sig, Val};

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

/// Value/heap runtime exports. Every function here is implemented and
/// tested by the runtime core.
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
