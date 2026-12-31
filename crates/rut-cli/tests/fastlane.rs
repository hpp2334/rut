//! The host-param fast lane: the fixture provider's identity rows and
//! borrow/owned/opaque shapes round-trip through the real native engine.
//! Prim round-trips must hold BITS (including the u64 high half,
//! `2^63..2^64-1`), `str`/`bytes` cross intact, and the host-facing typed
//! reads (`HostArgs`/`HostRet`) still reject a mismatched shape with a
//! named trap.

mod common;

use rut_host::{
    HostEngine as _, HostOpaque, ProviderPolicy, RutBytesHandle, RutStringHandle, TrapKind,
};

const SRC: &str = r#"
import { id_i8, id_i64, id_u64, id_f64, id_bool, len_str,
         sum_bytes, keep_str, keep_bytes, make_ref } from "fastlane";

// every offer is one rut body around one host crossing — the fast lane
// is the middle of each round-trip
offer function rt_i8(x: int8) -> int8 { return id_i8(x); }
offer function rt_i64(x: int64) -> int64 { return id_i64(x); }
offer function rt_u64(x: uint64) -> uint64 { return id_u64(x); }
offer function rt_u64_shr(x: uint64) -> uint64 { return id_u64(x >> 63); }
offer function rt_f64(x: float64) -> float64 { return id_f64(x); }
offer function rt_bool(b: boolean) -> boolean { return id_bool(b); }
offer function rt_ref_back(x: int64) -> opaque { return make_ref(); }
offer function rt_str_len(s: string) -> int64 { return len_str(s); }
offer function rt_bytes_sum(b: bytes) -> int64 { return sum_bytes(b); }
offer function rt_str_keep(s: string) -> int64 { return keep_str(s); }
offer function rt_bytes_keep(b: bytes) -> int64 { return keep_bytes(b); }
"#;

/// Compile the app over the committed `fastlane` fixture provider and
/// boot the native engine with the fixture policy.
fn engine() -> rut_wasmtime::Engine {
    let mut program = rut_driver::Bundle::builder();
    program = common::mount_bundle(program, &rut_testkit::fixture_package("fastlane"));
    program = program.pkg(
        rut_driver::Pkg::builder("app", SRC)
            .manifest(rut_driver::Manifest::lib("app", &["fastlane"]))
            .build(),
    );
    let program = program.root("app").build();
    let compiled = common::compile_clean(program);
    let cache = common::test_module_cache();
    common::build_engine(
        &cache,
        compiled,
        ProviderPolicy::new(),
        20_000_000,
        Some(16 * 1024 * 1024),
    )
}

#[test]
fn prim_round_trips_hold_bits_including_the_u64_high_half() {
    let mut engine = engine();
    // the narrow widths at their extremes
    assert_eq!(
        engine.call_offer::<_, i8>("rt_i8", (i8::MIN,)).unwrap(),
        i8::MIN
    );
    assert_eq!(
        engine.call_offer::<_, i8>("rt_i8", (i8::MAX,)).unwrap(),
        i8::MAX
    );
    assert_eq!(
        engine.call_offer::<_, i64>("rt_i64", (i64::MIN,)).unwrap(),
        i64::MIN
    );
    assert_eq!(engine.call_offer::<_, i64>("rt_i64", (-1i64,)).unwrap(), -1);
    // u64: `2^63..2^64-1` cross with the sign bit set in the slot — the
    // raw-bit read must keep every bit (no sign extension anywhere)
    for v in [
        u64::MAX,
        1u64 << 63,
        (1u64 << 63) + 12345,
        0xDEAD_BEEF_CAFE_BABE,
    ] {
        assert_eq!(
            engine.call_offer::<_, u64>("rt_u64", (v,)).unwrap(),
            v,
            "bits lost for {v:#x}"
        );
    }
    // and the bits are USABLE rut-side: the shift sees the high word
    assert_eq!(
        engine
            .call_offer::<_, u64>("rt_u64_shr", (u64::MAX,))
            .unwrap(),
        1
    );
    assert_eq!(
        engine
            .call_offer::<_, u64>("rt_u64_shr", (1u64 << 63,))
            .unwrap(),
        1
    );
    assert_eq!(
        engine
            .call_offer::<_, u64>("rt_u64_shr", (1u64 << 62,))
            .unwrap(),
        0
    );
    // floats/bool
    assert_eq!(
        engine.call_offer::<_, f64>("rt_f64", (1.5e300,)).unwrap(),
        1.5e300
    );
    assert!(engine.call_offer::<_, f64>("rt_f64", (-0.0,)).unwrap() == 0.0);
    assert!(engine.call_offer::<_, bool>("rt_bool", (true,)).unwrap());
    assert!(!engine.call_offer::<_, bool>("rt_bool", (false,)).unwrap());
}

#[test]
fn borrow_params_read_their_cells_zero_copy() {
    let mut engine = engine();
    assert_eq!(
        engine
            .call_offer::<_, i64>("rt_str_len", (RutStringHandle::from("hello"),))
            .unwrap(),
        5
    );
    assert_eq!(
        engine
            .call_offer::<_, i64>("rt_str_len", (RutStringHandle::from(""),))
            .unwrap(),
        0
    );
    // codepoint length — matches rut `string.length`
    assert_eq!(
        engine
            .call_offer::<_, i64>("rt_str_len", (RutStringHandle::from("héllo"),))
            .unwrap(),
        5
    );
    assert_eq!(
        engine
            .call_offer::<_, i64>(
                "rt_bytes_sum",
                (RutBytesHandle::from(vec![1u8, 2, 3, 250]),)
            )
            .unwrap(),
        256
    );
    assert_eq!(
        engine
            .call_offer::<_, i64>("rt_bytes_sum", (RutBytesHandle::from(Vec::<u8>::new()),))
            .unwrap(),
        0
    );
}

#[test]
fn owned_params_arrive_as_copies_the_host_keeps() {
    let mut engine = engine();
    assert_eq!(
        engine
            .call_offer::<_, i64>("rt_str_keep", (RutStringHandle::from("ada"),))
            .unwrap(),
        3
    );
    assert_eq!(
        engine
            .call_offer::<_, i64>("rt_bytes_keep", (RutBytesHandle::from(vec![7u8; 9]),))
            .unwrap(),
        9
    );
}

#[test]
fn embedder_wrong_shape_traps_unchanged() {
    let mut engine = engine();
    // ARG side: an integer where the offer takes a str is a trap naming
    // the shape mismatch
    let err = engine
        .call_offer::<_, i64>("rt_str_len", (7i64,))
        .unwrap_err();
    assert_eq!(err.kind, TrapKind::Invalid, "{}", err.message);
    assert!(err.message.contains("shape"), "{}", err.message);
    // RET side: the host answers opaque, the embedder asked i64 — the
    // typed HostRet read traps naming the expected shape
    let err = engine
        .call_offer::<_, i64>("rt_ref_back", (5i64,))
        .unwrap_err();
    assert_eq!(err.kind, TrapKind::Invalid, "{}", err.message);
    assert!(err.message.contains("int64 result"), "{}", err.message);
    // the right shape still crosses: the box arrives as a live token
    let back: HostOpaque = engine
        .call_offer("rt_ref_back", (5i64,))
        .expect("opaque return");
    assert!(!back.is_nil(), "provider opaque must be non-nil");
    assert!(back.handle().is_ok(), "live handle");
}
