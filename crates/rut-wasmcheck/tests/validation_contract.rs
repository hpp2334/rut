use rut_abi::layout::STATIC_BASE;
use rut_abi::provider::{RUT_PROVIDER_API_EXPORT, RUT_PROVIDER_API_EXPORT_VERSIONED};
use rut_abi::sig::{Sig, Val};
use rut_abi::static_data::*;
use rut_wasmcheck::*;

#[test]
fn portable_wasm_features_refuse_threads_and_atomics_and_mirror_flag_env() {
    const EXPECTED_TARGET_FEATURES: &str = "+bulk-memory,+mutable-globals,+sign-ext,+multivalue,-reference-types,-nontrapping-fptoint,-simd128,-relaxed-simd,-tail-call,-extended-const,-atomics,-relaxed-atomics";
    assert_eq!(
        ALLOWED_FEATURES,
        &["mutable-globals", "sign-ext", "bulk-memory", "multi-value"]
    );
    assert!(EXPECTED_TARGET_FEATURES.contains("+bulk-memory"));
    assert!(EXPECTED_TARGET_FEATURES.contains("-reference-types"));
    assert!(FORBIDDEN_FEATURES.contains(&"reference-types"));
    assert!(FORBIDDEN_FEATURES.contains(&"threads"));
    assert!(!ALLOWED_FEATURES.contains(&"threads"));
    assert!(EXPECTED_TARGET_FEATURES.contains("-atomics"));
    assert!(EXPECTED_TARGET_FEATURES.contains("-relaxed-atomics"));
    let flags_path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/wasm-flags.env");
    let flags = std::fs::read_to_string(&flags_path).expect("read scripts/wasm-flags.env");
    let line = flags
        .lines()
        .find(|l| l.starts_with("RUT_WASM_TARGET_FEATURES="))
        .expect("RUT_WASM_TARGET_FEATURES row in scripts/wasm-flags.env");
    let value = line
        .split_once('=')
        .expect("RUT_WASM_TARGET_FEATURES assignment")
        .1
        .trim()
        .trim_matches('"');
    assert_eq!(
        value, EXPECTED_TARGET_FEATURES,
        "scripts/wasm-flags.env must mirror the portable feature allowlist"
    );
}

#[test]
fn provider_export_table_and_api_export_predicate() {
    assert_eq!(PROVIDER_EXPORTS.len(), 12);
    let init: &ProviderExport = provider_export("rut_host_init_v1").unwrap();
    assert_eq!(init.wasm, Sig::new(&[], Some(Val::I32)));
    let call = provider_export("rut_host_call_v1").unwrap();
    assert_eq!(
        call.wasm,
        Sig::new(&[Val::I64, Val::I32, Val::I32], Some(Val::I32))
    );
    assert!(provider_export("nope").is_none());
    assert!(is_rut_provider_api_export(RUT_PROVIDER_API_EXPORT));
    assert!(is_rut_provider_api_export(
        RUT_PROVIDER_API_EXPORT_VERSIONED
    ));
    assert!(!is_rut_provider_api_export("rut:provider/other"));
}

#[test]
fn static_data_header_validation_checks_magic_and_table_bounds() {
    let mut buf = vec![0u8; STATIC_DATA_HEADER_BYTES];
    buf[0..4].copy_from_slice(&STATIC_DATA_MAGIC.to_le_bytes());
    buf[4..8].copy_from_slice(&STATIC_DATA_VERSION.to_le_bytes());
    let end = STATIC_BASE + 0x1000;
    assert_eq!(validate_static_header(&buf, end), Ok(()));
    buf[0] ^= 1;
    assert!(validate_static_header(&buf, end).is_err());
    buf[0] ^= 1;
    // a declared type table outside static_end is refused
    buf[8..12].copy_from_slice(&1u32.to_le_bytes());
    buf[12..16].copy_from_slice(&(end - 4).to_le_bytes());
    assert!(validate_static_header(&buf, end).is_err());
}

#[test]
fn guest_defined_mutable_i32_globals_are_accepted() {
    // The canonical named-function closure is held in a defined mutable i32
    // global initialized to 0. The guest validator accepts the emitted shape
    // with one or more such globals.
    for globals in [
        "",
        "(global (mut i32) (i32.const 0))",
        "(global (mut i32) (i32.const 0)) (global (mut i32) (i32.const 0))",
    ] {
        let wat = format!(
            "(module\n  (import \"rut:memory\" \"memory\" (memory 0))\n  (import \"rut:table\" \"table\" (table 4 4 funcref))\n  {globals}\n  (func (export \"main\") (param i32 i32) (result i32) i32.const 0)\n)"
        );
        let wasm = wat::parse_str(&wat).expect("guest fixture encodes");
        validate_guest(&wasm, GuestExpectations::new(STATIC_BASE, 4))
            .expect("defined mutable i32 globals are part of the guest shape");
    }
}

#[test]
fn static_data_trace_site_validation_reads_full_u32_fn_id() {
    let fn_off = STATIC_BASE + STATIC_DATA_HEADER_BYTES as u32;
    let site_off = fn_off + TRACE_FN_DESC_BYTES as u32;
    let end = site_off + TRACE_SITE_DESC_BYTES as u32;
    let mut buf = vec![0u8; (end - STATIC_BASE) as usize];
    buf[0..4].copy_from_slice(&STATIC_DATA_MAGIC.to_le_bytes());
    buf[4..8].copy_from_slice(&STATIC_DATA_VERSION.to_le_bytes());
    let put = |buf: &mut Vec<u8>, at: usize, v: u32| {
        buf[at..at + 4].copy_from_slice(&v.to_le_bytes());
    };
    put(&mut buf, header_offset::TRACE_FN_COUNT, 1);
    put(&mut buf, header_offset::TRACE_FNS_OFF, fn_off);
    put(&mut buf, header_offset::TRACE_SITE_COUNT, 1);
    put(&mut buf, header_offset::TRACE_SITES_OFF, site_off);
    let site_at = (site_off - STATIC_BASE) as usize;
    // fn_id 0 is valid, and a call_site id above u16::MAX is a full field.
    put(&mut buf, site_at + trace_site_offset::LINE, 7);
    put(&mut buf, site_at + trace_site_offset::COL, 9);
    put(&mut buf, site_at + trace_site_offset::FN_ID, 0);
    put(&mut buf, site_at + trace_site_offset::CALL_SITE, 70_000);
    assert_eq!(validate_static_data(&buf, end), Ok(()));
    // fn_id is read full-width: 0x10000 must not alias 0 via 16-bit masking.
    put(&mut buf, site_at + trace_site_offset::FN_ID, 0x1_0000);
    assert!(validate_static_data(&buf, end).is_err());
    put(&mut buf, site_at + trace_site_offset::FN_ID, 1);
    assert!(validate_static_data(&buf, end).is_err());
}
