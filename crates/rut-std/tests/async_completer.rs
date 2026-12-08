//! The `completer<?T>` regression: the async mint's `Future<T>` struct
//! row must be looked up with the `?`-spelled element (the compiler's
//! `elem_spelling`), not the raw boot-optional `type_name` (whose rows
//! are named after their ELEMENT — `?str` is the row named `str`).
//!
//! The round-1 `elem_spelling` fix made `Future<?T>` a real compiler
//! instantiation (the struct row is `Future<?str>`); `__completer` still
//! derived `Future<str>` from `type_name` and trapped
//! `Future<str> was not minted` at the mint call. This pins the lane
//! end to end: `completer<?str>()` mints, resolves, and drains.

use std::rc::Rc;

use rut_driver::Mode;
use rut_vm::interp::{HostRegistry, Limits, Vm};

/// Compile `src` against the walked `futures` package, install the
/// async host set, run `main`, and drain the driving loop.
fn run_main(src: &str) -> Result<(), String> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let futures = rut_native::dir_pkgs(&root.join("rut/futures")).expect("walk futures");
    let bundle = futures
        .pkgs()
        .iter()
        .cloned()
        .fold(rut_driver::Bundle::builder(), |b, p| b.pkg(p))
        .pkg(
            rut_driver::Pkg::builder("app", src, Mode::Impl)
                .manifest(rut_driver::Manifest::lib("app", &["futures"]))
                .build(),
        )
        .build();
    let expected = bundle.expected_host_fns();
    let ctx = bundle.host_pkg_ctx();
    let compiled = rut_driver::Session::builder()
        .bundle(bundle)
        .entrypoint("app")
        .build()
        .compile()
        .map_err(|e| e.msg)?;
    if !compiled.graph.diags.is_empty() {
        return Err(format!("{:?}", compiled.graph.diags));
    }
    let prog = compiled.graph.program.expect("linked program");
    let flat = rut_core::link::flatten(prog);
    rut_vm::verify::verify(&flat)?;
    let mut hosts = HostRegistry::new();
    hosts.install_host_pkg(&ctx, rut_std::async_host::pkg());
    hosts.verify_against(&expected);
    let limits = Limits {
        fuel: Some(2_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
        interrupt_every: 1024,
    };
    let mut vm = Vm::builder()
        .program(Rc::new(flat))
        .limits(limits)
        .hosts(hosts)
        .build()
        .map_err(|e| e.msg)?;
    vm.call::<_, ()>("main", ()).map_err(|t| t.msg)?;
    for _ in 0..200 {
        vm.run_ready().map_err(|t| t.msg)?;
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
use builtin::{ Future };
use futures::{ launch_future, completer, Completer };

async fn waiter(f: Future<?str>) -> i32 {
    let v = await f;
    if (v == nil) { return 0; }
    return 1;
}

entry fn main() -> nil {
    let (f, done) = completer<?str>();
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
use builtin::{ Future };
use futures::{ launch_future, completer, Completer };

async fn waiter(f: Future<str>) -> i32 {
    let v = await f;
    if (v == "settled") { return 0; }
    return 1;
}

entry fn main() -> nil {
    let (f, done) = completer<str>();
    launch_future(waiter(f));
    let ok = done.resolve("settled");
}
"#;
    run_main(src).expect("the plain completer lane runs");
}
