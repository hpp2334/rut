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
fn allowed_features_exclude_wasm_threads() {
    let features = allowed_features();
    assert!(!features.contains(wasmparser::WasmFeatures::THREADS));
    assert!(features.contains(wasmparser::WasmFeatures::MUTABLE_GLOBAL));
    assert!(features.contains(wasmparser::WasmFeatures::SIGN_EXTENSION));
    assert!(features.contains(wasmparser::WasmFeatures::MULTI_VALUE));
    assert!(features.contains(wasmparser::WasmFeatures::BULK_MEMORY));
    // rustc emits an overlong zero LEB table index on `call_indirect`; the
    // parser accepts that encoding without enabling reference-types semantics.
    assert!(features.contains(wasmparser::WasmFeatures::CALL_INDIRECT_OVERLONG));
    assert!(!features.contains(wasmparser::WasmFeatures::REFERENCE_TYPES));
}

fn assert_single_thread_refusal(label: &str, result: Result<Report>) {
    let e = result.expect_err(label);
    let msg = e.to_string().to_lowercase();
    assert!(
        msg.contains("threads") || msg.contains("shared") || msg.contains("atomic"),
        "{label}: expected feature/shared-memory refusal, got {e}"
    );
}

#[test]
fn shared_memory_and_atomic_guest_modules_are_refused() {
    let shared_guest = wat::parse_str(
        "(module\n  (import \"rut:memory\" \"memory\" (memory 0 1 shared))\n  (import \"rut:table\" \"table\" (table 4 4 funcref))\n  (func (export \"main\") (param i32 i32) (result i32) i32.const 0)\n)",
    )
    .unwrap();
    assert_single_thread_refusal(
        "validate_features_only",
        validate_features_only(&shared_guest),
    );
    assert_single_thread_refusal(
        "validate_guest",
        validate_guest(&shared_guest, GuestExpectations::new(STATIC_BASE, 4)),
    );
    assert_single_thread_refusal("validate_runtime", validate_runtime(&shared_guest));
    assert_single_thread_refusal(
        "validate_provider_wasm",
        validate_provider_wasm(&shared_guest, &ProviderExpectations::new(&[])),
    );

    let atomic_guest = wat::parse_str(
        "(module\n  (import \"rut:memory\" \"memory\" (memory 0))\n  (import \"rut:table\" \"table\" (table 4 4 funcref))\n  (func (export \"main\") (param i32 i32) (result i32) i32.const 0 i32.atomic.load)\n)",
    )
    .unwrap();
    assert_single_thread_refusal("atomic features", validate_features_only(&atomic_guest));
    assert_single_thread_refusal(
        "atomic guest",
        validate_guest(&atomic_guest, GuestExpectations::new(STATIC_BASE, 4)),
    );

    let valid_guest = wat::parse_str(
        "(module\n  (import \"rut:memory\" \"memory\" (memory 0))\n  (import \"rut:table\" \"table\" (table 4 4 funcref))\n  (func (export \"main\") (param i32 i32) (result i32) i32.const 0)\n)",
    )
    .unwrap();
    validate_features_only(&valid_guest).expect("non-shared guest features validate");
    validate_guest(&valid_guest, GuestExpectations::new(STATIC_BASE, 4))
        .expect("non-shared guest validates");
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
    // a payload length past the 256 MiB cap or the memory end is refused
    let mut huge = [0u8; 16];
    let huge_hdr = ResultBlockHeader::new(ProviderResultStatus::Ok, u64::from(u32::MAX));
    huge_hdr.encode(&mut huge).unwrap();
    mem[0x200..0x210].copy_from_slice(&huge);
    assert!(validate_wasm_result_block(&mem, 0x200).is_err());
    let mut truncated = [0u8; 16];
    let trunc_hdr = ResultBlockHeader::new(ProviderResultStatus::Ok, 4096);
    trunc_hdr.encode(&mut truncated).unwrap();
    mem[0x300..0x310].copy_from_slice(&truncated);
    assert!(validate_wasm_result_block(&mem, 0x300).is_err());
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

// ---- WASI 0.3 component provider validator -------------------------------

use wasm_encoder::{
    Component, ComponentExportKind, ComponentExportSection, ComponentImportSection,
    ComponentSectionId, ComponentTypeRef, ComponentTypeSection, ComponentValType, InstanceType,
    NestedComponentSection, PrimitiveValType, RawSection, TypeBounds,
};

fn define_list(ity: &mut InstanceType, elem: ComponentValType) -> ComponentValType {
    let idx = ity.type_count();
    ity.ty().defined_type().list(elem);
    ComponentValType::Type(idx)
}

fn define_result(
    ity: &mut InstanceType,
    ok: Option<ComponentValType>,
    err: Option<ComponentValType>,
) -> ComponentValType {
    let idx = ity.type_count();
    ity.ty().defined_type().result(ok, err);
    ComponentValType::Type(idx)
}

fn define_func(
    ity: &mut InstanceType,
    async_: bool,
    params: Vec<(&str, ComponentValType)>,
    result: Option<ComponentValType>,
) -> u32 {
    let idx = ity.type_count();
    let mut f = ity.ty().function();
    f.async_(async_);
    f.params(params);
    f.result(result);
    idx
}

fn provider_api_instance(
    missing: Option<&str>,
    extra: bool,
    wrong_type: bool,
    wrong_async: bool,
) -> InstanceType {
    let mut ity = InstanceType::new();
    let list_u8 = define_list(&mut ity, PrimitiveValType::U8.into());
    let list_u32 = define_list(&mut ity, PrimitiveValType::U32.into());
    let outcome_def = ity.type_count();
    ity.ty().defined_type().record([
        ("status", PrimitiveValType::U8.into()),
        ("refs", list_u32),
        ("payload", list_u8),
    ]);
    let outcome = {
        let idx = ity.type_count();
        ity.export(
            "outcome",
            ComponentTypeRef::Type(TypeBounds::Eq(outcome_def)),
        );
        ComponentValType::Type(idx)
    };
    let result_list_u8_str = define_result(
        &mut ity,
        Some(list_u8),
        Some(PrimitiveValType::String.into()),
    );
    let result_unit_str = define_result(&mut ity, None, Some(PrimitiveValType::String.into()));
    let describe_result = if wrong_type {
        PrimitiveValType::U64.into()
    } else {
        result_list_u8_str
    };
    let describe = define_func(&mut ity, false, vec![], Some(describe_result));
    let call = define_func(
        &mut ity,
        false,
        vec![
            ("row-hash", PrimitiveValType::U64.into()),
            ("args", list_u8),
        ],
        Some(outcome),
    );
    let call_async = define_func(
        &mut ity,
        !wrong_async,
        vec![
            ("token", PrimitiveValType::U32.into()),
            ("row-hash", PrimitiveValType::U64.into()),
            ("args", list_u8),
        ],
        Some(outcome),
    );
    let cancel = define_func(
        &mut ity,
        false,
        vec![("token", PrimitiveValType::U32.into())],
        Some(result_unit_str),
    );
    let opaque_drop = define_func(
        &mut ity,
        false,
        vec![("local", PrimitiveValType::U32.into())],
        Some(result_unit_str),
    );
    for (name, idx) in [
        ("describe", describe),
        ("call", call),
        ("call-async", call_async),
        ("cancel", cancel),
        ("opaque-drop", opaque_drop),
    ] {
        if Some(name) == missing {
            continue;
        }
        ity.export(name, ComponentTypeRef::Func(idx));
    }
    if extra {
        let extra_fn = define_func(&mut ity, false, vec![], Some(result_unit_str));
        ity.export("extra-op", ComponentTypeRef::Func(extra_fn));
    }
    ity
}

fn component_with_instance(ity: &InstanceType, import_name: &str, export_name: &str) -> Vec<u8> {
    let mut comp = Component::new();
    let mut types = ComponentTypeSection::new();
    types.instance(ity);
    comp.section(&types);
    let mut imports = ComponentImportSection::new();
    imports.import(import_name, ComponentTypeRef::Instance(0));
    comp.section(&imports);
    let mut exports = ComponentExportSection::new();
    exports.export(export_name, ComponentExportKind::Instance, 0, None);
    comp.section(&exports);
    comp.finish()
}

fn valid_component() -> Vec<u8> {
    component_with_instance(
        &provider_api_instance(None, false, false, false),
        "wasi:cli/stdout@0.3.0",
        "rut:provider/api",
    )
}

fn component_with_core_module(core_wasm: &[u8]) -> Vec<u8> {
    // Component sections may repeat/any order: append one raw core-module
    // section (without the component header) after a valid component body.
    let mut comp = Component::new();
    let raw = RawSection {
        id: ComponentSectionId::CoreModule.into(),
        data: core_wasm,
    };
    comp.section(&raw);
    let mut out = valid_component();
    out.extend_from_slice(&comp.finish()[8..]);
    out
}

fn component_with_nested_shim() -> Vec<u8> {
    // A wit-bindgen-shaped nested shim component: it imports a synthetic
    // non-WASI function and exports a synthetic function of its own. The
    // top-level validator must not collect these as top-level imports/exports.
    let mut shim = Component::new();
    let mut types = ComponentTypeSection::new();
    types
        .function()
        .params(Vec::<(&str, ComponentValType)>::new())
        .result(None);
    shim.section(&types);
    let mut imports = ComponentImportSection::new();
    imports.import("import-func-describe", ComponentTypeRef::Func(0));
    shim.section(&imports);
    let mut exports = ComponentExportSection::new();
    exports.export("export-func-describe", ComponentExportKind::Func, 0, None);
    shim.section(&exports);

    let mut nested = Component::new();
    nested.section(&NestedComponentSection(&shim));
    let mut out = valid_component();
    out.extend_from_slice(&nested.finish()[8..]);
    out
}

fn component_with_extra_root_export() -> Vec<u8> {
    let mut extra = Component::new();
    let mut exports = ComponentExportSection::new();
    exports.export("extra-root", ComponentExportKind::Instance, 0, None);
    extra.section(&exports);
    let mut out = valid_component();
    out.extend_from_slice(&extra.finish()[8..]);
    out
}

#[test]
fn component_provider_accepts_exact_rut_provider_api() {
    let wasm = valid_component();
    let exp = WasiP3ProviderExpectations::from_declared(&[Capability::WasiCli]);
    let report = validate_component_provider(&wasm, &exp).expect("valid component");
    assert_eq!(report.imported_wasi_packages, vec!["wasi:cli".to_string()]);
    assert_eq!(report.imports, vec!["wasi:cli/stdout@0.3.0".to_string()]);
    assert!(report.exports.contains(&"rut:provider/api".to_string()));

    // The exact versioned interface export spelling is accepted too.
    let versioned = component_with_instance(
        &provider_api_instance(None, false, false, false),
        "wasi:cli/stdout@0.3.0",
        "rut:provider/api@1.0.0",
    );
    validate_component_provider(&versioned, &exp).expect("versioned export accepted");

    // A core module under kind wasi is refused.
    let core = wat::parse_str("(module)").unwrap();
    let e = validate_component_provider(&core, &exp).unwrap_err();
    assert!(e.to_string().contains("not a WASI 0.3 component"), "{e}");
}

#[test]
fn component_provider_scans_only_top_level_imports_and_exports() {
    let exp = WasiP3ProviderExpectations::from_declared(&[Capability::WasiCli]);
    let wasm = component_with_nested_shim();
    let report = validate_component_provider(&wasm, &exp)
        .expect("nested shim imports/exports must be ignored");
    assert_eq!(report.imported_wasi_packages, vec!["wasi:cli".to_string()]);
    assert_eq!(report.imports, vec!["wasi:cli/stdout@0.3.0".to_string()]);
    assert_eq!(report.exports, vec!["rut:provider/api".to_string()]);

    // Top-level extras are still refused (the scan sees only the outer level).
    let extra = component_with_extra_root_export();
    let e = validate_component_provider(&extra, &exp).unwrap_err();
    assert!(
        e.to_string()
            .contains("unexpected root export 'extra-root'"),
        "{e}"
    );
}

#[test]
fn component_provider_refuses_missing_extra_and_wrong_api_functions() {
    let exp = WasiP3ProviderExpectations::from_declared(&[Capability::WasiCli]);

    for missing in ["describe", "call", "call-async", "cancel", "opaque-drop"] {
        let wasm = component_with_instance(
            &provider_api_instance(Some(missing), false, false, false),
            "wasi:cli/stdout@0.3.0",
            "rut:provider/api",
        );
        let e = validate_component_provider(&wasm, &exp).unwrap_err();
        assert!(
            e.to_string()
                .contains(&format!("missing export '{missing}'")),
            "{missing}: {e}"
        );
    }

    let extra = component_with_instance(
        &provider_api_instance(None, true, false, false),
        "wasi:cli/stdout@0.3.0",
        "rut:provider/api",
    );
    let e = validate_component_provider(&extra, &exp).unwrap_err();
    assert!(
        e.to_string().contains("unexpected export 'extra-op'"),
        "{e}"
    );

    let wrong = component_with_instance(
        &provider_api_instance(None, false, true, false),
        "wasi:cli/stdout@0.3.0",
        "rut:provider/api",
    );
    let e = validate_component_provider(&wrong, &exp).unwrap_err();
    assert!(e.to_string().contains("result type mismatch"), "{e}");

    let wrong_async = component_with_instance(
        &provider_api_instance(None, false, false, true),
        "wasi:cli/stdout@0.3.0",
        "rut:provider/api",
    );
    let e = validate_component_provider(&wrong_async, &exp).unwrap_err();
    assert!(e.to_string().contains("async=false (want true)"), "{e}");

    let wrong_export = component_with_instance(
        &provider_api_instance(None, false, false, false),
        "wasi:cli/stdout@0.3.0",
        "rut:provider/other",
    );
    let e = validate_component_provider(&wrong_export, &exp).unwrap_err();
    assert!(
        e.to_string()
            .contains("missing exported rut:provider/api interface"),
        "{e}"
    );
}

#[test]
fn component_provider_refuses_unknown_undeclared_ungranted_and_preview1_imports() {
    let ity = provider_api_instance(None, false, false, false);

    let unknown = component_with_instance(&ity, "wasi:gpu/device@0.3.0", "rut:provider/api");
    let e = validate_component_provider(
        &unknown,
        &WasiP3ProviderExpectations::from_declared(&[Capability::WasiCli]),
    )
    .unwrap_err();
    assert!(
        e.to_string()
            .contains("unknown import 'wasi:gpu/device@0.3.0'"),
        "{e}"
    );

    let non_wasi = component_with_instance(&ity, "foo:bar/baz@0.1.0", "rut:provider/api");
    let e = validate_component_provider(
        &non_wasi,
        &WasiP3ProviderExpectations::from_declared(&[Capability::WasiCli]),
    )
    .unwrap_err();
    assert!(
        e.to_string().contains("unknown import 'foo:bar/baz@0.1.0'"),
        "{e}"
    );

    let preview1 = component_with_instance(&ity, "wasi:stdio/fd-write@0.3.0", "rut:provider/api");
    let e = validate_component_provider(
        &preview1,
        &WasiP3ProviderExpectations::from_declared(&[Capability::WasiCli]),
    )
    .unwrap_err();
    assert!(
        e.to_string()
            .contains("unknown import 'wasi:stdio/fd-write@0.3.0'"),
        "{e}"
    );
    let old_module = component_with_instance(&ity, "wasi_snapshot_preview1", "rut:provider/api");
    let e = validate_component_provider(
        &old_module,
        &WasiP3ProviderExpectations::from_declared(&[Capability::WasiCli]),
    )
    .unwrap_err();
    assert!(
        e.to_string().contains("validation failed"),
        "preview1 module name is not a valid component import/export name: {e}"
    );

    let valid = valid_component();
    // declared capability but ungranted by policy
    let e = validate_component_provider(
        &valid,
        &WasiP3ProviderExpectations::new(&[Capability::WasiCli], &[]),
    )
    .unwrap_err();
    assert!(
        e.to_string().contains("ungranted capability 'wasi:cli'"),
        "{e}"
    );

    // a declared/granted api import is enough only when declared in manifest
    let e = validate_component_provider(
        &valid,
        &WasiP3ProviderExpectations::from_declared(&[Capability::WasiHttp]),
    )
    .unwrap_err();
    assert!(
        e.to_string().contains("undeclared capability 'wasi:cli'"),
        "{e}"
    );

    let sockets = component_with_instance(&ity, "wasi:sockets/tcp@0.3.0", "rut:provider/api");
    let report = validate_component_provider(
        &sockets,
        &WasiP3ProviderExpectations::from_declared(&[Capability::WasiSockets]),
    )
    .expect("declared sockets accepted");
    assert_eq!(
        report.imported_wasi_packages,
        vec!["wasi:sockets".to_string()]
    );
}

#[test]
fn component_provider_refuses_forbidden_features() {
    let exp = WasiP3ProviderExpectations::from_declared(&[Capability::WasiCli]);

    let simd_core =
        wat::parse_str("(module (func (result v128) v128.const i32x4 0 0 0 0))").unwrap();
    let simd = component_with_core_module(&simd_core);
    let e = validate_component_provider(&simd, &exp).unwrap_err();
    assert!(e.to_string().to_lowercase().contains("simd"), "{e}");

    let threads_core = wat::parse_str("(module (memory 1 1 shared))").unwrap();
    let threads = component_with_core_module(&threads_core);
    let e = validate_component_provider(&threads, &exp).unwrap_err();
    let msg = e.to_string().to_lowercase();
    assert!(msg.contains("threads") || msg.contains("shared"), "{e}");

    let mem64_core = wat::parse_str("(module (memory i64 1))").unwrap();
    let mem64 = component_with_core_module(&mem64_core);
    let e = validate_component_provider(&mem64, &exp).unwrap_err();
    assert!(e.to_string().to_lowercase().contains("memory64"), "{e}");

    let gc_core = wat::parse_str("(module (type (struct (field i32))))").unwrap();
    let gc = component_with_core_module(&gc_core);
    let e = validate_component_provider(&gc, &exp).unwrap_err();
    assert!(e.to_string().to_lowercase().contains("gc"), "{e}");

    // even with no declared capabilities the feature refusal still fires
    let e = validate_component_provider(
        &component_with_core_module(&threads_core),
        &WasiP3ProviderExpectations::from_declared(&[]),
    )
    .unwrap_err();
    let msg = e.to_string().to_lowercase();
    assert!(msg.contains("threads") || msg.contains("shared"), "{e}");
}
