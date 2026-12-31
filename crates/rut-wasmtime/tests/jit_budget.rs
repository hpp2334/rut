mod common;

use std::fmt::Write as _;
use std::time::{Duration, Instant};

use common::*;
use rut_abi::shape::{Shape, TY_INT32};
use rut_host::HostEngine;
use rut_wasmtime::Engine;

/// A generated guest with ~200 functions, each carrying many locals and
/// instructions, plus the trivial `main` offer returning 42.
fn jit_budget_guest() -> Vec<u8> {
    let mut wat = String::new();
    wat.push_str(
        r#"(module
  (import "rut:memory" "memory" (memory 0))
  (import "rut:table" "table" (table 2 2 funcref))
  (import "rut:runtime" "rut_runtime_packet_alloc" (func $packet_alloc (param i32) (result i32)))
  (import "rut:runtime" "rut_runtime_fuel_exhausted" (func $fuel_exhausted))
  (import "rut:runtime" "__fuel" (global $fuel (mut i64)))
  (import "rut:runtime" "__fuel_used" (global $fuel_used (mut i64)))
  (export "memory" (memory 0))
  (func (export "main") (param i32 i32) (result i32)
    (local $p i32)
    (local.set $p (call $packet_alloc (i32.const 28)))
    (i32.store (local.get $p) (i32.const 0x5254504b))
    (i32.store (i32.add (local.get $p) (i32.const 4)) (i32.const 1))
    (i32.store (i32.add (local.get $p) (i32.const 8)) (i32.const 0))
    (i32.store (i32.add (local.get $p) (i32.const 12)) (i32.const 4))
    (i32.store (i32.add (local.get $p) (i32.const 16)) (i32.const 0))
    (i32.store (i32.add (local.get $p) (i32.const 20)) (i32.const 0))
    (i32.store (i32.add (local.get $p) (i32.const 24)) (i32.const 42))
    (local.get $p))
  (func (export "rut_poll") (param i32 i32 i32) (result i32) (i32.const 0))
"#,
    );
    const FUNCS: usize = 200;
    const LOCALS: usize = 32;
    for f in 0..FUNCS {
        let _ = writeln!(wat, "  (func $fn{f} (param $x i32) (result i32)");
        for l in 0..LOCALS {
            let _ = writeln!(wat, "    (local $l{l} i32)");
        }
        for l in 0..LOCALS {
            let _ = writeln!(
                wat,
                "    (local.set $l{l} (i32.add (local.get $x) (i32.const {f})))"
            );
        }
        for round in 0..4u32 {
            for l in 0..LOCALS {
                let prev = (l + LOCALS - 1) % LOCALS;
                let _ = writeln!(
                    wat,
                    "    (local.set $l{l} (i32.add (local.get $l{l}) (i32.mul (local.get $l{prev}) (i32.const {}))))",
                    round + 1
                );
            }
        }
        let _ = writeln!(
            wat,
            "    (i32.add (local.get $l0) (local.get $l{})))",
            LOCALS - 1
        );
    }
    wat.push_str(")\n");
    wat::parse_str(&wat).expect("generated WAT parses")
}

#[test]
fn jit_budget_one_shot_parallel_compilation() {
    let input = base_input(
        jit_budget_guest(),
        vec![offer("main", "main", vec![], Shape::elem(TY_INT32))],
        vec![],
        vec![],
    );
    let start = Instant::now();
    let mut engine = Engine::builder(input).build().expect("engine builds");
    let elapsed = start.elapsed();
    let budget = if cfg!(debug_assertions) {
        Duration::from_secs(10)
    } else {
        Duration::from_secs(2)
    };
    assert!(
        elapsed <= budget,
        "one-shot engine build took {elapsed:?}, exceeding profile budget {budget:?}"
    );
    let out: i32 = engine.call_offer("main", ()).expect("call main");
    assert_eq!(out, 42);
    assert_eq!(engine.pending(), 0);
}
