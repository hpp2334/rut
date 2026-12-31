//! The `completer::<?T>` regression: the async mint's `Future<T>` struct
//! row must be looked up with the `?`-spelled element (the compiler's
//! `elem_spelling`), not the raw boot-optional `type_name` (whose rows
//! are named after their ELEMENT — `?str` is the row named `str`).
//!
//! The round-1 `elem_spelling` fix made `Future<?T>` a real compiler
//! mint (the engine's own `Future<?str>` cell); the completer row still
//! derived `Future<str>` from `type_name` and trapped
//! `Future<str> was not minted` at the mint call. This pins the lane
//! end to end: `completer::<?str>()` mints, resolves, and drains.

mod common;
use common as rut_vm;
use rut_vm::interp::{Limits, Vm};

/// Compile `src`, run `main`, and drain the driving loop.
fn run_main(src: &str) -> Result<(), String> {
    let bundle = rut_driver::Bundle::builder()
        .root("app")
        .pkg(
            rut_driver::Pkg::builder("app", src)
                .manifest(rut_driver::Manifest::lib("app", &[]))
                .build(),
        )
        .build();
    let compiled = rut_driver::Session::builder()
        .bundle(bundle)
        .build()
        .compile()
        .map_err(|e| e.message)?;
    if !common::GraphOutput::from_compiled(compiled.clone())
        .diags
        .is_empty()
    {
        return Err(format!(
            "{:?}",
            common::GraphOutput::from_compiled(compiled.clone()).diags
        ));
    }
    let limits = Limits {
        fuel: Some(2_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
    };
    let mut vm = Vm::new_from_compiled(compiled)
        .map_err(|e| e.message)?
        .limits(limits)
        .build()
        .map_err(|e| e.message)?;
    vm.call::<_, ()>("main", ()).map_err(|t| t.message)?;
    for _ in 0..200 {
        vm.run_ready().map_err(|t| t.message)?;
        match vm.next_deadline() {
            Some(d) => vm.set_now(d),
            None if vm.pending_tasks() == 0 => return Ok(()),
            None => {}
        }
    }
    Err("the driving loop stalled".into())
}

/// The review repro: `Future<?str>` is the struct row `Future<?str>`, so
/// the mint must not look up `Future<str>`.
#[test]
fn a_partial_completer_mints_and_resolves() {
    let src = r#"
import { Future, launch_future, completer, Completer } from "builtin";

async function waiter(f: Future<?string>) -> int32 {
    let v = await f;
    if (v == nil) { return 0; }
    return 1;
}

offer function main() -> nil {
    let (f, done) = completer::<?string>();
    launch_future(waiter(f));
    let ok = done.resolve(nil);
}
"#;
    run_main(src).expect("the optional completer lane runs");
}

/// The plain element lane stays green beside it.
#[test]
fn a_str_completer_still_mints_and_resolves() {
    let src = r#"
import { Future, launch_future, completer, Completer } from "builtin";

async function waiter(f: Future<string>) -> int32 {
    let v = await f;
    if (v == "settled") { return 0; }
    return 1;
}

offer function main() -> nil {
    let (f, done) = completer::<string>();
    launch_future(waiter(f));
    let ok = done.resolve("settled");
}
"#;
    run_main(src).expect("the plain completer lane runs");
}
