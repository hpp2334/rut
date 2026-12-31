//! Host-constructed `opaque` boxes through the committed `boxes` fixture
//! provider: the provider owns the store payload behind an opaque token,
//! rut holds only the handle, shares it by identity, and `downcast`
//! recovers nothing from a host payload box. Plus the rc-0 record-field
//! release pin on a pure-rut churn program.

mod common;

use rut_host::{HostEngine as _, HostOpaque, ProviderPolicy, RutStringHandle};

const SRC: &str = r#"
import { store_new, store_set, store_get, store_size } from "boxes";

// the wrapper struct (the Logger pattern): one opaque field,
// one host function call per method — the Rust payload never leaks into rut
struct Store {
    public h: opaque;

    function adopt(h: opaque) -> Self { return Self { h: h }; }
    function set(self, k: string, v: int64) -> nil { store_set(self.h, k, v); }
    function get(self, k: string) -> int64 { return store_get(self.h, k); }
}

offer function make() -> opaque { return store_new(); }
offer function put(c: opaque, k: string, v: int64) -> nil { store_set(c, k, v); }
offer function get(c: opaque, k: string) -> int64 { return store_get(c, k); }
offer function size(c: opaque) -> int64 { return store_size(c); }
offer function wrap_put(c: opaque, k: string, v: int64) -> nil {
    let s = Store::adopt(c);
    s.set(k, v);
}
offer function wrap_get(c: opaque, k: string) -> int64 {
    return Store::adopt(c).get(k);
}
offer function erase_laws(c: opaque) -> boolean {
    // on a host payload box: nothing recovers from it — the recovery
    // answers `nil` for every T (opaque included: rut cannot know a
    // host payload's type), never a trap
    let i64_hit = opaque::downcast::<int64>(c) != nil;
    let str_hit = opaque::downcast::<string>(c) != nil;
    let opaque_hit = opaque::downcast::<opaque>(c) != nil;
    return !i64_hit && !str_hit && !opaque_hit;
}
offer function share(c: opaque) -> opaque {
    // a host box IS a handle — returning it shares identity
    return c;
}
"#;

fn boxes_engine() -> rut_wasmtime::Engine {
    let mut program = rut_driver::Bundle::builder();
    program = common::mount_bundle(program, &rut_testkit::fixture_package("boxes"));
    program = program.pkg(
        rut_driver::Pkg::builder("app_boxes", SRC)
            .manifest(rut_driver::Manifest::lib("app_boxes", &["boxes"]))
            .build(),
    );
    let program = program.root("app_boxes").build();
    let compiled = common::compile_clean(program);
    let cache = common::test_module_cache();
    common::build_engine(
        &cache,
        compiled,
        ProviderPolicy::new(),
        1_000_000,
        Some(4 * 1024 * 1024),
    )
}

#[test]
fn host_boxes_hold_provider_state_behind_one_handle() {
    let mut engine = boxes_engine();

    // news from the provider, hold the handle across calls — the data
    // lives provider-side as long as the token is held
    let held: HostOpaque = engine.call_offer("make", ()).expect("make");

    // drive it from rut, both through the wrapper struct and direct
    engine
        .call_offer::<_, ()>(
            "wrap_put",
            (held.clone(), RutStringHandle::from("via-wrapper"), 1i64),
        )
        .expect("wrap_put");
    assert_eq!(
        engine
            .call_offer::<_, i64>(
                "wrap_get",
                (held.clone(), RutStringHandle::from("via-wrapper"))
            )
            .expect("wrap_get"),
        1
    );
    engine
        .call_offer::<_, ()>("put", (held.clone(), RutStringHandle::from("key-3"), 41i64))
        .expect("put");
    engine
        .call_offer::<_, ()>("put", (held.clone(), RutStringHandle::from("key-7"), 7i64))
        .expect("put");
    assert_eq!(
        engine
            .call_offer::<_, i64>("get", (held.clone(), RutStringHandle::from("key-3")))
            .expect("get"),
        41
    );
    assert_eq!(
        engine
            .call_offer::<_, i64>("size", (held.clone(),))
            .expect("size"),
        3
    );
    assert_eq!(
        engine
            .call_offer::<_, i64>("get", (held.clone(), RutStringHandle::from("missing")))
            .expect("missing"),
        0
    );

    // erasure laws on the rut side
    let erased: bool = engine
        .call_offer("erase_laws", (held.clone(),))
        .expect("erase_laws");
    assert!(erased, "erase_laws");

    // returning the handle shares identity: writes through the returned
    // handle are visible through the original, and the handles are `==`
    let shared: HostOpaque = engine.call_offer("share", (held.clone(),)).expect("share");
    engine
        .call_offer::<_, ()>(
            "put",
            (shared.clone(), RutStringHandle::from("via-own"), 9i64),
        )
        .expect("put via shared");
    assert_eq!(
        engine
            .call_offer::<_, i64>("get", (held.clone(), RutStringHandle::from("via-own")))
            .expect("get shared"),
        9
    );
    assert_eq!(shared.handle().unwrap(), held.handle().unwrap());

    // a second box is its own store
    let other: HostOpaque = engine.call_offer("make", ()).expect("make second");
    assert_ne!(other.handle().unwrap(), held.handle().unwrap());
    assert_eq!(
        engine
            .call_offer::<_, i64>("size", (other,))
            .expect("second size"),
        0
    );
    assert_eq!(
        engine
            .call_offer::<_, i64>("size", (held,))
            .expect("first still holds its state"),
        4
    );
}

#[test]
fn record_fields_release_at_rc0() {
    // pure rut, struct instances with `str` / `opaque` / `[str]` fields
    // created and dropped in a loop — the heap returns to baseline rather
    // than leaking each record's fields.
    let src = r#"
struct Node {
    name: string;
    tag: opaque;
    tags: [string];

    function new(name: string) -> Self { return Self { name: name, tag: opaque(0), tags: [] }; }
}

offer function churn(n: int64) -> nil {
    for (let i = 0int64; i < n; i += 1) {
        let node = Node::new(f"n{i}");
        node.tags.push(f"t{i}");
    }
}
"#;
    let program = rut_driver::Bundle::builder()
        .pkg(
            rut_driver::Pkg::builder("churn", src)
                .manifest(rut_driver::Manifest::lib("churn", &[]))
                .build(),
        )
        .root("churn")
        .build();
    let compiled = common::compile_clean(program);
    let cache = common::test_module_cache();
    let mut engine = common::build_engine(
        &cache,
        compiled,
        rut_host::ProviderPolicy::new(),
        100_000_000,
        Some(8 * 1024 * 1024),
    );

    engine
        .call_offer::<_, ()>("churn", (1i64,))
        .expect("warm churn");
    let base = engine.heap_used();
    engine
        .call_offer::<_, ()>("churn", (2000i64,))
        .expect("churn 2000");
    let after = engine.heap_used();
    assert!(
        after <= base + 4096,
        "records must release their fields at rc-0: baseline {base}, after churn(2000): {after}"
    );
}
