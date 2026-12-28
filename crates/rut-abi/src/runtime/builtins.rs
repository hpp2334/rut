//! Builtin intrinsic exports: every `builtin` package row (reflect,
//! StackTrace, Weak, codec, launchers) is pinned here with its owner,
//! source module/leaf, runtime export name and exact wasm signature.
//! These rows are implemented by `rut-runtime`; they are excluded from
//! provider host demands.

use super::{FnSig, S_EMPTY_I32, S_I32X2_I32, S_I32X3_I32, S_I32X4_I32, S_I32_I32, S_I32_VOID};
use crate::sig::{Sig, Val};

/// Builtin row signature vocabulary (i32/i64 return conventions).
pub const S_I32_I64: Sig = Sig::new(&[Val::I32], Some(Val::I64));
pub const S_I32X2_VOID: Sig = Sig::new(&[Val::I32, Val::I32], None);
pub const S_I32_I32_I32: Sig = Sig::new(&[Val::I32, Val::I32], Some(Val::I32));
pub const S_I32_I32X2_I32: Sig = Sig::new(&[Val::I32, Val::I32, Val::I32], Some(Val::I32));
pub const S_I32X2_I64: Sig = Sig::new(&[Val::I32, Val::I32], Some(Val::I64));

#[derive(Clone, Copy, Debug)]
pub struct BuiltinRow {
    pub owner: &'static str,
    pub module: &'static str,
    pub leaf: &'static str,
    pub entry: FnSig,
}

const fn row(
    owner: &'static str,
    module: &'static str,
    leaf: &'static str,
    name: &'static str,
    sig: Sig,
) -> BuiltinRow {
    BuiltinRow {
        owner,
        module,
        leaf,
        entry: FnSig { name, sig },
    }
}

/// Every builtin intrinsic row in ABI v1.
pub const BUILTINS: &[BuiltinRow] = &[
    // ---- reflect.rut value views ----
    row(
        "builtin",
        "reflect.rut",
        "reflect_value_ty",
        "rut_runtime_reflect_value_ty",
        S_I32_I32,
    ),
    row(
        "builtin",
        "reflect.rut",
        "reflect_value_kind",
        "rut_runtime_reflect_value_kind",
        S_I32_I32,
    ),
    row(
        "builtin",
        "reflect.rut",
        "reflect_value_field",
        "rut_runtime_reflect_value_field",
        S_I32X2_I32,
    ),
    row(
        "builtin",
        "reflect.rut",
        "reflect_value_set_field",
        "rut_runtime_reflect_value_set_field",
        S_I32X3_I32,
    ),
    row(
        "builtin",
        "reflect.rut",
        "reflect_value_is_nil",
        "rut_runtime_reflect_value_is_nil",
        S_I32_I32,
    ),
    row(
        "builtin",
        "reflect.rut",
        "reflect_value_unwrap",
        "rut_runtime_reflect_value_unwrap",
        S_I32_I32,
    ),
    row(
        "builtin",
        "reflect.rut",
        "reflect_value_enum_member",
        "rut_runtime_reflect_value_enum_member",
        S_I32_I32,
    ),
    row(
        "builtin",
        "reflect.rut",
        "reflect_value_len",
        "rut_runtime_reflect_value_len",
        S_I32_I32,
    ),
    row(
        "builtin",
        "reflect.rut",
        "reflect_value_at",
        "rut_runtime_reflect_value_at",
        S_I32X2_I32,
    ),
    row(
        "builtin",
        "reflect.rut",
        "reflect_value_entries",
        "rut_runtime_reflect_value_entries",
        S_I32_I32,
    ),
    row(
        "builtin",
        "reflect.rut",
        "reflect_value_get",
        "rut_runtime_reflect_value_get",
        S_I32X2_I32,
    ),
    row(
        "builtin",
        "reflect.rut",
        "reflect_build",
        "rut_runtime_reflect_build",
        S_I32X2_I32,
    ),
    row(
        "builtin",
        "reflect.rut",
        "reflect_array",
        "rut_runtime_reflect_array",
        S_I32X2_I32,
    ),
    row(
        "builtin",
        "reflect.rut",
        "reflect_map",
        "rut_runtime_reflect_map",
        S_I32X2_I32,
    ),
    row(
        "builtin",
        "reflect.rut",
        "reflect_enum_member",
        "rut_runtime_reflect_enum_member",
        S_I32X2_I32,
    ),
    row(
        "builtin",
        "reflect.rut",
        "reflect_opt",
        "rut_runtime_reflect_opt",
        S_I32X3_I32,
    ),
    row(
        "builtin",
        "reflect.rut",
        "reflect_type_kind",
        "rut_runtime_reflect_type_kind",
        S_I32_I32,
    ),
    row(
        "builtin",
        "reflect.rut",
        "reflect_type_name",
        "rut_runtime_reflect_type_name",
        S_I32_I32,
    ),
    row(
        "builtin",
        "reflect.rut",
        "reflect_type_field_count",
        "rut_runtime_reflect_type_field_count",
        S_I32_I32,
    ),
    row(
        "builtin",
        "reflect.rut",
        "reflect_type_field_name",
        "rut_runtime_reflect_type_field_name",
        S_I32X2_I32,
    ),
    row(
        "builtin",
        "reflect.rut",
        "reflect_type_field_type",
        "rut_runtime_reflect_type_field_type",
        S_I32X2_I32,
    ),
    row(
        "builtin",
        "reflect.rut",
        "reflect_type_field_visible",
        "rut_runtime_reflect_type_field_visible",
        S_I32X2_I32,
    ),
    row(
        "builtin",
        "reflect.rut",
        "reflect_type_member_count",
        "rut_runtime_reflect_type_member_count",
        S_I32_I32,
    ),
    row(
        "builtin",
        "reflect.rut",
        "reflect_type_member_name",
        "rut_runtime_reflect_type_member_name",
        S_I32X2_I32,
    ),
    row(
        "builtin",
        "reflect.rut",
        "reflect_type_elem",
        "rut_runtime_reflect_type_elem",
        S_I32_I32,
    ),
    row(
        "builtin",
        "reflect.rut",
        "reflect_type_key_type",
        "rut_runtime_reflect_type_key_type",
        S_I32_I32,
    ),
    row(
        "builtin",
        "reflect.rut",
        "reflect_type_val_type",
        "rut_runtime_reflect_type_val_type",
        S_I32_I32,
    ),
    row(
        "builtin",
        "reflect.rut",
        "reflect_dispatch",
        "rut_runtime_reflect_dispatch",
        S_I32X4_I32,
    ),
    row(
        "builtin",
        "ty.rut",
        "__builtin_typeof",
        "rut_runtime_reflect_type_of",
        S_I32_I32,
    ),
    row(
        "builtin",
        "ty.rut",
        "is_same_type",
        "rut_runtime_reflect_is_same_type",
        S_I32X2_I32,
    ),
    // ---- stacktrace.rut ----
    row(
        "builtin",
        "stacktrace.rut",
        "capture",
        "rut_runtime_stack_trace_capture",
        S_EMPTY_I32,
    ),
    row(
        "builtin",
        "stacktrace.rut",
        "len",
        "rut_runtime_stack_trace_len",
        S_I32_I32,
    ),
    row(
        "builtin",
        "stacktrace.rut",
        "name",
        "rut_runtime_stack_trace_name",
        S_I32X2_I32,
    ),
    row(
        "builtin",
        "stacktrace.rut",
        "line",
        "rut_runtime_stack_trace_line",
        S_I32X2_I32,
    ),
    row(
        "builtin",
        "stacktrace.rut",
        "col",
        "rut_runtime_stack_trace_col",
        S_I32X2_I32,
    ),
    row(
        "builtin",
        "stacktrace.rut",
        "render",
        "rut_runtime_stack_trace_render",
        S_I32_I32,
    ),
    // ---- weak.rut ----
    row(
        "builtin",
        "weak.rut",
        "new",
        "rut_runtime_weak_new",
        S_I32X2_I32,
    ),
    row(
        "builtin",
        "weak.rut",
        "upgrade",
        "rut_runtime_weak_upgrade",
        S_I32_I32,
    ),
    row(
        "builtin",
        "weak.rut",
        "downgrade",
        "rut_runtime_weak_downgrade",
        S_I32X2_I32,
    ),
    row(
        "builtin",
        "weak.rut",
        "clear",
        "rut_runtime_weak_clear",
        S_I32_VOID,
    ),
    // ---- codec.rut ----
    row(
        "builtin",
        "codec.rut",
        "encode_utf8",
        "rut_runtime_codec_encode_utf8",
        S_I32_I32,
    ),
    row(
        "builtin",
        "codec.rut",
        "decode_utf8",
        "rut_runtime_codec_decode_utf8",
        S_I32_I64,
    ),
    row(
        "builtin",
        "codec.rut",
        "decode_utf8_lossy",
        "rut_runtime_codec_decode_utf8_lossy",
        S_I32_I32,
    ),
    row(
        "builtin",
        "codec.rut",
        "hex_encode",
        "rut_runtime_codec_hex_encode",
        S_I32_I32,
    ),
    row(
        "builtin",
        "codec.rut",
        "hex_decode",
        "rut_runtime_codec_hex_decode",
        S_I32_I32,
    ),
    row(
        "builtin",
        "codec.rut",
        "base64_encode",
        "rut_runtime_codec_base64_encode",
        S_I32_I32,
    ),
    row(
        "builtin",
        "codec.rut",
        "base64_decode",
        "rut_runtime_codec_base64_decode",
        S_I32_I32,
    ),
    // ---- launcher.rut (async intrinsics) ----
    row(
        "builtin",
        "launcher.rut",
        "launch",
        super::launchers::LAUNCH,
        S_I32_I32,
    ),
    row(
        "builtin",
        "launcher.rut",
        "abort",
        super::launchers::ABORT,
        S_I32_I32,
    ),
    row(
        "builtin",
        "launcher.rut",
        "sleep",
        super::launchers::SLEEP,
        Sig::new(&[Val::I64], Some(Val::I32)),
    ),
    row(
        "builtin",
        "launcher.rut",
        "race2",
        super::launchers::RACE2,
        S_I32X2_I32,
    ),
    row(
        "builtin",
        "launcher.rut",
        "race_all",
        super::launchers::RACE_ALL,
        S_I32_I32,
    ),
    row(
        "builtin",
        "launcher.rut",
        "completer",
        super::launchers::COMPLETER,
        S_EMPTY_I32,
    ),
    row(
        "builtin",
        "launcher.rut",
        "resolve",
        super::launchers::RESOLVE,
        super::launchers::RESOLVE_SIG,
    ),
];

pub fn builtin_row(export: &str) -> Option<&'static BuiltinRow> {
    BUILTINS.iter().find(|b| b.entry.name == export)
}

/// True for a builtin source leaf (module/leaf) — excluded from provider
/// host demands.
pub fn is_builtin_row(module: &str, leaf: &str) -> bool {
    BUILTINS
        .iter()
        .any(|b| b.module == module && b.leaf == leaf)
}
