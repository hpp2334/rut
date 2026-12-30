//! Launcher intrinsic table (the async vocabulary) pinned in ABI v1.
//!
//! All future arguments/results are runtime future handles (positive i32).
//! `resolve` borrows `value_bits:i64` (full u64 value bits, including
//! i64/u64/f64 payloads) plus the static descriptor id: on success it
//! acquires its own answer reference, and on failure it consumes nothing.

use super::{FnSig, S_EMPTY_I32, S_I32_I32};
use crate::sig::{Sig, Val};

pub const LAUNCH: &str = "rut_runtime_launch";
pub const ABORT: &str = "rut_runtime_abort";
pub const SLEEP: &str = "rut_runtime_sleep";
pub const RACE2: &str = "rut_runtime_race2";
pub const RACE_ALL: &str = "rut_runtime_race_all";
pub const COMPLETER: &str = "rut_runtime_completer";
pub const RESOLVE: &str = "rut_runtime_resolve";

pub const RESOLVE_SIG: Sig = Sig::new(&[Val::I32, Val::I64, Val::I32], Some(Val::I32));

/// Launcher exports: name, signature, builtin source owner/module/leaf.
#[derive(Clone, Copy, Debug)]
pub struct LauncherRow {
    pub entry: FnSig,
    pub module: &'static str,
    pub leaf: &'static str,
    pub is_async_row: bool,
}

pub const LAUNCHERS: &[LauncherRow] = &[
    LauncherRow {
        entry: FnSig {
            name: LAUNCH,
            sig: S_I32_I32,
        },
        module: "launcher.rut",
        leaf: "launch",
        is_async_row: false,
    },
    LauncherRow {
        entry: FnSig {
            name: ABORT,
            sig: S_I32_I32,
        },
        module: "launcher.rut",
        leaf: "abort",
        is_async_row: false,
    },
    LauncherRow {
        entry: FnSig {
            name: SLEEP,
            sig: Sig::new(&[Val::I64], Some(Val::I32)),
        },
        module: "launcher.rut",
        leaf: "sleep",
        is_async_row: false,
    },
    LauncherRow {
        entry: FnSig {
            name: RACE2,
            sig: Sig::new(&[Val::I32, Val::I32], Some(Val::I32)),
        },
        module: "launcher.rut",
        leaf: "race2",
        is_async_row: false,
    },
    LauncherRow {
        entry: FnSig {
            name: RACE_ALL,
            sig: S_I32_I32,
        },
        module: "launcher.rut",
        leaf: "race_all",
        is_async_row: false,
    },
    LauncherRow {
        entry: FnSig {
            name: COMPLETER,
            sig: S_EMPTY_I32,
        },
        module: "launcher.rut",
        leaf: "completer",
        is_async_row: false,
    },
    LauncherRow {
        entry: FnSig {
            name: RESOLVE,
            sig: RESOLVE_SIG,
        },
        module: "launcher.rut",
        leaf: "resolve",
        is_async_row: false,
    },
];

pub fn launcher(name: &str) -> Option<&'static LauncherRow> {
    LAUNCHERS.iter().find(|l| l.entry.name == name)
}
