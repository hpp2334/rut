//! The host future lane through the `async_fixture` provider: `probe`
//! completes after `key:ms` with `done:<key>`, `boom` fails with
//! `kaboom:<key>`, and `hang` never settles. One host async row answers
//! a `Future<str>`; the await parks the task's stack until the provider
//! resolves.

mod common;
use common as rut_vm;
use std::cell::RefCell;
use std::rc::Rc;

use rut_driver::Pkg;
use rut_vm::interp::Vm;

fn setup(src: &str) -> (Vm, Rc<RefCell<Vec<String>>>) {
    let mut pkgs: Vec<Pkg> = common::zip_pkgs("ink");
    for p in common::fixture_pkgs("async_fixture") {
        pkgs.push(p.clone());
    }
    pkgs.push(
        Pkg::builder("app", src)
            .manifest(rut_driver::Manifest::lib("app", &["async_fixture", "ink"]))
            .build(),
    );
    let program = pkgs
        .iter()
        .cloned()
        .fold(rut_driver::Bundle::builder().root("app"), |b, p| b.pkg(p))
        .build();
    let sink = Rc::new(RefCell::new(Vec::<String>::new()));
    let limits = rut_vm::interp::Limits {
        fuel: Some(4_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
    };
    let vm = common::boot_program(program, limits, Some(sink.clone()));
    (vm, sink)
}

/// Drive the real provider threads until every task retires (or a trap
/// surfaces).
fn drive_until_settled(vm: &mut Vm) -> Result<(), common::TestTrap> {
    for _ in 0..500 {
        vm.run_until_idle(common::Wait::NonBlock)?;
        if vm.pending_tasks() == 0 {
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    panic!(
        "the driving loop stalled: {} task(s) pending",
        vm.pending_tasks()
    );
}

#[test]
fn await_orders_after_completion() {
    let src = r#"
import { create_logger, logger_log } from "ink";
import { launch_future } from "builtin";
import { probe } from "async_fixture";

async function job(log: opaque, u: string) -> nil {
    logger_log(log, 2, f"before:{u}");
    await probe(u);
    logger_log(log, 2, f"after:{u}");
}

offer function main() -> nil {
    let log = create_logger("t");
    launch_future(job(log, "a:10"));
}
"#;
    let (mut vm, sink) = setup(src);
    vm.call::<_, ()>("main", ()).expect("main");
    drive_until_settled(&mut vm).expect("drains");
    assert_eq!(
        *sink.borrow(),
        vec!["before:a:10", "after:a:10"],
        "the await parked until the handler future settled"
    );
}

#[test]
fn a_launched_host_future_settles_without_an_awaiter() {
    let src = r#"
import { launch_future } from "builtin";
import { probe } from "async_fixture";

offer function main() -> nil {
    launch_future(probe("ff:15"));
}
"#;
    let (mut vm, _sink) = setup(src);
    vm.call::<_, ()>("main", ()).expect("main");
    drive_until_settled(&mut vm).expect("drains");
    assert_eq!(vm.pending_tasks(), 0, "the retired frame left the poll set");
}

#[test]
fn await_delivers_the_host_answer() {
    let src = r#"
import { create_logger, logger_log } from "ink";
import { launch_future } from "builtin";
import { probe } from "async_fixture";

async function job(log: opaque, u: string) -> nil {
    let v = await probe(u);
    logger_log(log, 2, f"got:{v}");
}

offer function main() -> nil {
    let log = create_logger("t");
    launch_future(job(log, "k:10"));
}
"#;
    let (mut vm, sink) = setup(src);
    vm.call::<_, ()>("main", ()).expect("main");
    drive_until_settled(&mut vm).expect("drains");
    assert_eq!(
        *sink.borrow(),
        vec!["got:done:k"],
        "the await lifted the completed frame's answer"
    );
}

#[test]
fn await_delivers_through_user_frames_and_type_checks() {
    let src = r#"
import { create_logger, logger_log } from "ink";
import { launch_future } from "builtin";
import { probe } from "async_fixture";

async function inner(log: opaque, u: string) -> string {
    logger_log(log, 2, "inner:start");
    let v = await probe(u);
    logger_log(log, 2, "inner:got");
    return v;
}

async function outer(log: opaque, u: string) -> string {
    logger_log(log, 2, "outer:start");
    let v = await inner(log, u);
    logger_log(log, 2, f"outer:{v}");
    return v;
}

async function job(log: opaque, u: string) -> nil {
    logger_log(log, 2, "job:start");
    let v = await outer(log, u);
    logger_log(log, 2, f"job:{v}");
}

offer function main() -> nil {
    let log = create_logger("t");
    launch_future(job(log, "n:5"));
}
"#;
    let (mut vm, sink) = setup(src);
    vm.call::<_, ()>("main", ()).expect("main");
    drive_until_settled(&mut vm).expect("drains");
    assert_eq!(
        *sink.borrow(),
        vec![
            "job:start",
            "outer:start",
            "inner:start",
            "inner:got",
            "outer:done:n",
            "job:done:n"
        ],
        "the answer crossed the user frame's answer lane, then the outer's"
    );
}

#[test]
fn a_failed_completer_traps_with_its_message() {
    let src = r#"
import { create_logger, logger_log } from "ink";
import { launch_future } from "builtin";
import { boom } from "async_fixture";

async function victim(log: opaque, u: string) -> nil {
    await boom(u);
    logger_log(log, 2, "unreachable");
}

offer function main() -> nil {
    let log = create_logger("t");
    launch_future(victim(log, "x:7"));
}
"#;
    let (mut vm, sink) = setup(src);
    vm.call::<_, ()>("main", ()).expect("main");
    let mut trapped = None;
    for _ in 0..500 {
        if let Err(t) = vm.run_until_idle(common::Wait::NonBlock) {
            trapped = Some(t);
            break;
        }
        if vm.pending_tasks() == 0 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let t = trapped.expect("the failed handler future traps the loop");
    assert!(
        t.message.contains("kaboom:x"),
        "the fail message rides the handler's trap: {}",
        t.message
    );
    assert!(
        !sink.borrow().iter().any(|l| l == "unreachable"),
        "the await never resumes past a failure"
    );
}

#[test]
fn the_host_async_row_is_one_async_demand_answering_the_inner_type() {
    let src = r#"
import { launch_future } from "builtin";
import { probe } from "async_fixture";

async function job(u: string) -> nil {
    await probe(u);
}

offer function main() -> nil {
    launch_future(job("abi:5"));
}
"#;
    let mut pkgs: Vec<Pkg> = common::zip_pkgs("ink");
    for p in common::fixture_pkgs("async_fixture") {
        pkgs.push(p.clone());
    }
    pkgs.push(
        Pkg::builder("app", src)
            .manifest(rut_driver::Manifest::lib("app", &["async_fixture", "ink"]))
            .build(),
    );
    let program = pkgs
        .iter()
        .cloned()
        .fold(rut_driver::Bundle::builder().root("app"), |b, p| b.pkg(p))
        .build();
    let compiled = rut_driver::Session::builder()
        .bundle(program)
        .build()
        .compile()
        .expect("compiles");
    assert!(compiled.diags().is_empty(), "{:?}", compiled.diags());
    let emitted = compiled.emitted().expect("emitted");
    let rows: Vec<_> = emitted
        .host_demands
        .iter()
        .filter(|d| d.package_name == "async_fixture")
        .collect();
    let probe = rows
        .iter()
        .find(|d| d.leaf == "probe")
        .expect("the probe async row");
    assert!(!rows.is_empty(), "async host demand rows: {rows:?}");
    assert!(probe.is_async);
    assert_eq!(
        probe.params,
        vec![rut_host::Shape::elem(rut_abi::shape::TY_STRING)]
    );
    assert_eq!(probe.ret, rut_host::Shape::elem(rut_abi::shape::TY_STRING));
    for suffix in ["__start", "__yield", "__take", "__cancel"] {
        assert!(
            !rows.iter().any(|d| d.leaf == format!("probe{suffix}")),
            "no family row probe{suffix}"
        );
    }
}
