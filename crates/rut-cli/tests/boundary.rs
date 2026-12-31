//! The typed host boundary: `HostEngine::call_offer` in Rust types —
//! the neutral `HostValue` never leaks into the language and the typed
//! `HostArgs`/`HostRet` conversions cross values checked.

mod common;

use rut_host::{
    HostEngine as _, HostOpaque, HostValue, ProviderPolicy, RutArrayHandle, RutBytesHandle,
    RutMapHandle, RutStringHandle,
};

/// The logger use line the harness appends so the original spans of
/// `src` stay put. Appended only when `src` does not already spell it —
/// the NAME law errors a leaf spelled twice in one file.
fn with_logger_use(src: &str) -> String {
    if src.contains("import { Logger } from \"ink\"") {
        src.to_string()
    } else {
        format!("{src}\nimport {{Logger}} from \"ink\";\n")
    }
}

fn compile(src: &str, module: &str) -> rut_driver::CompiledRun {
    let combined = with_logger_use(src);
    let mut program = rut_driver::Bundle::builder().pkg(
        rut_driver::Pkg::builder(module, &combined)
            .manifest(rut_driver::Manifest::lib(module, &["ink"]))
            .build(),
    );
    program = common::mount_bundle(program, &common::ink_bundle());
    program = program.root(module);
    rut_driver::Session::builder()
        .bundle(program.build())
        .build()
        .compile()
        .unwrap_or_else(|e| panic!("the boundary world did not compose: {e}"))
}

fn offer_engine(src: &str) -> rut_wasmtime::Engine {
    let out = compile(src, "m");
    assert!(
        out.diags().is_empty(),
        "unexpected diags:\n{}",
        out.render_diags()
    );
    let cache = common::test_module_cache();
    common::build_engine(
        &cache,
        out,
        ProviderPolicy::new(),
        1_000_000,
        Some(4 * 1024 * 1024),
    )
}

const SRC: &str = r#"
struct Row { id: int32; }
struct Box { rows: [Row]; }

offer function num() -> int64 { return 42; }
offer function half() -> float64 { return 1.5; }
offer function flag() -> boolean { return true; }
offer function greet() -> string { return "hey"; }
offer function echo_bytes(v: bytes) -> bytes { return v; }
offer function pair(v: int32) -> (int32, boolean) {
    return when (v > 0) { true -> (v, true), else -> (0, false) };
}
offer function triple() -> (int64, float64, string) { let a: int64 = 1; let b: float64 = 2.5; return (a, b, "three"); }
offer function nothing() -> nil { return; }
"#;

#[test]
fn typed_prims_and_tuples() {
    let mut engine = offer_engine(SRC);
    assert_eq!(engine.call_offer::<_, i64>("num", ()).unwrap(), 42);
    assert_eq!(engine.call_offer::<_, f64>("half", ()).unwrap(), 1.5);
    assert!(engine.call_offer::<_, bool>("flag", ()).unwrap());
    assert_eq!(engine.call_offer::<_, ()>("nothing", ()).unwrap(), ());
    assert_eq!(
        engine
            .call_offer::<_, (i32, bool)>("pair", (7i32,))
            .unwrap(),
        (7, true)
    );
    assert_eq!(
        engine
            .call_offer::<_, (i32, bool)>("pair", (-1i32,))
            .unwrap(),
        (0, false)
    );
    let (a, b, c) = engine
        .call_offer::<_, (i64, f64, RutStringHandle)>("triple", ())
        .unwrap();
    assert_eq!((a, b, c.as_str()), (1, 2.5, "three"));
}

#[test]
fn typed_str_and_bytes() {
    let mut engine = offer_engine(SRC);
    let greet: RutStringHandle = engine.call_offer("greet", ()).unwrap();
    assert_eq!(greet.as_str(), "hey");
    // an owned copy — the explicit "I keep this data" shape
    assert_eq!(greet.to_string(), "hey");
    let back = engine
        .call_offer::<_, RutBytesHandle>("echo_bytes", (RutBytesHandle::from(vec![1u8, 2, 250]),))
        .unwrap();
    assert_eq!(back.as_slice(), &[1, 2, 250]);
    assert_eq!(back.to_vec(), vec![1, 2, 250]);
}

const COLL_SRC: &str = r#"
offer function labels(xs: [string]) -> [string] { return xs; }
offer function counts(m: map<string, int32>) -> map<string, int32> { return m; }
"#;

#[test]
fn typed_array_and_map_handles() {
    let mut engine = offer_engine(COLL_SRC);
    let labels: RutArrayHandle<RutStringHandle> = engine
        .call_offer(
            "labels",
            (RutArrayHandle::from_vec(vec![
                RutStringHandle::from("alpha"),
                RutStringHandle::from("beta"),
            ]),),
        )
        .unwrap();
    assert_eq!(labels.len(), 2);
    assert_eq!(labels.get(0).expect("first").as_str(), "alpha");
    assert_eq!(labels.get(1).expect("second").as_str(), "beta");
    assert_eq!(
        labels.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
        vec!["alpha".to_string(), "beta".to_string()]
    );

    let counts = engine
        .call_offer::<_, RutMapHandle<RutStringHandle, i32>>(
            "counts",
            (RutMapHandle::from_entries(vec![
                (RutStringHandle::from("alpha"), 1i32),
                (RutStringHandle::from("beta"), 2i32),
            ]),),
        )
        .unwrap();
    assert_eq!(counts.len(), 2);
    assert_eq!(counts.get(&RutStringHandle::from("alpha")), Some(1));
    assert_eq!(counts.get(&RutStringHandle::from("beta")), Some(2));
    let mut owned: Vec<(String, i32)> = counts
        .to_vec()
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect();
    owned.sort();
    assert_eq!(
        owned,
        vec![("alpha".to_string(), 1), ("beta".to_string(), 2)]
    );
}

#[test]
fn typed_opaque_roundtrip() {
    let src = r#"
import { store_new, store_set, store_get } from "boxes";

offer function make() -> opaque { return store_new(); }
offer function put(c: opaque) -> uint32 {
    let n = store_get(c, "n") + 1;
    store_set(c, "n", n);
    return n as uint32;
}
"#;
    let mut program = rut_driver::Bundle::builder().pkg(
        rut_driver::Pkg::builder("m", src)
            .manifest(rut_driver::Manifest::lib("m", &["boxes"]))
            .build(),
    );
    program = common::mount_bundle(program, &rut_testkit::fixture_package("boxes"));
    let program = program.root("m").build();
    let compiled = common::compile_clean(program);
    let cache = common::test_module_cache();
    let mut engine = common::build_engine(
        &cache,
        compiled,
        ProviderPolicy::new(),
        1_000_000,
        Some(4 * 1024 * 1024),
    );
    let c: HostOpaque = engine.call_offer("make", ()).unwrap();
    let n: u32 = engine.call_offer("put", (c.clone(),)).unwrap();
    assert_eq!(n, 1);
    let n: u32 = engine.call_offer("put", (c,)).unwrap();
    assert_eq!(n, 2); // the same box, mutated through the boundary
}

#[test]
fn typed_wrong_shape_is_a_named_trap() {
    let mut engine = offer_engine(SRC);
    // rut says `str`, the embedder asked for i64 — the typed return read
    // refuses the mismatched shape
    let err = engine.call_offer::<_, i64>("greet", ()).unwrap_err();
    assert!(
        err.message.contains("expected int64 result"),
        "{}",
        err.message
    );
    // arity: zero args for the one-param `pair` is refused at argument
    // encoding with the count message
    let err = engine.call_offer::<_, (i32, bool)>("pair", ()).unwrap_err();
    assert_eq!(
        err.message, "argument count does not match row signature",
        "the arg-count refusal: {}",
        err.message
    );
}

// ---- the offer-err shape: `(?T, err)` crosses under the ORIGINAL offer rule
// — the nullable's element answers it, no err carve-out — and the null
// channel is `Option::None`. ----

const OPT_ERR: &str = r#"
offer function find(b: boolean) -> (?int64, string) {
    if (b) { return (7, ""); }
    return (nil, "not found");
}
offer function give_str(b: boolean) -> (?string, string) {
    if (b) { return ("payload", ""); }
    return (nil, "boom");
}
"#;

#[test]
fn opt_err_pairs_cross_and_decode_nil_flattened() {
    let mut engine = offer_engine(OPT_ERR);
    // the value channel live: (payload, "") — exactly-one-non-nil
    let (v, e): (Option<i64>, RutStringHandle) = engine.call_offer("find", (true,)).unwrap();
    assert_eq!((v, e.as_str()), (Some(7), ""));
    // the err channel live: (nil, why) — the value component is nil and
    // reads back as `None`, rut-nil and host-opt-None indistinguishable
    let (v, e): (Option<i64>, RutStringHandle) = engine.call_offer("find", (false,)).unwrap();
    assert_eq!((v, e.as_str()), (None, "not found"));
    // a ref-repr element (`?str`) boxes and unboxes the same way
    let (s, e): (Option<RutStringHandle>, RutStringHandle) =
        engine.call_offer("give_str", (true,)).unwrap();
    assert_eq!(
        (s.as_ref().map(|x| x.as_str()), e.as_str()),
        (Some("payload"), "")
    );
    let (s, e): (Option<RutStringHandle>, RutStringHandle) =
        engine.call_offer("give_str", (false,)).unwrap();
    assert_eq!((s.as_ref().map(|x| x.as_str()), e.as_str()), (None, "boom"));
}

#[test]
fn the_driver_result_decodes_positionally() {
    let mut engine = offer_engine(OPT_ERR);
    // the whole crossing as one tagged HostValue — the raw shape the
    // envelope-style decoders read
    let v: HostValue = engine.call_offer("find", (false,)).unwrap();
    match v {
        HostValue::Tuple(parts) => {
            assert_eq!(parts.len(), 2);
            assert!(
                matches!(parts[0], HostValue::Option(None) | HostValue::Nil),
                "nil slot: {:?}",
                parts[0]
            );
            assert!(
                matches!(&parts[1], HostValue::String(s) if s.as_str() == "not found"),
                "why slot: {:?}",
                parts[1]
            );
        }
        other => panic!("expected the pair shape, got {other:?}"),
    }
}

#[test]
fn a_non_crossable_nullable_still_rejects() {
    // no carve-out: `?Bag` fails exactly as `Bag` does — the nullable's
    // ELEMENT answers the crossing rule (Bag is a struct: a cell type,
    // never a crossing currency)
    let src = "struct Bag { f: function(int64) -> int64; }\noffer function bad() -> (?Bag, string) { return (nil, \"x\"); }\n";
    let out = compile(src, "m");
    assert!(
        out.diags()
            .iter()
            .any(|d| d.message.contains("Bag") && d.message.contains("cross")),
        "expected the crossing diagnostic, got {:?}",
        out.diags().iter().map(|d| &d.message).collect::<Vec<_>>()
    );
}

// ---- host-box tokens through the typed boundary ----

#[test]
fn typed_host_box_roundtrip() {
    // a provider mints an opaque box, the app hands the token out, the
    // host echoes it back — the token keeps identity and still drives
    // the same provider-side store through the returned handle
    let src = r#"
import { store_new, store_set, store_get } from "boxes";

offer function make() -> opaque { return store_new(); }
offer function ident(o: opaque) -> opaque { return o; }
offer function put(o: opaque, k: string, v: int64) -> nil { store_set(o, k, v); }
offer function get(o: opaque, k: string) -> int64 { return store_get(o, k); }
"#;
    let combined = with_logger_use(src);
    let mut program = rut_driver::Bundle::builder().pkg(
        rut_driver::Pkg::builder("m", &combined)
            .manifest(rut_driver::Manifest::lib("m", &["ink", "boxes"]))
            .build(),
    );
    program = common::mount_bundle(program, &common::ink_bundle());
    program = common::mount_bundle(program, &rut_testkit::fixture_package("boxes"));
    let program = program.root("m").build();
    let compiled = common::compile_clean(program);
    let cache = common::test_module_cache();
    let mut engine = common::build_engine(
        &cache,
        compiled,
        ProviderPolicy::new(),
        1_000_000,
        Some(4 * 1024 * 1024),
    );

    let boxed: HostOpaque = engine.call_offer("make", ()).expect("make host box");
    let back: HostOpaque = engine
        .call_offer("ident", (boxed.clone(),))
        .expect("typed crossing");
    assert_eq!(
        back.handle().unwrap(),
        boxed.handle().unwrap(),
        "the same host box token comes back"
    );
    engine
        .call_offer::<_, ()>("put", (boxed.clone(), RutStringHandle::from("k"), 11i64))
        .expect("put");
    let got: i64 = engine
        .call_offer("get", (back, RutStringHandle::from("k")))
        .expect("read through the returned handle");
    assert_eq!(got, 11, "the returned token sees the same provider box");
}
