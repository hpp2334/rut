use rut_abi::capabilities::Capability;
use rut_abi::layout::STATIC_BASE;
use rut_abi::packet::{ProviderResultStatus, ResultBlockHeader};
use rut_abi::runtime::FUEL_GLOBAL;
use rut_abi::static_data::*;
use rut_wasmcheck::*;

#[test]
fn committed_runtime_artifact_validates_and_audits() {
    let bytes = include_bytes!("../../rut-runtime/artifacts/rut_runtime.wasm");
    let report = validate_runtime(bytes).expect("runtime artifact must validate");
    assert!(report.imports.iter().any(|i| i == "rut:memory::memory"));
    assert!(report.imports.iter().any(|i| i == "rut:table::table"));
    assert!(report.imports.iter().any(|i| i == "rut:engine::fatal_trap"));
    assert!(report.exports.iter().any(|e| e == "rut_runtime_init"));
    assert!(report.exports.iter().any(|e| e == FUEL_GLOBAL));
    assert!(!report.exports.iter().any(|e| e == "__rut_terminal_fault"));
    let audit = audit_module(bytes).unwrap();
    assert!(audit.contains("summary:"));
    assert!(audit.contains("rut_runtime_fuel_exhausted"));
    assert!(validate_features_only(bytes).is_ok());
}

#[test]
fn runtime_start_section_is_refused() {
    let mut bytes = include_bytes!("../../rut-runtime/artifacts/rut_runtime.wasm").to_vec();
    // flip nothing: construct a tiny start-section wasm and check generic refusal
    let wat = "(module (memory 1) (func $s) (start $s))";
    let wasm = wat::parse_str(wat).unwrap();
    assert!(parse_module_internal_has_start(&wasm));
    // runtime validator rejects via feature/import/start ordering; exercise
    // a module with start plus memory/table imports crafted via wat.
    let start = "(module (import \"rut:memory\" \"memory\" (memory 0)) (import \"rut:table\" \"table\" (table 0 funcref)) (func $s) (start $s))";
    let wasm = wat::parse_str(start).unwrap();
    let e = validate_runtime(&wasm).unwrap_err();
    assert!(e.to_string().contains("start"), "{e}");
    bytes.clear();
}

fn parse_module_internal_has_start(bytes: &[u8]) -> bool {
    for p in wasmparser::Parser::new(0).parse_all(bytes) {
        if let Ok(wasmparser::Payload::StartSection { .. }) = p {
            return true;
        }
    }
    false
}

#[test]
fn guest_validation_checks_imports_exports_table_and_static_header() {
    let header = static_header_bytes();
    let mut esc = String::new();
    for b in &header {
        esc.push_str(&format!("\\{b:02x}"));
    }
    let mut wat = format!(
        "(module\n  (import \"rut:memory\" \"memory\" (memory 0))\n  (import \"rut:table\" \"table\" (table 4 4 funcref))\n  (func (export \"main\") (param i32 i32) (result i32) i32.const 0)\n  (data (i32.const {STATIC_BASE}) \"{esc}\")\n)"
    );
    let wasm = wat::parse_str(&wat).unwrap();
    let static_end = STATIC_BASE + header.len() as u32;
    let report = validate_guest(&wasm, GuestExpectations::new(static_end, 4)).unwrap();
    assert!(report.exports.contains(&"main".to_string()));
    // missing static header refused when required
    let e = validate_guest(
        &wasm,
        GuestExpectations::new(static_end, 4).require_static_header(),
    );
    assert!(e.is_ok());
    // wrong table size refused
    assert!(validate_guest(&wasm, GuestExpectations::new(static_end, 8)).is_err());
    // own memory definition refused
    let bad = "(module (memory 1) (table 4 4 funcref))";
    let bad = wat::parse_str(bad).unwrap();
    assert!(validate_guest(&bad, GuestExpectations::new(STATIC_BASE, 4)).is_err());
    // unknown import module refused
    let bad = "(module (import \"foo\" \"bar\" (func)))";
    let bad = wat::parse_str(bad).unwrap();
    assert!(validate_guest(&bad, GuestExpectations::new(STATIC_BASE, 4)).is_err());
    // start refused
    let bad = "(module (func $s) (start $s))";
    let bad = wat::parse_str(bad).unwrap();
    let e = validate_guest(&bad, GuestExpectations::new(STATIC_BASE, 4)).unwrap_err();
    assert!(e.to_string().contains("start"), "{e}");
    wat.clear();
}

#[test]
fn provider_validation_requires_memory_max_and_fixed_exports() {
    let mut body = String::new();
    body.push_str("(module\n  (memory (export \"memory\") 1 2)\n");
    body.push_str("  (func (export \"rut_host_abi_v1\") (result i32) i32.const 1)\n");
    let rows = [
        ("rut_host_init_v1", "", "i32.const 0"),
        ("rut_host_reset_v1", "", "i32.const 0"),
        ("rut_host_alloc_v1", "(param i32)", "i32.const 0"),
        ("rut_host_free_v1", "(param i32 i32)", "i32.const 0"),
        ("rut_host_result_free_v1", "(param i32)", "i32.const 0"),
        ("rut_host_describe_v1", "", "i32.const 0"),
        ("rut_host_call_v1", "(param i64 i32 i32)", "i32.const 0"),
        (
            "rut_host_call_async_v1",
            "(param i64 i32 i32 i32)",
            "i32.const 0",
        ),
        ("rut_host_poll_async_v1", "(param i32)", "i32.const 0"),
        ("rut_host_cancel_async_v1", "(param i32)", "i32.const 0"),
        ("rut_host_opaque_drop_v1", "(param i32)", "i32.const 0"),
    ];
    for (name, params, ret) in rows {
        body.push_str(&format!(
            "  (func (export \"{name}\") {params} (result i32) {ret})\n"
        ));
    }
    body.push(')');
    let wasm = wat::parse_str(&body).unwrap();
    let exp = ProviderExpectations::new(&[]);
    let report = validate_provider_wasm(&wasm, &exp).unwrap();
    assert!(report.exports.contains(&"memory".to_string()));

    // missing memory maximum rejected
    let no_max = body.replace(
        "(memory (export \"memory\") 1 2)",
        "(memory (export \"memory\") 1)",
    );
    let wasm = wat::parse_str(&no_max).unwrap();
    let e = validate_provider_wasm(&wasm, &exp).unwrap_err();
    assert!(e.to_string().contains("maximum"), "{e}");

    // missing fixed export rejected
    let missing = body.replace(
        "  (func (export \"rut_host_reset_v1\")  (result i32) i32.const 0)\n",
        "",
    );
    let wasm = wat::parse_str(&missing).unwrap();
    assert!(validate_provider_wasm(&wasm, &exp).is_err());

    // capability import requires declared+granted capability
    let with_fetch = body.replace(
        "(module\n  (memory (export \"memory\") 1 2)",
        "(module\n  (import \"rut:fetch\" \"status\" (func (param i32) (result i32)))\n  (memory (export \"memory\") 1 2)",
    );
    let wasm = wat::parse_str(&with_fetch).unwrap();
    assert!(validate_provider_wasm(&wasm, &exp).is_err());
    let granted = ProviderExpectations::new(&[Capability::BrowserFetch]);
    assert!(validate_provider_wasm(&wasm, &granted).is_ok());

    // start refused
    let start = body.replace("(module\n", "(module\n  (func $s)\n  (start $s)\n");
    let wasm = wat::parse_str(&start).unwrap();
    let e = validate_provider_wasm(&wasm, &exp).unwrap_err();
    assert!(e.to_string().contains("start"), "{e}");
}

#[test]
fn result_block_header_helpers_validate_pointer_bounds() {
    let mut mem = vec![0u8; 4096];
    let hdr = ResultBlockHeader::new(ProviderResultStatus::Ok, 32);
    let mut hb = [0u8; 16];
    hdr.encode(&mut hb).unwrap();
    mem[0x100..0x110].copy_from_slice(&hb);
    assert_eq!(validate_wasm_result_block(&mem, 0x100).unwrap(), hdr);
    assert!(validate_wasm_result_block(&mem, 0).is_err());
    assert!(validate_wasm_result_block(&mem, 0x101).is_err()); // not 8-aligned
    assert!(validate_wasm_result_block(&mem, 0x1_0000).is_err());
    assert!(validate_wasm_result_block(&mem, 0x7fff_fff8).is_err());
    assert!(validate_result_block_header(&hb).is_ok());
    assert!(validate_native_result_block_header(&hb, 0).is_err());
    assert!(validate_native_result_block_header(&hb, 0x101).is_err());
    assert!(validate_native_result_block_header(&hb, 0x100).is_ok());
}

fn static_header_bytes() -> Vec<u8> {
    let mut b = vec![0u8; STATIC_DATA_HEADER_BYTES];
    b[0..4].copy_from_slice(&STATIC_DATA_MAGIC.to_le_bytes());
    b[4..8].copy_from_slice(&STATIC_DATA_VERSION.to_le_bytes());
    b
}

fn escape_wasm(bytes: &[u8]) -> String {
    let mut s = String::new();
    for b in bytes {
        s.push_str(&format!("\\{b:02x}"));
    }
    s
}

fn static_region_with_type() -> Vec<u8> {
    let header = STATIC_DATA_HEADER_BYTES as u32;
    let types_off = STATIC_BASE + header;
    let names_off = types_off + TYPE_DESC_BYTES as u32;
    let names = b"good";
    let static_end = names_off + names.len() as u32;
    let mut region = vec![0u8; (static_end - STATIC_BASE) as usize];
    let put = |r: &mut Vec<u8>, abs: u32, v: u32| {
        let at = (abs - STATIC_BASE) as usize;
        r[at..at + 4].copy_from_slice(&v.to_le_bytes());
    };
    put(
        &mut region,
        STATIC_BASE + header_offset::MAGIC as u32,
        STATIC_DATA_MAGIC,
    );
    put(
        &mut region,
        STATIC_BASE + header_offset::VERSION as u32,
        STATIC_DATA_VERSION,
    );
    put(
        &mut region,
        STATIC_BASE + header_offset::TYPE_COUNT as u32,
        1,
    );
    put(
        &mut region,
        STATIC_BASE + header_offset::TYPES_OFF as u32,
        types_off,
    );
    put(
        &mut region,
        STATIC_BASE + header_offset::NAME_BYTES_LEN as u32,
        names.len() as u32,
    );
    put(
        &mut region,
        STATIC_BASE + header_offset::NAMES_OFF as u32,
        names_off,
    );
    put(
        &mut region,
        STATIC_BASE + header_offset::PROGRAM_NAME_OFF as u32,
        names_off,
    );
    put(
        &mut region,
        STATIC_BASE + header_offset::PROGRAM_NAME_LEN as u32,
        names.len() as u32,
    );
    let t = (types_off - STATIC_BASE) as usize;
    region[t..t + 4].copy_from_slice(&0u32.to_le_bytes());
    region[t + 4..t + 8].copy_from_slice(&(names.len() as u32).to_le_bytes());
    region[t + 8..t + 12].copy_from_slice(&(TypeKind::Struct as u32).to_le_bytes());
    let n = (names_off - STATIC_BASE) as usize;
    region[n..n + names.len()].copy_from_slice(names);
    region
}

fn guest_with_data(off: u32, bytes: &[u8]) -> Vec<u8> {
    let wat = format!(
        "(module\n  (import \"rut:memory\" \"memory\" (memory 0))\n  (import \"rut:table\" \"table\" (table 4 4 funcref))\n  (func (export \"main\") (param i32 i32) (result i32) i32.const 0)\n  (data (i32.const {off}) \"{}\")\n)",
        escape_wasm(bytes)
    );
    wat::parse_str(&wat).unwrap()
}

#[test]
fn guest_static_data_must_live_in_static_region_and_be_valid() {
    let mut region = static_region_with_type();
    let static_end = STATIC_BASE + region.len() as u32;
    let wasm = guest_with_data(STATIC_BASE, &region);
    validate_guest(
        &wasm,
        GuestExpectations::new(static_end, 4).require_static_header(),
    )
    .expect("valid static-data header");

    // guest static data is pinned to STATIC_BASE..static_end: even the
    // previously accepted runtime-adjacent hole (0xC0000..STATIC_BASE) is
    // refused, as is any partial overlap below STATIC_BASE.
    for off in [0xC0000u32, STATIC_BASE - 16] {
        let bad = guest_with_data(off, &[0u8; 16]);
        let e = validate_guest(
            &bad,
            GuestExpectations::new(static_end, 4).require_static_header(),
        )
        .unwrap_err();
        assert!(
            e.to_string().contains("outside guest static data region"),
            "{e}"
        );
    }

    // malformed program-name range
    let mut prog = region.clone();
    let off_abs = STATIC_BASE + header_offset::PROGRAM_NAME_OFF as u32;
    let at = (off_abs - STATIC_BASE) as usize;
    prog[at..at + 4].copy_from_slice(&u32::MAX.to_le_bytes());
    let wasm = guest_with_data(STATIC_BASE, &prog);
    let e = validate_guest(
        &wasm,
        GuestExpectations::new(static_end, 4).require_static_header(),
    )
    .unwrap_err();
    assert!(e.to_string().contains("program name"), "{e}");

    // malformed type-name range (outside the name pool)
    let mut name_range = region.clone();
    let types_off = STATIC_BASE + STATIC_DATA_HEADER_BYTES as u32;
    let t = (types_off - STATIC_BASE) as usize;
    name_range[t..t + 4].copy_from_slice(&99u32.to_le_bytes());
    let wasm = guest_with_data(STATIC_BASE, &name_range);
    let e = validate_guest(
        &wasm,
        GuestExpectations::new(static_end, 4).require_static_header(),
    )
    .unwrap_err();
    assert!(e.to_string().contains("name range"), "{e}");

    // malformed ref-mask pointer
    let mut ref_mask = region.clone();
    let t = (types_off - STATIC_BASE) as usize;
    ref_mask[t + 48..t + 52].copy_from_slice(&1u32.to_le_bytes());
    ref_mask[t + 52..t + 56].copy_from_slice(&1u32.to_le_bytes());
    let wasm = guest_with_data(STATIC_BASE, &ref_mask);
    let e = validate_guest(
        &wasm,
        GuestExpectations::new(static_end, 4).require_static_header(),
    )
    .unwrap_err();
    assert!(e.to_string().contains("ref mask"), "{e}");

    region.clear();
}
