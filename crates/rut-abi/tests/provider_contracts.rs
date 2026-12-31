use rut_abi::provider::*;
use rut_abi::shape::*;

#[test]
fn provider_binding_and_row_hash_contract() {
    let params = [
        Shape::elem(TY_UINT32), // leading generic type-id leaf
        Shape::elem(TY_INT32),
    ];
    let spec = RowSpec {
        package_name: "myhost",
        module_path: "net/tls/index.rut",
        leaf: "pick",
        type_params: 1,
        params: &params,
        ret: Shape::elem(TY_INT32),
        is_async: false,
    };
    let h1 = spec.row_hash();
    let h2 = row_hash(&spec);
    assert_eq!(h1, h2);
    assert_ne!(h1, 0);
    let other_module = RowSpec {
        module_path: "index.rut",
        ..spec
    };
    assert_ne!(h1, other_module.row_hash());
    let other_async = RowSpec {
        is_async: true,
        ..spec
    };
    assert_ne!(h1, other_async.row_hash());

    let id = host_binding_id(0x1234_5678_9abc_def0, h1);
    let mut field = [0u8; 9];
    let text = write_binding_field(id, &mut field);
    assert!(text.starts_with('h'));
    assert_eq!(text.len(), 9);
    assert!(is_binding_field(text));
    assert_eq!(parse_binding_field(text), Some(id));
    assert!(!is_binding_field("h0001A2B3"));
    assert!(!is_binding_field("h0001a2b"));
    // descriptor row framing
    let mut dbuf = [0u8; 256];
    let n = encode_descriptor_row(h1, 1, &params, Shape::elem(TY_INT32), false, &mut dbuf).unwrap();
    assert_eq!(&dbuf[0..8], &h1.to_le_bytes());
    assert_eq!(&dbuf[8..12], &1u32.to_le_bytes());
    assert_eq!(n, 8 + 4 + 4 + 10 + 4 + 5 + 1);
    let mut hbuf = [0u8; 64];
    let hn = encode_descriptor_header("myhost", 1, &mut hbuf).unwrap();
    assert_eq!(&hbuf[0..4], &1u32.to_le_bytes());
    assert_eq!(&hbuf[8..14], b"myhost");
    assert_eq!(hn, 8 + 6 + 4);
    let row = DescriptorRow {
        row_hash: h1,
        type_params: 1,
        params: &params,
        ret: Shape::elem(TY_INT32),
        is_async: false,
    };
    let mut full = [0u8; 512];
    let fn_len = encode_descriptor("myhost", &[row], &mut full).unwrap();
    assert_eq!(fn_len, hn + n);
    assert_eq!(&full[0..hn], &hbuf[..hn]);
    assert_eq!(&full[hn..fn_len], &dbuf[..n]);

    assert_eq!(WASI_TARGET, "wasm32-wasip3");
    assert_eq!(WEB_WASM_TARGET, "wasm32-unknown-unknown");
    assert_eq!(ProviderKind::from_name("native"), None);
    assert_eq!(ProviderKind::from_name("wasi"), Some(ProviderKind::Wasi));
    assert_eq!(
        ProviderKind::from_name("web-wasm"),
        Some(ProviderKind::WebWasm)
    );
    assert_eq!(ProviderKind::from_name("rust"), Some(ProviderKind::Rust));
    assert!(ProviderKind::Wasi.accepts_target("wasm32-wasip3"));
    assert!(!ProviderKind::Wasi.accepts_target("wasm32-wasip1"));
    assert!(!ProviderKind::Wasi.accepts_target("wasm32-unknown-unknown"));
    assert_eq!(
        ProviderKind::Wasi.artifact_channel(),
        "host/wasi/wasm32-wasip3"
    );
    assert_eq!(ProviderKind::WebWasm.artifact_channel(), "host/web-wasm");
    assert!(ProviderKind::WebWasm.accepts_target("wasm32-unknown-unknown"));
    assert!(!ProviderKind::WebWasm.accepts_target("wasm32-wasip3"));
    // the rust host kind: closed name set, no target, no artifact
    assert_eq!(ProviderKind::Rust.name(), "rust");
    assert_eq!(ProviderKind::from_name("rust"), Some(ProviderKind::Rust));
    assert!(!ProviderKind::Rust.accepts_target("wasm32-wasip3"));
    assert!(!ProviderKind::Rust.accepts_target("x86_64-unknown-linux-gnu"));
    assert!(!ProviderKind::Rust.accepts_target(""));
    assert_eq!(ProviderKind::from_name("rs"), None);
    assert_eq!(ProviderKind::from_name("in-process"), None);
    assert_eq!(ProviderKind::from_name("host"), None);
    for kind in [
        ProviderKind::Wasi,
        ProviderKind::WebWasm,
        ProviderKind::Rust,
    ] {
        assert_eq!(ProviderKind::from_name(kind.name()), Some(kind));
    }
    assert_eq!(RUST_PROVIDER_ROW_KEYS, &["kind", "abi"]);
    assert_eq!(RUST_PROVIDER_ABI, 1);
}

#[test]
fn provider_wit_contract_constants() {
    assert_eq!(RUT_PROVIDER_WIT_PACKAGE, "rut:provider@1.0.0");
    assert!(RUT_PROVIDER_WIT.contains("package rut:provider@1.0.0;"));
    assert!(RUT_PROVIDER_WIT.contains("interface api {"));
    assert!(RUT_PROVIDER_WIT.contains("record outcome {"));
    assert!(RUT_PROVIDER_WIT.contains("status: u8,"));
    assert!(RUT_PROVIDER_WIT.contains("refs: list<u32>,"));
    assert!(RUT_PROVIDER_WIT.contains("payload: list<u8>,"));
    assert!(RUT_PROVIDER_WIT.contains("describe: func() -> result<list<u8>, string>;"));
    assert!(RUT_PROVIDER_WIT.contains("call: func(row-hash: u64, args: list<u8>) -> outcome;"));
    assert!(RUT_PROVIDER_WIT
        .contains("call-async: async func(token: u32, row-hash: u64, args: list<u8>) -> outcome;"));
    assert!(RUT_PROVIDER_WIT.contains("cancel: func(token: u32) -> result<_, string>;"));
    assert!(RUT_PROVIDER_WIT.contains("opaque-drop: func(local: u32) -> result<_, string>;"));
    assert!(!RUT_PROVIDER_WIT.contains("result<()"));
}
