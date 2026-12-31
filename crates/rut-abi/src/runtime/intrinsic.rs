//! The canonical intrinsic ABI catalog: every `builtin` intrinsic row
//! (reflect/type views, StackTrace, Weak, codec, launchers) with its
//! owner, source module/leaf, runtime export name and wasm signature.
//!
//! These rows are implemented by `rut-runtime`; they are excluded from
//! provider host demands. `rut-compiler`'s `IntrinsicTable` is the lone
//! lowering-shape/class view keyed by these rows. An empty export name
//! marks a compiler-inlined row with no runtime export (today: `panic`).

use super::{
    FnSig, S_EMPTY_I32, S_I32X2_I32, S_I32X3_I32, S_I32X4_I32, S_I32_I32, S_I32_VOID, S_I64_I32,
};
use crate::wire::sig::{Sig, Val};

/// The row's honest family: reflection/type views, runtime-backed
/// builtins, or the `Future`/async launcher vocabulary.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum IntrinsicCategory {
    Reflect,
    Builtin,
    Launcher,
}

/// One canonical intrinsic row.
#[derive(Clone, Copy, Debug)]
pub struct IntrinsicRow {
    pub owner: &'static str,
    pub module: &'static str,
    pub leaf: &'static str,
    /// The runtime export name, or empty for an inline-lowered row.
    pub export_name: &'static str,
    /// The runtime export's wasm signature (and the export name beside it).
    pub entry: FnSig,
    pub category: IntrinsicCategory,
}

impl IntrinsicRow {
    /// The runtime export name, or `None` for an inline-lowered row.
    pub const fn runtime_export(&self) -> Option<&'static str> {
        if self.export_name.is_empty() {
            None
        } else {
            Some(self.export_name)
        }
    }
}

const S_I32_I64: Sig = Sig::new(&[Val::I32], Some(Val::I64));
const S_RESOLVE: Sig = Sig::new(&[Val::I32, Val::I64, Val::I32], Some(Val::I32));

const fn row(
    category: IntrinsicCategory,
    owner: &'static str,
    module: &'static str,
    leaf: &'static str,
    name: &'static str,
    sig: Sig,
) -> IntrinsicRow {
    IntrinsicRow {
        owner,
        module,
        leaf,
        export_name: name,
        entry: FnSig { name, sig },
        category,
    }
}

/// The canonical ABI intrinsic catalog. Row identity is its index.
pub const INTRINSICS: &[IntrinsicRow] = &[
    // ---- reflect.rut ----
    row(
        IntrinsicCategory::Reflect,
        "builtin",
        "reflect.rut",
        "reflect_value_type",
        "rut_runtime_reflect_value_type",
        S_I32_I32,
    ),
    row(
        IntrinsicCategory::Reflect,
        "builtin",
        "reflect.rut",
        "reflect_value_kind",
        "rut_runtime_reflect_value_kind",
        S_I32_I32,
    ),
    row(
        IntrinsicCategory::Reflect,
        "builtin",
        "reflect.rut",
        "reflect_value_field",
        "rut_runtime_reflect_value_field",
        S_I32X2_I32,
    ),
    row(
        IntrinsicCategory::Reflect,
        "builtin",
        "reflect.rut",
        "reflect_value_set_field",
        "rut_runtime_reflect_value_set_field",
        S_I32X3_I32,
    ),
    row(
        IntrinsicCategory::Reflect,
        "builtin",
        "reflect.rut",
        "reflect_value_is_nil",
        "rut_runtime_reflect_value_is_nil",
        S_I32_I32,
    ),
    row(
        IntrinsicCategory::Reflect,
        "builtin",
        "reflect.rut",
        "reflect_value_unwrap",
        "rut_runtime_reflect_value_unwrap",
        S_I32_I32,
    ),
    row(
        IntrinsicCategory::Reflect,
        "builtin",
        "reflect.rut",
        "reflect_value_enum_member",
        "rut_runtime_reflect_value_enum_member",
        S_I32_I32,
    ),
    row(
        IntrinsicCategory::Reflect,
        "builtin",
        "reflect.rut",
        "reflect_value_length",
        "rut_runtime_reflect_value_length",
        S_I32_I32,
    ),
    row(
        IntrinsicCategory::Reflect,
        "builtin",
        "reflect.rut",
        "reflect_value_at",
        "rut_runtime_reflect_value_at",
        S_I32X2_I32,
    ),
    row(
        IntrinsicCategory::Reflect,
        "builtin",
        "reflect.rut",
        "reflect_value_entries",
        "rut_runtime_reflect_value_entries",
        S_I32_I32,
    ),
    row(
        IntrinsicCategory::Reflect,
        "builtin",
        "reflect.rut",
        "reflect_value_get",
        "rut_runtime_reflect_value_get",
        S_I32X2_I32,
    ),
    row(
        IntrinsicCategory::Reflect,
        "builtin",
        "reflect.rut",
        "reflect_build",
        "rut_runtime_reflect_build",
        S_I32X2_I32,
    ),
    row(
        IntrinsicCategory::Reflect,
        "builtin",
        "reflect.rut",
        "reflect_array",
        "rut_runtime_reflect_array",
        S_I32X2_I32,
    ),
    row(
        IntrinsicCategory::Reflect,
        "builtin",
        "reflect.rut",
        "reflect_map",
        "rut_runtime_reflect_map",
        S_I32X2_I32,
    ),
    row(
        IntrinsicCategory::Reflect,
        "builtin",
        "reflect.rut",
        "reflect_enum_member",
        "rut_runtime_reflect_enum_member",
        S_I32X2_I32,
    ),
    row(
        IntrinsicCategory::Reflect,
        "builtin",
        "reflect.rut",
        "reflect_option",
        "rut_runtime_reflect_option",
        S_I32X3_I32,
    ),
    row(
        IntrinsicCategory::Reflect,
        "builtin",
        "reflect.rut",
        "reflect_type_kind",
        "rut_runtime_reflect_type_kind",
        S_I32_I32,
    ),
    row(
        IntrinsicCategory::Reflect,
        "builtin",
        "reflect.rut",
        "reflect_type_name",
        "rut_runtime_reflect_type_name",
        S_I32_I32,
    ),
    row(
        IntrinsicCategory::Reflect,
        "builtin",
        "reflect.rut",
        "reflect_type_field_count",
        "rut_runtime_reflect_type_field_count",
        S_I32_I32,
    ),
    row(
        IntrinsicCategory::Reflect,
        "builtin",
        "reflect.rut",
        "reflect_type_field_name",
        "rut_runtime_reflect_type_field_name",
        S_I32X2_I32,
    ),
    row(
        IntrinsicCategory::Reflect,
        "builtin",
        "reflect.rut",
        "reflect_type_field_type",
        "rut_runtime_reflect_type_field_type",
        S_I32X2_I32,
    ),
    row(
        IntrinsicCategory::Reflect,
        "builtin",
        "reflect.rut",
        "reflect_type_field_visible",
        "rut_runtime_reflect_type_field_visible",
        S_I32X2_I32,
    ),
    row(
        IntrinsicCategory::Reflect,
        "builtin",
        "reflect.rut",
        "reflect_type_member_count",
        "rut_runtime_reflect_type_member_count",
        S_I32_I32,
    ),
    row(
        IntrinsicCategory::Reflect,
        "builtin",
        "reflect.rut",
        "reflect_type_member_name",
        "rut_runtime_reflect_type_member_name",
        S_I32X2_I32,
    ),
    row(
        IntrinsicCategory::Reflect,
        "builtin",
        "reflect.rut",
        "reflect_type_element",
        "rut_runtime_reflect_type_element",
        S_I32_I32,
    ),
    row(
        IntrinsicCategory::Reflect,
        "builtin",
        "reflect.rut",
        "reflect_type_key_type",
        "rut_runtime_reflect_type_key_type",
        S_I32_I32,
    ),
    row(
        IntrinsicCategory::Reflect,
        "builtin",
        "reflect.rut",
        "reflect_type_value_type",
        "rut_runtime_reflect_type_value_type",
        S_I32_I32,
    ),
    row(
        IntrinsicCategory::Reflect,
        "builtin",
        "reflect.rut",
        "reflect_dispatch",
        "rut_runtime_reflect_dispatch",
        S_I32X4_I32,
    ),
    // ---- ty.rut ----
    row(
        IntrinsicCategory::Reflect,
        "builtin",
        "ty.rut",
        "__builtin_typeof",
        "rut_runtime_reflect_type_of",
        S_I32_I32,
    ),
    row(
        IntrinsicCategory::Reflect,
        "builtin",
        "ty.rut",
        "is_same_type",
        "rut_runtime_reflect_is_same_type",
        S_I32X2_I32,
    ),
    // ---- stacktrace.rut ----
    row(
        IntrinsicCategory::Builtin,
        "builtin",
        "stacktrace.rut",
        "capture",
        "rut_runtime_stack_trace_capture",
        S_EMPTY_I32,
    ),
    row(
        IntrinsicCategory::Builtin,
        "builtin",
        "stacktrace.rut",
        "length",
        "rut_runtime_stack_trace_length",
        S_I32_I32,
    ),
    row(
        IntrinsicCategory::Builtin,
        "builtin",
        "stacktrace.rut",
        "name",
        "rut_runtime_stack_trace_name",
        S_I32X2_I32,
    ),
    row(
        IntrinsicCategory::Builtin,
        "builtin",
        "stacktrace.rut",
        "line",
        "rut_runtime_stack_trace_line",
        S_I32X2_I32,
    ),
    row(
        IntrinsicCategory::Builtin,
        "builtin",
        "stacktrace.rut",
        "column",
        "rut_runtime_stack_trace_column",
        S_I32X2_I32,
    ),
    row(
        IntrinsicCategory::Builtin,
        "builtin",
        "stacktrace.rut",
        "render",
        "rut_runtime_stack_trace_render",
        S_I32_I32,
    ),
    // ---- weak.rut ----
    row(
        IntrinsicCategory::Builtin,
        "builtin",
        "weak.rut",
        "new",
        "rut_runtime_weak_new",
        S_I32X2_I32,
    ),
    row(
        IntrinsicCategory::Builtin,
        "builtin",
        "weak.rut",
        "upgrade",
        "rut_runtime_weak_upgrade",
        S_I32_I32,
    ),
    row(
        IntrinsicCategory::Builtin,
        "builtin",
        "weak.rut",
        "downgrade",
        "rut_runtime_weak_downgrade",
        S_I32X2_I32,
    ),
    row(
        IntrinsicCategory::Builtin,
        "builtin",
        "weak.rut",
        "clear",
        "rut_runtime_weak_clear",
        S_I32_VOID,
    ),
    // ---- codec.rut ----
    row(
        IntrinsicCategory::Builtin,
        "builtin",
        "codec.rut",
        "encode_utf8",
        "rut_runtime_codec_encode_utf8",
        S_I32_I32,
    ),
    row(
        IntrinsicCategory::Builtin,
        "builtin",
        "codec.rut",
        "decode_utf8",
        "rut_runtime_codec_decode_utf8",
        S_I32_I64,
    ),
    row(
        IntrinsicCategory::Builtin,
        "builtin",
        "codec.rut",
        "decode_utf8_lossy",
        "rut_runtime_codec_decode_utf8_lossy",
        S_I32_I32,
    ),
    row(
        IntrinsicCategory::Builtin,
        "builtin",
        "codec.rut",
        "hex_encode",
        "rut_runtime_codec_hex_encode",
        S_I32_I32,
    ),
    row(
        IntrinsicCategory::Builtin,
        "builtin",
        "codec.rut",
        "hex_decode",
        "rut_runtime_codec_hex_decode",
        S_I32_I32,
    ),
    row(
        IntrinsicCategory::Builtin,
        "builtin",
        "codec.rut",
        "base64_encode",
        "rut_runtime_codec_base64_encode",
        S_I32_I32,
    ),
    row(
        IntrinsicCategory::Builtin,
        "builtin",
        "codec.rut",
        "base64_decode",
        "rut_runtime_codec_base64_decode",
        S_I32_I32,
    ),
    // ---- launcher.rut ----
    row(
        IntrinsicCategory::Launcher,
        "builtin",
        "launcher.rut",
        "launch",
        "rut_runtime_launch",
        S_I32_I32,
    ),
    row(
        IntrinsicCategory::Launcher,
        "builtin",
        "launcher.rut",
        "abort",
        "rut_runtime_abort",
        S_I32_I32,
    ),
    row(
        IntrinsicCategory::Launcher,
        "builtin",
        "launcher.rut",
        "sleep",
        "rut_runtime_sleep",
        S_I64_I32,
    ),
    row(
        IntrinsicCategory::Launcher,
        "builtin",
        "launcher.rut",
        "race2",
        "rut_runtime_race2",
        S_I32X2_I32,
    ),
    row(
        IntrinsicCategory::Launcher,
        "builtin",
        "launcher.rut",
        "race_all",
        "rut_runtime_race_all",
        S_I32_I32,
    ),
    row(
        IntrinsicCategory::Launcher,
        "builtin",
        "launcher.rut",
        "completer",
        "rut_runtime_completer",
        S_EMPTY_I32,
    ),
    row(
        IntrinsicCategory::Launcher,
        "builtin",
        "launcher.rut",
        "resolve",
        "rut_runtime_resolve",
        S_RESOLVE,
    ),
    // ---- codec.rut ----
    row(
        IntrinsicCategory::Builtin,
        "builtin",
        "codec.rut",
        "panic",
        "",
        S_I32_VOID,
    ),
];

/// The catalog's lookup home.
pub struct IntrinsicTable;

impl IntrinsicTable {
    /// The one static catalog handle.
    pub fn get() -> &'static IntrinsicTable {
        static TABLE: IntrinsicTable = IntrinsicTable;
        &TABLE
    }

    /// Every canonical row in catalog order.
    pub fn rows(&self) -> &'static [IntrinsicRow] {
        INTRINSICS
    }

    /// Find one row by its owner and source leaf.
    pub fn row(&self, owner: &str, leaf: &str) -> Option<&'static IntrinsicRow> {
        INTRINSICS
            .iter()
            .find(|row| row.owner == owner && row.leaf == leaf)
    }

    /// The runtime export name for a source leaf (if the row is
    /// runtime-exported).
    pub fn export(&self, leaf: &str) -> Option<&'static str> {
        INTRINSICS
            .iter()
            .find(|row| row.leaf == leaf)
            .and_then(IntrinsicRow::runtime_export)
    }

    /// Find the row behind a runtime export name.
    pub fn by_export(&self, export: &str) -> Option<&'static IntrinsicRow> {
        INTRINSICS
            .iter()
            .find(|row| row.runtime_export() == Some(export))
    }

    /// Find a row by its catalog index (its stable id).
    pub fn by_id(&self, id: u32) -> Option<&'static IntrinsicRow> {
        INTRINSICS.get(id as usize)
    }

    /// True for a builtin source module/leaf pair.
    pub fn is_builtin_row(&self, module: &str, leaf: &str) -> bool {
        INTRINSICS
            .iter()
            .any(|row| row.module == module && row.leaf == leaf)
    }
}
