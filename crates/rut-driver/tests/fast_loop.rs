//! The fast development loop's tripwire: reset over a retained-module VM
//! (shared disk-backed cache) must not recompile runtime + guest per case.
//! 64 resets + decodes stay comfortably under a fixed generous ceiling.

mod common;

use rut_host::RutStringHandle;
use std::path::Path;
use std::time::{Duration, Instant};

const PKG: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/jsonpkg");

#[test]
fn reset_loop_uses_retained_modules() {
    let limits = common::Limits {
        fuel: Some(400_000_000),
        heap_limit_bytes: Some(256 * 1024 * 1024),
    };
    let mut vm =
        common::fixture_vm(Path::new(PKG), limits, &common::test_module_cache()).expect("vm");

    const ITERATIONS: usize = 64;
    let start = Instant::now();
    for _ in 0..ITERATIONS {
        vm.reset().expect("reset");
        let out: String = vm
            .call::<_, RutStringHandle>("dec_i64", (RutStringHandle::from("42"),))
            .expect("decode")
            .to_string();
        assert_eq!(out, "OK:42");
    }
    let elapsed = start.elapsed();
    assert!(
        elapsed < Duration::from_secs(15),
        "fast-loop tripwire: {elapsed:?} for {ITERATIONS} reset+decode iterations"
    );
}
