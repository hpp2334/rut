//! The typed async surface on `builtin` itself: a program with no package
//! deps and no host offers imports `Future`, `launch_future`, `sleep`, and
//! `completer`/`Completer` straight from `builtin` and runs.

mod common;
use common as rut_vm;
use rut_host::RutStringHandle;
use rut_vm::interp::{Vm, Wait};

const PROBE_BODY: &str = r#"
async function worker(f: Future<uint32>, ms: uint32) -> nil {
    await sleep(ms);
    let v = await f;
    if (v != 41) {
        panic(f"expected 41 got {v}");
    }
}

offer function main() -> string {
    let (f, c) = completer::<uint32>();
    let done: Completer<uint32> = c;
    let first = done.resolve(41);
    let second = done.resolve(7);
    launch_future(worker(f, 10));
    return f"resolve {first} then {second}";
}
"#;

fn builtin_probe() -> String {
    format!(
        "import {{ Future, launch_future, sleep, completer, Completer, panic }} from \"builtin\";\n{PROBE_BODY}"
    )
}

/// Compile and run one probe; `(main answer, final clock)`.
fn run(src: &str) -> (String, u64) {
    let builder = rut_driver::BundleBuilder::module("app", src)
        .manifest(rut_driver::Manifest::lib("app", &[]));
    let compiled = rut_driver::Session::builder()
        .bundle(builder.build())
        .build()
        .compile()
        .expect("compose");
    assert!(
        common::GraphOutput::from_compiled(compiled.clone())
            .diags
            .is_empty(),
        "diags: {:?}",
        common::GraphOutput::from_compiled(compiled.clone()).diags
    );
    let mut vm = Vm::new_from_compiled(compiled)
        .expect("compiled parts")
        .build()
        .expect("vm");
    let answer: String = vm
        .call::<_, RutStringHandle>("main", ())
        .expect("main")
        .to_string();
    for _ in 0..100 {
        vm.run_until_idle(Wait::NonBlock).expect("drive tasks");
        if vm.pending_tasks() == 0 {
            return (answer, vm.now_ms());
        }
        if let Some(d) = vm.next_deadline() {
            vm.set_now(d);
        }
    }
    panic!("tasks did not drain: {} pending", vm.pending_tasks());
}

#[test]
fn builtin_async_surface_runs_without_deps_or_hosts() {
    let builtin = run(&builtin_probe());
    assert_eq!(builtin.0, "resolve true then false");
    assert_eq!(builtin.1, 10, "the launched worker awaited sleep(10)");
}
