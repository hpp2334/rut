//! The CLI run lane drains buffered output on every termination path:
//! a drive trap, `UnwakeablePending`, and a clean success all deliver the
//! lines written before the outcome through the log callback.

mod common;

use rut_cli::logic::run::{run_offer, RunError};

fn compile(src: &str) -> rut_driver::CompiledRun {
    let mut program = rut_driver::Bundle::builder().pkg(
        rut_driver::Pkg::builder("app", src)
            .manifest(rut_driver::Manifest::lib("app", &["ink"]))
            .build(),
    );
    program = common::mount_bundle(program, &common::ink_bundle());
    program = program.root("app");
    let compiled = rut_driver::Session::builder()
        .bundle(program.build())
        .build()
        .compile()
        .expect("the program composes");
    assert!(
        compiled.diags().is_empty(),
        "unexpected diags:\n{}",
        compiled.render_diags()
    );
    compiled
}

fn run_with_logs(src: &str) -> (Result<(), RunError>, Vec<String>) {
    let compiled = compile(src);
    let mut lines = Vec::new();
    let result = run_offer(compiled, "main", Some(4_000_000), &mut |line| {
        lines.push(line.to_string());
    });
    (result, lines)
}

#[test]
fn a_drive_trap_delivers_the_lines_logged_before_it() {
    let src = r#"
import { launch_future, panic } from "builtin";
import { Logger } from "ink";

async function task() -> nil {
    Logger::new("app").info("async line one");
    panic("late boom");
}

offer function main() -> nil {
    launch_future(task());
}
"#;
    let (result, lines) = run_with_logs(src);
    match result {
        Err(RunError::Trap { trap, report }) => {
            assert_eq!(trap.kind.name(), "Panic");
            assert!(report.contains("late boom"), "{report}");
        }
        other => panic!("want RunError::Trap, got {other:?}"),
    }
    assert_eq!(lines, vec!["async line one"]);
}

#[test]
fn a_call_offer_trap_delivers_the_lines_logged_before_it() {
    let src = r#"
import { panic } from "builtin";
import { Logger } from "ink";

offer function main() -> nil {
    Logger::new("app").info("before call trap");
    panic("early boom");
}
"#;
    let (result, lines) = run_with_logs(src);
    match result {
        Err(RunError::Trap { trap, report }) => {
            assert_eq!(trap.kind.name(), "Panic");
            assert!(report.contains("early boom"), "{report}");
        }
        other => panic!("want RunError::Trap, got {other:?}"),
    }
    assert_eq!(lines, vec!["before call trap"]);
}

#[test]
fn an_unwakeable_pending_drive_delivers_the_async_and_main_lines() {
    let src = r#"
import { Future, launch_future, completer, Completer } from "builtin";
import { Logger } from "ink";

async function waiter(f: Future<string>) -> nil {
    Logger::new("app").info("async before wait");
    let v = await f;
    Logger::new("app").info(v);
}

offer function main() -> nil {
    Logger::new("app").info("main before wait");
    let (f, done) = completer::<string>();
    launch_future(waiter(f));
    let _ = done;
}
"#;
    let (result, lines) = run_with_logs(src);
    match result {
        Err(RunError::Trap { trap, .. }) => {
            assert_eq!(trap.kind.name(), "UnwakeablePending");
        }
        other => panic!("want RunError::UnwakeablePending trap, got {other:?}"),
    }
    assert_eq!(lines, vec!["main before wait", "async before wait"]);
}

#[test]
fn a_clean_drive_delivers_the_async_and_main_lines() {
    // The success path shares the same unconditional drain as the trap and
    // UnwakeablePending paths (the Busy branch breaks into that same drain).
    let src = r#"
import { launch_future } from "builtin";
import { Logger } from "ink";

async function task() -> nil {
    Logger::new("app").info("async success line");
}

offer function main() -> nil {
    Logger::new("app").info("main success line");
    launch_future(task());
}
"#;
    let (result, lines) = run_with_logs(src);
    assert!(result.is_ok(), "clean run: {result:?}");
    assert_eq!(lines, vec!["main success line", "async success line"]);
}
