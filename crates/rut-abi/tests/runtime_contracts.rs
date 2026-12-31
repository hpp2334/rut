use rut_abi::runtime::values::{FLOAT_EXPORTS, VALUES};
use rut_abi::runtime::*;
use rut_abi::thunks::*;
use rut_abi::{Sig, Val};

#[test]
fn runtime_statuses_imports_exports_and_values() {
    assert_eq!(PollStatus::Pending as i32, 0);
    assert_eq!(PollStatus::Done as i32, 1);
    assert_eq!(PollStatus::Failed as i32, 2);
    assert_eq!(PollStatus::Cancelled as i32, 3);
    assert_eq!(HostFutureStatus::Running as i32, 0);
    assert_eq!(HostFutureStatus::Done as i32, 1);
    assert_eq!(HostFutureStatus::Failed as i32, 2);
    assert_eq!(HostFutureStatus::Cancelled as i32, 3);
    assert_eq!(SettleStatus::Ok as u32, 0);
    assert_eq!(SettleStatus::Failed as u32, 1);
    assert_eq!(SettleStatus::Cancelled as u32, 2);
    assert_eq!(FutureAwaitStatus::Ready as i32, 0);
    assert_eq!(FutureAwaitStatus::Pending as i32, 1);
    assert_eq!(FutureAwaitStatus::Failed as i32, 2);
    assert_eq!(FutureAwaitStatus::Cancelled as i32, 3);
    assert_eq!(FutureAwaitStatus::ColdStarted as i32, 4);
    assert_eq!(FUEL_GLOBAL, "__fuel");
    assert_eq!(FUEL_USED_GLOBAL, "__fuel_used");
    assert_eq!(FUEL_INIT, -1);
    assert_eq!(FUEL_USED_INIT, 0);
    assert_eq!(RUNTIME_GLOBALS.len(), 2);
    assert_eq!(ENGINE_IMPORTS.len(), 13);
    assert_eq!(
        engine_import("fatal_trap").unwrap().sig,
        Sig::void(&[Val::I32])
    );
    assert_eq!(
        engine_import("host_future_len").unwrap().sig,
        Sig::new(&[Val::I32], Some(Val::I64))
    );
    assert_eq!(
        engine_import("host_result_read").unwrap().sig,
        Sig::new(&[Val::I32, Val::I32, Val::I32], Some(Val::I32))
    );
    assert!(engine_import("none").is_none());
    // all runtime export names unique
    let mut names = std::collections::BTreeSet::new();
    for e in RUNTIME_EXPORTS.iter().chain(VALUES).chain(FLOAT_EXPORTS) {
        assert!(names.insert(e.name), "duplicate export {}", e.name);
    }
    let mut intrinsic_exports = std::collections::BTreeSet::new();
    for row in IntrinsicTable::get().rows() {
        if let Some(export) = row.runtime_export() {
            assert!(
                intrinsic_exports.insert(export),
                "duplicate intrinsic export {export}"
            );
            assert!(names.insert(export), "duplicate export {export}");
        }
    }
    assert_eq!(
        runtime_export("rut_runtime_init").unwrap().sig,
        S_I32_I64_VOID
    );
    assert_eq!(
        runtime_export("rut_runtime_host_future_settle")
            .unwrap()
            .sig,
        S_I32X3_I32
    );
    assert!(runtime_export("rut_runtime_drain").is_none());
    assert_eq!(FLOAT_EXPORTS.len(), 54);
    assert_eq!(VALUES.len(), 50);
    // the one canonical ABI intrinsic catalog pins every row, owner,
    // category and runtime export
    let table = IntrinsicTable::get();
    assert_eq!(table.rows().len(), 55);
    let mut leaves = std::collections::BTreeSet::new();
    let mut categories = [0usize; 3];
    for (id, row) in table.rows().iter().enumerate() {
        assert_eq!(row.owner, "builtin");
        assert!(
            leaves.insert(row.leaf),
            "duplicate intrinsic leaf {}",
            row.leaf
        );
        categories[match row.category {
            IntrinsicCategory::Reflect => 0,
            IntrinsicCategory::Builtin => 1,
            IntrinsicCategory::Launcher => 2,
        }] += 1;
        assert!(table.by_id(id as u32).is_some());
        if let Some(export) = row.runtime_export() {
            assert!(runtime_export(export).is_some());
            assert_eq!(table.by_export(export).map(|r| r.leaf), Some(row.leaf));
        } else {
            assert_eq!(row.leaf, "panic");
        }
    }
    assert_eq!(categories, [30, 18, 7]);
    for (leaf, export) in [
        ("reflect_value_type", "rut_runtime_reflect_value_type"),
        ("reflect_value_length", "rut_runtime_reflect_value_length"),
        ("reflect_type_element", "rut_runtime_reflect_type_element"),
        (
            "reflect_type_value_type",
            "rut_runtime_reflect_type_value_type",
        ),
        ("reflect_option", "rut_runtime_reflect_option"),
        ("length", "rut_runtime_stack_trace_length"),
        ("column", "rut_runtime_stack_trace_column"),
    ] {
        assert_eq!(
            table.row("builtin", leaf).map(|r| r.entry.name),
            Some(export),
            "{leaf}"
        );
        assert_eq!(table.export(leaf), Some(export), "{leaf}");
        assert_eq!(table.by_export(export).map(|r| r.leaf), Some(leaf));
    }
    for old in [
        "reflect_value_ty",
        "reflect_value_len",
        "reflect_type_elem",
        "reflect_type_val_type",
        "reflect_opt",
    ] {
        assert!(table.row("builtin", old).is_none(), "{old}");
    }
    assert_eq!(
        table.row("builtin", "launch").map(|r| r.category),
        Some(IntrinsicCategory::Launcher)
    );
    assert!(table.row("other", "reflect_value_type").is_none());
    assert_eq!(
        table.export("capture"),
        Some("rut_runtime_stack_trace_capture")
    );
    assert_eq!(table.export("launch"), Some("rut_runtime_launch"));
    assert_eq!(table.export("panic"), None);
    assert_eq!(table.export("not_a_builtin"), None);
    assert!(table.is_builtin_row("reflect.rut", "reflect_value_type"));
    assert!(table.is_builtin_row("launcher.rut", "launch"));
    assert!(!table.is_builtin_row("index.rut", "not_a_builtin"));
    // thunk signatures
    assert_eq!(
        OFFER_ADAPTER,
        Sig::new(&[Val::I32, Val::I32], Some(Val::I32))
    );
    assert_eq!(RELEASE, Sig::void(&[Val::I32]));
    assert_eq!(
        POLL_SELECTOR,
        Sig::new(&[Val::I32, Val::I32, Val::I32], Some(Val::I32))
    );
}
