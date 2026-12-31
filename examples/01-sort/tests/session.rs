//! The example's gate over the stateless host-facing sort offers.

use rut_host::{HostEngine, Limits, ProviderPolicy, RutStringHandle};
use std::path::Path;

fn load() -> rut_driver::Bundle {
    let base = Path::new(env!("CARGO_MANIFEST_DIR"));
    let fs = rut_native::Disk::new();
    let depot = rut_native::MemDepot::new();
    let root = rut_native::resolve_cwd(base).expect("resolve the module dir");
    let packed = rut_driver::Packer::builder(&fs, &depot)
        .build()
        .pack(&root)
        .expect("pack the module dir");
    rut_driver::Bundle::parse(packed.bytes()).expect("parse the packed program")
}

fn engine() -> rut_wasmtime::Engine {
    let program = load();
    let compiled = rut_driver::Session::builder()
        .bundle(program)
        .build()
        .compile()
        .expect("compile the module dir");
    assert!(compiled.diags().is_empty(), "{}", compiled.render_diags());
    let limits = Limits {
        fuel: 500_000_000,
        cancel_fuel: 1_000_000,
        heap_limit_bytes: Some(64 * 1024 * 1024),
    };
    rut_wasmtime::Engine::builder(compiled.into_engine_input().expect("input"))
        .provider_policy(ProviderPolicy::new())
        .limits(limits)
        .build()
        .unwrap()
}

const ALGOS: [&str; 5] = ["insertion", "bubble", "selection", "quick", "merge"];
const INPUT: &str = "9,-3,5,5,0,42,-7,3";
const WANT: &str = "[-7, -3, 0, 3, 5, 5, 9, 42]";

fn sorted_by(vm: &mut rut_wasmtime::Engine, state: &str, algo: &str) -> String {
    let (sorted, err): (RutStringHandle, RutStringHandle) = vm
        .call_offer(
            "sort",
            (RutStringHandle::from(state), RutStringHandle::from(algo)),
        )
        .unwrap();
    assert!(err.is_empty(), "{algo}: {}", err.as_str());
    assert!(vm
        .call_offer::<_, bool>("is_sorted", (sorted.clone(),))
        .unwrap());
    let rendered: RutStringHandle = vm.call_offer("serialize", (sorted,)).unwrap();
    rendered.to_string()
}

#[test]
fn every_algorithm_sorts_a_known_input() {
    let mut vm = engine();
    for algo in ALGOS {
        assert_eq!(sorted_by(&mut vm, INPUT, algo), WANT, "{algo}");
    }
}

#[test]
fn empty_single_and_reverse_cases() {
    let mut vm = engine();
    for (state, want) in [
        ("", "[]"),
        ("7", "[7]"),
        ("4,4,4,1,1", "[1, 1, 4, 4, 4]"),
        ("1,2,3,4,5", "[1, 2, 3, 4, 5]"),
        ("5,4,3,2,1", "[1, 2, 3, 4, 5]"),
        ("-5,3,-1,0,-9,2", "[-9, -5, -1, 0, 2, 3]"),
    ] {
        for algo in ALGOS {
            assert_eq!(sorted_by(&mut vm, state, algo), want, "{algo} / {state}");
        }
    }
}

#[test]
fn fill_and_random_agreement() {
    let mut vm = engine();
    let state: RutStringHandle = vm.call_offer("fill", (500u32, 7u32)).unwrap();
    assert_eq!(
        vm.call_offer::<_, i32>("len", (state.clone(),)).unwrap(),
        500
    );
    let mut expected: Option<String> = None;
    for algo in ALGOS {
        let got = sorted_by(&mut vm, state.as_str(), algo);
        match &expected {
            None => expected = Some(got),
            Some(want) => assert_eq!(&got, want, "{algo} disagrees"),
        }
    }
}

#[test]
fn get_has_and_unknown_algorithm() {
    let mut vm = engine();
    let state: RutStringHandle = vm.call_offer("fill", (500u32, 1234u32)).unwrap();
    let (sorted, _): (RutStringHandle, RutStringHandle) = vm
        .call_offer("sort", (state, RutStringHandle::from("quick")))
        .unwrap();
    let mut prev = i32::MIN;
    for i in 0..500 {
        assert!(vm
            .call_offer::<_, bool>("has", (sorted.clone(), i))
            .unwrap());
        let x: i32 = vm.call_offer("get", (sorted.clone(), i)).unwrap();
        assert!(x >= prev, "not monotonic at {i}: {x} < {prev}");
        prev = x;
    }
    assert_eq!(
        vm.call_offer::<_, i32>("get", (sorted.clone(), 500i32))
            .unwrap(),
        0
    );
    assert!(!vm.call_offer::<_, bool>("has", (sorted, 500i32)).unwrap());
    let (_, err): (RutStringHandle, RutStringHandle) = vm
        .call_offer(
            "sort",
            (RutStringHandle::from("1"), RutStringHandle::from("bogus")),
        )
        .unwrap();
    assert_eq!(err.as_str(), "unknown algorithm: bogus");
    let err = vm
        .call_offer::<_, RutStringHandle>("sort", (0i64, RutStringHandle::from("quick")))
        .unwrap_err();
    assert!(!err.message.is_empty());
}
