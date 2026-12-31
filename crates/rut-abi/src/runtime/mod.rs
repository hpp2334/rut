//! Runtime ABI tables: status enums, engine import hooks, runtime export
//! signatures and globals, guest import/export allowlists, values/Nat
//! lowering and the canonical intrinsic ABI catalog.

use crate::sig::{Sig, Val};

mod intrinsic;
pub mod values;

pub use intrinsic::{IntrinsicCategory, IntrinsicRow, IntrinsicTable, INTRINSICS};

pub use crate::packet::{TrapKind, TrapPacket};

// ---- status enums ----

/// Poll function status (`rut_poll` / `complete_poll`).
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PollStatus {
    Pending = 0,
    Done = 1,
    Failed = 2,
    Cancelled = 3,
}

impl PollStatus {
    pub const fn from_i32(v: i32) -> Option<PollStatus> {
        match v {
            0 => Some(PollStatus::Pending),
            1 => Some(PollStatus::Done),
            2 => Some(PollStatus::Failed),
            3 => Some(PollStatus::Cancelled),
            _ => None,
        }
    }
    pub const fn as_i32(self) -> i32 {
        self as i32
    }
}

/// Host-future record status (`rut:engine.host_future_status`).
#[repr(i32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum HostFutureStatus {
    Running = 0,
    Done = 1,
    Failed = 2,
    Cancelled = 3,
}

impl HostFutureStatus {
    pub const fn from_i32(v: i32) -> Option<HostFutureStatus> {
        match v {
            0 => Some(HostFutureStatus::Running),
            1 => Some(HostFutureStatus::Done),
            2 => Some(HostFutureStatus::Failed),
            3 => Some(HostFutureStatus::Cancelled),
            _ => None,
        }
    }
    pub const fn as_i32(self) -> i32 {
        self as i32
    }
}

/// Host result/settle status (`host_result_status`, `host_future_settle`
/// reads `PacketHeader.status`, provider result-block status).
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SettleStatus {
    Ok = 0,
    Failed = 1,
    Cancelled = 2,
}

impl SettleStatus {
    pub const fn from_u32(v: u32) -> Option<SettleStatus> {
        match v {
            0 => Some(SettleStatus::Ok),
            1 => Some(SettleStatus::Failed),
            2 => Some(SettleStatus::Cancelled),
            _ => None,
        }
    }
    pub const fn as_u32(self) -> u32 {
        self as u32
    }
}

/// `FutureAwait` return enum (its own values, not a provider status).
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FutureAwaitStatus {
    Ready = 0,
    Pending = 1,
    Failed = 2,
    Cancelled = 3,
    ColdStarted = 4,
}

impl FutureAwaitStatus {
    pub const fn as_i32(self) -> i32 {
        self as i32
    }
}

// ---- globals / modules / names ----

pub const MEMORY_MODULE: &str = "rut:memory";
pub const MEMORY_NAME: &str = "memory";
pub const TABLE_MODULE: &str = "rut:table";
pub const TABLE_NAME: &str = "table";
pub const RUNTIME_MODULE: &str = "rut:runtime";
pub const HOST_MODULE: &str = "rut:host";
pub const ENGINE_MODULE: &str = "rut:engine";
pub const PROVIDER_MODULE: &str = "rut:provider";
pub const GLUE_MODULE: &str = "rut:glue";

pub const FUEL_GLOBAL: &str = "__fuel";
pub const FUEL_USED_GLOBAL: &str = "__fuel_used";
pub const FUEL_INIT: i64 = -1;
pub const FUEL_USED_INIT: i64 = 0;
pub const FUEL_UNCAPPED: i64 = -1;
pub const FUEL_UNIT: i64 = 1;

pub const FUEL_EXHAUSTED_EXPORT: &str = "rut_runtime_fuel_exhausted";
pub const FUEL_EXHAUSTED_IMPORT: &str = "fuel_exhausted";
pub const FATAL_TRAP_IMPORT: &str = "fatal_trap";
pub const OPAQUE_RETAIN_IMPORT: &str = "opaque_retain";
pub const OPAQUE_DROP_IMPORT: &str = "opaque_drop";
pub const HOST_FUTURE_CANCEL_IMPORT: &str = "host_future_cancel";
pub const HOST_FUTURE_STATUS_IMPORT: &str = "host_future_status";
pub const HOST_FUTURE_LEN_IMPORT: &str = "host_future_len";
pub const HOST_FUTURE_READ_IMPORT: &str = "host_future_read";
pub const HOST_FUTURE_RELEASE_IMPORT: &str = "host_future_release";
pub const HOST_RESULT_STATUS_IMPORT: &str = "host_result_status";
pub const HOST_RESULT_LEN_IMPORT: &str = "host_result_len";
pub const HOST_RESULT_READ_IMPORT: &str = "host_result_read";
pub const HOST_RESULT_RELEASE_IMPORT: &str = "host_result_release";

/// A function import/export signature entry.
#[derive(Clone, Copy, Debug)]
pub struct FnSig {
    pub name: &'static str,
    pub sig: Sig,
}

/// Engine hooks imported by the runtime from `rut:engine`.
pub const ENGINE_IMPORTS: &[FnSig] = &[
    FnSig {
        name: FUEL_EXHAUSTED_IMPORT,
        sig: Sig::void(&[]),
    },
    FnSig {
        name: FATAL_TRAP_IMPORT,
        sig: Sig::void(&[Val::I32]),
    },
    FnSig {
        name: OPAQUE_RETAIN_IMPORT,
        sig: Sig::new(&[Val::I32], Some(Val::I32)),
    },
    FnSig {
        name: OPAQUE_DROP_IMPORT,
        sig: Sig::new(&[Val::I32], Some(Val::I32)),
    },
    FnSig {
        name: HOST_FUTURE_CANCEL_IMPORT,
        sig: Sig::new(&[Val::I32], Some(Val::I32)),
    },
    FnSig {
        name: HOST_FUTURE_STATUS_IMPORT,
        sig: Sig::new(&[Val::I32], Some(Val::I32)),
    },
    FnSig {
        name: HOST_FUTURE_LEN_IMPORT,
        sig: Sig::new(&[Val::I32], Some(Val::I64)),
    },
    FnSig {
        name: HOST_FUTURE_READ_IMPORT,
        sig: Sig::new(&[Val::I32, Val::I32, Val::I32], Some(Val::I32)),
    },
    FnSig {
        name: HOST_FUTURE_RELEASE_IMPORT,
        sig: Sig::void(&[Val::I32]),
    },
    FnSig {
        name: HOST_RESULT_STATUS_IMPORT,
        sig: Sig::new(&[Val::I32], Some(Val::I32)),
    },
    FnSig {
        name: HOST_RESULT_LEN_IMPORT,
        sig: Sig::new(&[Val::I32], Some(Val::I64)),
    },
    FnSig {
        name: HOST_RESULT_READ_IMPORT,
        sig: Sig::new(&[Val::I32, Val::I32, Val::I32], Some(Val::I32)),
    },
    FnSig {
        name: HOST_RESULT_RELEASE_IMPORT,
        sig: Sig::void(&[Val::I32]),
    },
];

// ---- signature shorthands ----

pub const S_VOID: Sig = Sig::new(&[], None);
pub const S_I32_VOID: Sig = Sig::new(&[Val::I32], None);
pub const S_I32_I32: Sig = Sig::new(&[Val::I32], Some(Val::I32));
pub const S_I32X2_I32: Sig = Sig::new(&[Val::I32, Val::I32], Some(Val::I32));
pub const S_I32X2_VOID: Sig = Sig::new(&[Val::I32, Val::I32], None);
pub const S_I32X3_I32: Sig = Sig::new(&[Val::I32, Val::I32, Val::I32], Some(Val::I32));
pub const S_I32X3_VOID: Sig = Sig::new(&[Val::I32, Val::I32, Val::I32], None);
pub const S_I32X4_I32: Sig = Sig::new(&[Val::I32, Val::I32, Val::I32, Val::I32], Some(Val::I32));
pub const S_I32X2_I64: Sig = Sig::new(&[Val::I32, Val::I32], Some(Val::I64));
pub const S_I64_I32: Sig = Sig::new(&[Val::I64], Some(Val::I32));
pub const S_I64_VOID: Sig = Sig::new(&[Val::I64], None);
pub const S_I32_I64: Sig = Sig::new(&[Val::I32], Some(Val::I64));
pub const S_I32_I64_VOID: Sig = Sig::new(&[Val::I32, Val::I64], None);
pub const S_I32_I64_I32_I64: Sig = Sig::new(&[Val::I32, Val::I64, Val::I32], Some(Val::I64));
pub const S_I32_I32_I64_I32: Sig =
    Sig::new(&[Val::I32, Val::I32, Val::I64, Val::I32], Some(Val::I32));
pub const S_I32_I64_I32_VOID: Sig = Sig::new(&[Val::I32, Val::I64, Val::I32], None);
pub const S_I32_I32_I32_I64_I32: Sig = Sig::new(
    &[Val::I32, Val::I32, Val::I32, Val::I64, Val::I32],
    Some(Val::I32),
);
pub const S_I32X6_I32: Sig = Sig::new(
    &[Val::I32, Val::I32, Val::I32, Val::I32, Val::I32, Val::I32],
    Some(Val::I32),
);
pub const S_EMPTY_I32: Sig = Sig::new(&[], Some(Val::I32));
pub const S_EMPTY_I64: Sig = Sig::new(&[], Some(Val::I64));

/// Runtime ABI function exports (core + task/future/fault/host APIs).
pub const RUNTIME_EXPORTS: &[FnSig] = &[
    FnSig {
        name: "rut_runtime_init",
        sig: S_I32_I64_VOID,
    },
    FnSig {
        name: "rut_runtime_heap_used",
        sig: S_EMPTY_I64,
    },
    FnSig {
        name: "rut_runtime_heap_peak",
        sig: S_EMPTY_I64,
    },
    FnSig {
        name: FUEL_EXHAUSTED_EXPORT,
        sig: S_VOID,
    },
    FnSig {
        name: "rut_runtime_drain",
        sig: S_VOID,
    },
    // faults
    FnSig {
        name: "rut_runtime_fault_pending",
        sig: S_EMPTY_I32,
    },
    FnSig {
        name: "rut_runtime_fault_take",
        sig: S_EMPTY_I32,
    },
    FnSig {
        name: "rut_runtime_fault_raise",
        sig: S_I32_VOID,
    },
    FnSig {
        name: "rut_runtime_fault_new",
        sig: S_I32X6_I32,
    },
    FnSig {
        name: "rut_runtime_trap_len",
        sig: S_I32_I32,
    },
    FnSig {
        name: "rut_runtime_trap_read",
        sig: S_I32X3_I32,
    },
    FnSig {
        name: "rut_runtime_trap_free",
        sig: S_I32_VOID,
    },
    FnSig {
        name: "rut_runtime_terminal_trap",
        sig: S_I32_VOID,
    },
    FnSig {
        name: "rut_runtime_terminal_trap_take",
        sig: S_EMPTY_I32,
    },
    FnSig {
        name: "rut_runtime_terminal_trap_len",
        sig: S_EMPTY_I32,
    },
    FnSig {
        name: "rut_runtime_terminal_fault",
        sig: S_I32_VOID,
    },
    // tasks / futures / clock
    FnSig {
        name: "rut_runtime_ready",
        sig: S_EMPTY_I32,
    },
    FnSig {
        name: "rut_runtime_task_poll_fn",
        sig: S_I32_I32,
    },
    FnSig {
        name: "rut_runtime_task_fut",
        sig: S_I32_I32,
    },
    FnSig {
        name: "rut_runtime_task_state_ptr",
        sig: S_I32_I32,
    },
    FnSig {
        name: "rut_runtime_complete_poll",
        sig: S_I32X2_VOID,
    },
    FnSig {
        name: "rut_runtime_pending",
        sig: S_EMPTY_I32,
    },
    FnSig {
        name: "rut_runtime_next_deadline",
        sig: S_EMPTY_I64,
    },
    FnSig {
        name: "rut_runtime_advance",
        sig: S_I64_I32,
    },
    FnSig {
        name: "rut_runtime_cancel_all",
        sig: S_EMPTY_I32,
    },
    FnSig {
        name: "rut_runtime_cancel_task",
        sig: S_I32_I32,
    },
    FnSig {
        name: "rut_runtime_future_cancelled",
        sig: S_I32_I32,
    },
    // temp / packet / trace / opaque
    FnSig {
        name: "rut_runtime_temp_alloc",
        sig: S_I32_I32,
    },
    FnSig {
        name: "rut_runtime_temp_free",
        sig: S_I32_I32,
    },
    FnSig {
        name: "rut_runtime_packet_alloc",
        sig: S_I32_I32,
    },
    FnSig {
        name: "rut_runtime_packet_free",
        sig: S_I32_I32,
    },
    FnSig {
        name: "rut_runtime_trace_push",
        sig: S_I32_VOID,
    },
    FnSig {
        name: "rut_runtime_trace_site",
        sig: S_I32_VOID,
    },
    FnSig {
        name: "rut_runtime_trace_pop",
        sig: S_VOID,
    },
    FnSig {
        name: "rut_runtime_site_set",
        sig: S_I32X3_VOID,
    },
    FnSig {
        name: "rut_runtime_opaque_retain",
        sig: S_I32_I32,
    },
    FnSig {
        name: "rut_runtime_opaque_drop",
        sig: S_I32_I32,
    },
    // host future / result delivery
    FnSig {
        name: "rut_runtime_host_buffer",
        sig: S_I32_I32,
    },
    FnSig {
        name: "rut_runtime_host_future_settle",
        sig: S_I32X3_I32,
    },
    FnSig {
        name: "rut_runtime_future_from_host",
        sig: S_I32X2_I32,
    },
    FnSig {
        name: "rut_runtime_adopt_host_result",
        sig: S_I32X2_I64,
    },
    // future intrinsics
    FnSig {
        name: "rut_runtime_state_alloc",
        sig: S_I32_I32,
    },
    FnSig {
        name: "rut_runtime_future_mint",
        sig: S_I32X3_I32,
    },
    FnSig {
        name: "rut_runtime_future_retain",
        sig: S_I32_I32,
    },
    FnSig {
        name: "rut_runtime_future_release",
        sig: S_I32_VOID,
    },
    FnSig {
        name: "rut_runtime_future_await",
        sig: S_I32_I32,
    },
    FnSig {
        name: "rut_runtime_future_take",
        sig: S_I32X2_I64,
    },
    FnSig {
        name: "rut_runtime_future_raise",
        sig: S_I32_I32,
    },
    FnSig {
        name: "rut_runtime_future_resolve",
        sig: S_I32_I64_I32_VOID,
    },
    FnSig {
        name: "rut_runtime_future_reject",
        sig: S_I32X3_VOID,
    },
    FnSig {
        name: "rut_runtime_future_cancel",
        sig: S_I32_VOID,
    },
    FnSig {
        name: "rut_runtime_release_state",
        sig: S_I32X2_VOID,
    },
    // value accessors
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
    FnSig {
        name: "rut_runtime_value_opaque_unbox",
        sig: S_I32X2_I64,
    },
    FnSig {
        name: "rut_runtime_check_length",
        sig: S_I32X2_I32,
    },
    // reflect packet codec (one runtime packet grammar)
    FnSig {
        name: "rut_runtime_reflect_packet_new",
        sig: S_EMPTY_I32,
    },
    FnSig {
        name: "rut_runtime_reflect_packet_push",
        sig: Sig::new(&[Val::I32, Val::I32, Val::I64], None),
    },
    FnSig {
        name: "rut_runtime_reflect_packet_finish",
        sig: S_I32_I32,
    },
    FnSig {
        name: "rut_runtime_reflect_packet_len",
        sig: S_I32_I32,
    },
    FnSig {
        name: "rut_runtime_reflect_packet_decode_new",
        sig: S_I32X2_I32,
    },
    FnSig {
        name: "rut_runtime_reflect_packet_take",
        sig: S_I32X2_I64,
    },
    FnSig {
        name: "rut_runtime_reflect_packet_decode_end",
        sig: S_I32_VOID,
    },
    FnSig {
        name: "rut_runtime_reflect_packet_failed",
        sig: S_I32_I32,
    },
];

/// Exported runtime globals.
#[derive(Clone, Copy, Debug)]
pub struct GlobalDesc {
    pub name: &'static str,
    pub mutable: bool,
    pub val: Val,
    pub init_i64: i64,
}

pub const RUNTIME_GLOBALS: &[GlobalDesc] = &[
    GlobalDesc {
        name: FUEL_GLOBAL,
        mutable: true,
        val: Val::I64,
        init_i64: FUEL_INIT,
    },
    GlobalDesc {
        name: FUEL_USED_GLOBAL,
        mutable: true,
        val: Val::I64,
        init_i64: FUEL_USED_INIT,
    },
];

/// Find a runtime function export signature by name.
pub fn runtime_export(name: &str) -> Option<&'static FnSig> {
    RUNTIME_EXPORTS
        .iter()
        .chain(values::VALUES.iter())
        .chain(values::FLOAT_EXPORTS.iter())
        .chain(
            INTRINSICS
                .iter()
                .filter_map(|row| row.runtime_export().map(|_| &row.entry)),
        )
        .find(|e| e.name == name)
}

/// Find an engine import signature by name.
pub fn engine_import(name: &str) -> Option<&'static FnSig> {
    ENGINE_IMPORTS.iter().find(|e| e.name == name)
}

/// True when `name` is an exported runtime function (any category).
pub fn is_runtime_export(name: &str) -> bool {
    runtime_export(name).is_some()
}

/// Guest import placeholder spelling for uniform host rows: `h{:08x}`.
pub const HOST_IMPORT_PREFIX: &str = "h";
pub const HOST_ROW_SIG: Sig = Sig::new(&[Val::I32, Val::I32], Some(Val::I32));

/// Uniform guest host-row import signature check.
pub fn is_host_import_field(name: &str) -> bool {
    crate::provider::is_binding_field(name)
}
