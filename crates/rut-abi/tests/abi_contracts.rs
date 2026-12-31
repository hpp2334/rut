use rut_abi::capabilities::*;
use rut_abi::features::*;
use rut_abi::hash::*;
use rut_abi::layout::*;
use rut_abi::packet::*;
use rut_abi::provider::*;
use rut_abi::runtime::values::{nat_lowering, FLOAT_EXPORTS, NAT_LOWERING, VALUES};
use rut_abi::runtime::*;
use rut_abi::shape::*;
use rut_abi::static_data::*;
use rut_abi::thunks::*;
use rut_abi::{Sig, Val};

#[test]
fn booleans_and_leaf_ids_match_boot_rows() {
    assert_eq!(BOOT_LEN, 30);
    assert_eq!(LEAF_TABLE.len(), 30);
    for (i, leaf) in LEAF_TABLE.iter().enumerate() {
        assert_eq!(leaf.id().as_bits(), i as u32);
        assert_eq!(LeafId::from_id(TypeId::from_bits(i as u32)), Some(*leaf));
    }
    assert_eq!(TY_NIL.as_bits(), 0);
    assert_eq!(TY_UINT8.as_bits(), 1);
    assert_eq!(TY_UINT16.as_bits(), 2);
    assert_eq!(TY_UINT32.as_bits(), 3);
    assert_eq!(TY_UINT64.as_bits(), 4);
    assert_eq!(TY_INT8.as_bits(), 5);
    assert_eq!(TY_INT16.as_bits(), 6);
    assert_eq!(TY_INT32.as_bits(), 7);
    assert_eq!(TY_INT64.as_bits(), 8);
    assert_eq!(TY_FLOAT32.as_bits(), 9);
    assert_eq!(TY_FLOAT64.as_bits(), 10);
    assert_eq!(TY_BOOLEAN.as_bits(), 11);
    assert_eq!(TY_STRING.as_bits(), 12);
    assert_eq!(TY_OPAQUE.as_bits(), 13);
    assert_eq!(TY_BYTES.as_bits(), 14);
    assert_eq!(TY_OPT_STRING.as_bits(), 15);
    assert_eq!(TY_OPT_BYTES.as_bits(), 16);
    assert_eq!(TY_OPT_OPAQUE.as_bits(), 17);
    assert_eq!(TY_ERR.as_bits(), 18);
    assert_eq!(TY_OPT_UINT8.as_bits(), 19);
    assert_eq!(TY_OPT_UINT16.as_bits(), 20);
    assert_eq!(TY_OPT_UINT32.as_bits(), 21);
    assert_eq!(TY_OPT_UINT64.as_bits(), 22);
    assert_eq!(TY_OPT_INT8.as_bits(), 23);
    assert_eq!(TY_OPT_INT16.as_bits(), 24);
    assert_eq!(TY_OPT_INT32.as_bits(), 25);
    assert_eq!(TY_OPT_INT64.as_bits(), 26);
    assert_eq!(TY_OPT_FLOAT32.as_bits(), 27);
    assert_eq!(TY_OPT_FLOAT64.as_bits(), 28);
    assert_eq!(TY_OPT_BOOLEAN.as_bits(), 29);
    assert_eq!(LeafId::String.id(), TY_STRING);
    assert_eq!(LeafId::Boolean.id(), TY_BOOLEAN);
    assert_eq!(LeafId::Int8.id(), TY_INT8);
    assert_eq!(LeafId::Uint64.id(), TY_UINT64);
    assert_eq!(LeafId::Float64.id(), TY_FLOAT64);
    assert_eq!(LeafId::OptString.id(), TY_OPT_STRING);
    assert_eq!(LeafId::OptBoolean.id(), TY_OPT_BOOLEAN);
    assert_eq!(LeafId::OptFloat64.id(), TY_OPT_FLOAT64);
    assert_eq!(opt_row(TY_INT32), Some(TY_OPT_INT32));
    assert_eq!(opt_row(TY_OPAQUE), Some(TY_OPT_OPAQUE));
    assert_eq!(opt_row(TY_NIL), None);
    assert_eq!(CROSSING_ELEMS.len(), 14);
    assert_eq!(OPT_ROWS.len(), 14);
    assert!(LeafId::Int32.is_crossing());
    assert!(!LeafId::OptInt32.is_crossing());
}

#[test]
fn shape_constructors_wire_and_roundtrip() {
    let s = Shape::tuple(&[Shape::elem(TY_INT32), Shape::opt(Shape::elem(TY_INT64))]);
    assert_eq!(
        s.nodes(),
        &[
            Node::Tuple(2),
            Node::Elem(TY_INT32),
            Node::Opt,
            Node::Elem(TY_INT64)
        ]
    );
    assert_eq!(s.len(), 4);
    let (buf, n) = s.to_bytes();
    assert_eq!(Shape::from_bytes(&buf[..n]), Some(s));
    assert_eq!(Shape::elem(TY_STRING).nodes(), &[Node::Elem(TY_STRING)]);
    let f = Shape::future(Shape::elem(TY_BOOLEAN));
    assert!(f.is_future());
    assert_eq!(f.nodes()[0], Node::Future);
    // Opt is one level deep / no ?nil (const-eval panics are covered by
    // compile-time rules; valid shapes stay constructible).
    let inner = Shape::opt(Shape::elem(TY_INT32));
    assert_eq!(inner.nodes().len(), 2);
}

#[test]
fn shape_array_and_map_constructors_wire_and_roundtrip() {
    let arr = Shape::array(Shape::elem(TY_STRING));
    assert_eq!(arr.nodes(), &[Node::Array, Node::Elem(TY_STRING)]);
    assert_eq!(arr.len(), 2);
    let (buf, n) = arr.to_bytes();
    assert_eq!(&buf[..n], &[4, 0, 12, 0, 0, 0]);
    assert_eq!(Shape::from_bytes(&buf[..n]), Some(arr));

    let map = Shape::map(Shape::elem(TY_STRING), Shape::elem(TY_INT32));
    assert_eq!(
        map.nodes(),
        &[Node::Map, Node::Elem(TY_STRING), Node::Elem(TY_INT32)]
    );
    assert_eq!(map.len(), 3);
    let (buf, n) = map.to_bytes();
    assert_eq!(&buf[..n], &[5, 0, 12, 0, 0, 0, 0, 7, 0, 0, 0]);
    assert_eq!(Shape::from_bytes(&buf[..n]), Some(map));

    let nested = Shape::tuple(&[
        Shape::array(Shape::map(Shape::elem(TY_STRING), Shape::elem(TY_INT32))),
        Shape::opt(Shape::array(Shape::elem(TY_BYTES))),
        Shape::map(Shape::elem(TY_UINT8), Shape::array(Shape::elem(TY_STRING))),
    ]);
    assert_eq!(nested.len(), 1 + 4 + 3 + 4);
    let (buf, n) = nested.to_bytes();
    assert_eq!(Shape::from_bytes(&buf[..n]), Some(nested));

    // Every admitted map-key leaf (integer primitives, boolean, string,
    // bytes) is accepted.
    for key in [
        TY_UINT8, TY_UINT16, TY_UINT32, TY_UINT64, TY_INT8, TY_INT16, TY_INT32, TY_INT64,
        TY_BOOLEAN, TY_STRING, TY_BYTES,
    ] {
        let m = Shape::map(Shape::elem(key), Shape::elem(TY_STRING));
        assert_eq!(m.nodes()[0], Node::Map);
        assert_eq!(m.nodes()[1], Node::Elem(key));
        let (buf, n) = m.to_bytes();
        assert_eq!(Shape::from_bytes(&buf[..n]), Some(m));
    }

    // Opt over array/map stays one level deep and roundtrips.
    let opt_arr = Shape::opt(Shape::array(Shape::elem(TY_STRING)));
    assert_eq!(opt_arr.nodes()[0], Node::Opt);
    let (buf, n) = opt_arr.to_bytes();
    assert_eq!(Shape::from_bytes(&buf[..n]), Some(opt_arr));
    let opt_map = Shape::opt(Shape::map(Shape::elem(TY_STRING), Shape::elem(TY_INT32)));
    assert_eq!(opt_map.nodes()[0], Node::Opt);
    let (buf, n) = opt_map.to_bytes();
    assert_eq!(Shape::from_bytes(&buf[..n]), Some(opt_map));

    // Unknown node tags are refused by the wire decoder.
    assert_eq!(Shape::from_bytes(&[6]), None);
    assert_eq!(Shape::from_bytes(&[4, 6]), None);

    // Shape cap: 16 nodes fit, 17 panic.
    let mut fits = Shape::elem(TY_INT32);
    for _ in 0..15 {
        fits = Shape::array(fits);
    }
    assert_eq!(fits.len(), 16);
    let (buf, n) = fits.to_bytes();
    assert_eq!(Shape::from_bytes(&buf[..n]), Some(fits));
    let overflow = std::panic::catch_unwind(|| Shape::array(fits));
    assert!(overflow.is_err());
    let mut value = Shape::elem(TY_INT32);
    for _ in 0..13 {
        value = Shape::array(value);
    }
    let map_fits = Shape::map(Shape::elem(TY_STRING), value);
    assert_eq!(map_fits.len(), 16);
    let overflow = std::panic::catch_unwind(|| Shape::map(Shape::elem(TY_STRING), fits));
    assert!(overflow.is_err());
}

#[test]
fn trap_kinds_have_exact_discriminants() {
    let expected = [
        (0, TrapKind::OutOfFuel, "OutOfFuel"),
        (1, TrapKind::OutOfMemory, "OutOfMemory"),
        (2, TrapKind::Interrupted, "Interrupted"),
        (3, TrapKind::Overflow, "Overflow"),
        (4, TrapKind::DivByZero, "DivByZero"),
        (5, TrapKind::IndexOutOfBounds, "IndexOutOfBounds"),
        (6, TrapKind::Panic, "Panic"),
        (7, TrapKind::BadUnbox, "BadUnbox"),
        (8, TrapKind::Invalid, "Invalid"),
        (9, TrapKind::NilDeref, "NilDeref"),
        (10, TrapKind::UnwakeablePending, "UnwakeablePending"),
        (11, TrapKind::Busy, "Busy"),
        (12, TrapKind::Cancelled, "Cancelled"),
        (13, TrapKind::InvalidPacket, "InvalidPacket"),
        (14, TrapKind::ProviderProtocol, "ProviderProtocol"),
        (15, TrapKind::ProviderResetRequired, "ProviderResetRequired"),
        (16, TrapKind::ShadowStackOverflow, "ShadowStackOverflow"),
        (17, TrapKind::EmptyRace, "EmptyRace"),
    ];
    for (raw, kind, name) in expected {
        assert_eq!(kind.as_u32(), raw);
        assert_eq!(TrapKind::from_u32(raw), kind);
        assert_eq!(kind.name(), name);
    }
    assert_eq!(TrapKind::from_u32(999), TrapKind::Invalid);
}

#[test]
fn trap_packet_layout_and_bounds() {
    assert_eq!(TRAP_PACKET_HEADER_BYTES, 48);
    assert_eq!(MAX_TRAP_MESSAGE_BYTES, 16384);
    assert_eq!(MAX_TRAP_FRAMES, 64);
    assert_eq!(MAX_TRAP_MODULE_BYTES, 512);
    assert_eq!(MAX_TRAP_MODULES, 65);
    assert_eq!(MAX_ENCODED_TRAP_PACKET_BYTES, 51000);
    const { assert!(MAX_ENCODED_TRAP_PACKET_BYTES < MAX_TRAP_PACKET_BYTES) };

    let mut out = vec![0u8; MAX_ENCODED_TRAP_PACKET_BYTES];
    let msg = "héllo";
    let site = Some(TrapSiteRef {
        module: b"app",
        span_start: 10,
        span_end: 20,
        line: 3,
        column: 5,
    });
    let frames: Vec<TrapFrameRef<'_>> = (0..80)
        .map(|i| TrapFrameRef {
            module: b"app",
            line: i,
            column: i + 1,
        })
        .collect();
    let (n, trunc) = encode_trap_packet(
        TrapKind::Invalid as u32,
        site,
        msg.as_bytes(),
        &frames,
        false,
        &mut out,
    )
    .unwrap();
    assert!(trunc);
    assert_eq!(n, 48 + 8 + 3 + msg.len() + 64 * 12);
    let decoded = TrapPacket::decode(&out[..n]).unwrap();
    assert_eq!(decoded.kind(), TrapKind::Invalid);
    assert!(decoded.truncated());
    let decoded_site = decoded.site().unwrap();
    assert_eq!(decoded_site.module, b"app");
    assert_eq!(decoded_site.span_start, 10);
    assert_eq!(decoded_site.span_end, 20);
    assert_eq!(decoded_site.line, 3);
    assert_eq!(decoded_site.column, 5);
    assert_eq!(decoded.message(), msg.as_bytes());
    assert_eq!(decoded.frame_count(), 64);
    let f0 = decoded.frame(0).unwrap();
    assert_eq!((f0.module, f0.line, f0.column), (&b"app"[..], 0, 1));

    // Long UTF-8 message truncates on a codepoint boundary.
    let long = "😀".repeat(5000);
    let (n, trunc) = encode_trap_packet(
        TrapKind::Panic as u32,
        None,
        long.as_bytes(),
        &[],
        false,
        &mut out,
    )
    .unwrap();
    assert!(trunc);
    let decoded = TrapPacket::decode(&out[..n]).unwrap();
    assert!(decoded.message().len() <= 16384);
    assert!(std::str::from_utf8(decoded.message()).is_ok());
    // unknown kind decodes as Invalid (layout preserves raw)
    let mut raw = [0u8; 48];
    raw[0..4].copy_from_slice(&99u32.to_le_bytes());
    let d2 = TrapPacket::decode(&raw[..]).unwrap();
    assert_eq!(d2.kind_raw(), 99);
    assert_eq!(d2.kind(), TrapKind::Invalid);
}

#[test]
fn packet_header_and_result_block_framing() {
    let h = PacketHeader::new(RutPacketStatus::Ok, 12, 2);
    let mut buf = vec![0u8; PACKET_HEADER_BYTES + 2 * 4 + 12];
    h.encode(&mut buf).unwrap();
    let d = PacketHeader::decode(&buf).unwrap();
    assert_eq!(d, h);
    assert_eq!(d.total_len(), Some(buf.len()));
    assert!(d.matches_len(buf.len()));
    // reserved must be zero, magic/version/status checked
    let mut bad = buf.clone();
    bad[20] = 1;
    assert!(PacketHeader::decode(&bad).is_none());
    let mut bad_status = buf.clone();
    bad_status[8] = 7;
    assert!(PacketHeader::decode(&bad_status).is_none());

    let r = ResultBlockHeader::new(ProviderResultStatus::Failed, 64);
    let mut rb = vec![0u8; 16];
    r.encode(&mut rb).unwrap();
    assert_eq!(ResultBlockHeader::decode(&rb), Some(r));
    assert_eq!(r.total_len(), Some(80));
    assert!(validate_result_block_bytes(&rb, 64).is_ok());
    assert!(validate_result_block_bytes(&rb, 63).is_err());
    let mut bad = rb.clone();
    bad[4] = 1;
    assert!(ResultBlockHeader::decode(&bad).is_none());
    assert_eq!(ProviderResultStatus::from_u32(3), None);
}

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

    // provider export table exact set + wasm forms
    assert_eq!(PROVIDER_EXPORTS.len(), 12);
    let init = provider_export("rut_host_init_v1").unwrap();
    assert_eq!(init.wasm, Sig::new(&[], Some(Val::I32)));
    let call = provider_export("rut_host_call_v1").unwrap();
    assert_eq!(
        call.wasm,
        Sig::new(&[Val::I64, Val::I32, Val::I32], Some(Val::I32))
    );
    assert!(provider_export("nope").is_none());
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
fn capability_catalog_v2_is_exact_and_refuses_preview1_names() {
    for preview1 in ["wasi:stdio", "wasi:proc", "wasi:fs"] {
        assert_eq!(Capability::from_name(preview1), None, "{preview1}");
    }
    assert_eq!(Capability::from_name("browser:dom"), None);
    assert_eq!(Capability::from_name("browser:webgpu"), None);
    for name in [
        "wasi:cli",
        "wasi:clocks",
        "wasi:random",
        "wasi:filesystem",
        "wasi:sockets",
        "wasi:http",
        "browser:console",
        "browser:fetch",
    ] {
        let c = Capability::from_name(name).unwrap();
        assert_eq!(c.name(), name);
    }
    assert_eq!(
        WASI_CAPABILITY_PACKAGES,
        [
            "wasi:cli",
            "wasi:clocks",
            "wasi:random",
            "wasi:filesystem",
            "wasi:sockets",
            "wasi:http"
        ]
    );
    for cap in ALL_CAPABILITIES {
        assert_eq!(Capability::from_name(cap.name()), Some(cap));
        assert_eq!(cap.is_wasi(), cap.wasi_package().is_some());
    }
    assert!(Capability::WasiCli.wasi_package().is_some());
    assert_eq!(Capability::WasiHttp.wasi_package(), Some("wasi:http"));
    assert_eq!(
        Capability::WasiFilesystem.wasi_package(),
        Some("wasi:filesystem")
    );
    assert_eq!(Capability::BrowserConsole.wasi_package(), None);
    // component interface import name -> package -> capability group
    assert_eq!(
        wasi_package_of_import("wasi:cli/stdout@0.3.0"),
        Some("wasi:cli")
    );
    assert_eq!(
        wasi_package_of_import("wasi:filesystem/types@0.3.0"),
        Some("wasi:filesystem")
    );
    assert_eq!(
        capability_for_wasi_import("wasi:http/outgoing-handler@0.3.0"),
        Some(Capability::WasiHttp)
    );
    assert_eq!(
        capability_for_wasi_import("wasi:sockets/ip-name-lookup@0.3.0"),
        Some(Capability::WasiSockets)
    );
    assert_eq!(capability_for_wasi_import("wasi:stdio/fd_read"), None);
    assert_eq!(wasi_package_of_import("browser:console"), None);
    // the one `rut:provider` WIT contract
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
    assert!(is_rut_provider_api_export(RUT_PROVIDER_API_EXPORT));
    assert!(is_rut_provider_api_export(
        RUT_PROVIDER_API_EXPORT_VERSIONED
    ));
    assert!(!is_rut_provider_api_export("rut:provider/other"));
    // browser imports exact signatures
    assert_eq!(
        BROWSER_CONSOLE_IMPORTS,
        &[
            ("rut:console", "log", CONSOLE_SIG),
            ("rut:console", "error", CONSOLE_SIG)
        ]
    );
    assert_eq!(CONSOLE_SIG, Sig::void(&[Val::I32, Val::I32]));
    assert_eq!(
        FETCH_START_SIG,
        Sig::new(
            &[
                Val::I32,
                Val::I32,
                Val::I32,
                Val::I32,
                Val::I32,
                Val::I32,
                Val::I32,
                Val::I32
            ],
            Some(Val::I32)
        )
    );
    assert_eq!(FETCH_RESULT_LEN_SIG, Sig::new(&[Val::I32], Some(Val::I64)));
    assert_eq!(RutFetchStatus::Pending.as_i32(), 0);
    assert_eq!(RutFetchStatus::Ready.as_i32(), 1);
    assert_eq!(RutFetchStatus::Failed.as_i32(), 2);
    assert_eq!(RutFetchStatus::Cancelled.as_i32(), 3);
    assert_eq!(RutFetchStatus::from_i32(99), RutFetchStatus::Invalid);
    assert_eq!(RutFetchTakeStatus::Ok.as_i32(), 0);
    assert_eq!(RutFetchTakeStatus::NeedMore.as_i32(), 1);
    assert_eq!(RutFetchTakeStatus::Failed.as_i32(), 2);
    assert_eq!(RutFetchTakeStatus::Pending.as_i32(), 3);
    assert_eq!(RutFetchTakeStatus::Invalid.as_i32(), -1);
    // headers packet: count=1, name "a" value "bc"
    let pkt = [1, 0, 0, 0, 1, 0, 0, 0, b'a', 2, 0, 0, 0, b'b', b'c'];
    assert_eq!(headers_packet_len(&pkt), Some((15, 1)));
    // response packet: status 200, 0 headers, body "hi"
    let resp = [200, 0, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0, b'h', b'i'];
    assert_eq!(fetch_response_packet_len(&resp), Some((14, 4)));

    // single-home encoders produce the exact same wire bytes
    let headers = [("a", "bc")];
    assert_eq!(headers_packet_size(&headers), Some(15));
    let mut hbuf = [0u8; 32];
    assert_eq!(encode_headers(&headers, &mut hbuf), Some(15));
    assert_eq!(&hbuf[..15], &pkt);
    assert_eq!(encode_headers(&headers, &mut hbuf[..14]), None);
    let mut decoded = decode_headers(&hbuf[..15]).unwrap();
    assert_eq!(decoded.next(), Some(("a", "bc")));
    assert_eq!(decoded.next(), None);
    assert!(decoded.is_done());
    assert_eq!(decoded.consumed(), 15);

    assert_eq!(response_packet_size(&[], 2), Some(14));
    let mut rbuf = [0u8; 32];
    assert_eq!(encode_response(200, &[], b"hi", &mut rbuf), Some(14));
    assert_eq!(&rbuf[..14], &resp);
    assert_eq!(encode_response(200, &[], b"hi", &mut rbuf[..13]), None);
    let parsed = decode_response(&rbuf[..14]).unwrap();
    assert_eq!(parsed.status, 200);
    assert_eq!(parsed.body, b"hi");
    assert_eq!(parsed.len, 14);
    assert!(parsed.headers.is_done());

    // multi-header response roundtrip (UTF-8 bytes preserved as-is)
    let multi = [("content-type", "text/plain"), ("x-note", "héllo")];
    let size = response_packet_size(&multi, 3).unwrap();
    let mut mbuf = vec![0u8; size];
    assert_eq!(encode_response(201, &multi, b"ok!", &mut mbuf), Some(size));
    assert_eq!(fetch_response_packet_len(&mbuf), Some((size, size - 11)));
    let parsed = decode_response(&mbuf).unwrap();
    assert_eq!(parsed.status, 201);
    assert_eq!(parsed.body, b"ok!");
    assert_eq!(parsed.len, size);
    let mut headers = parsed.headers;
    let got: Vec<(&str, &str)> = headers.by_ref().collect();
    assert!(headers.is_done());
    assert_eq!(got, multi.to_vec());
    assert_eq!(headers_packet_size(&multi), Some(size - 11));
    // malformed decode fails loudly
    assert!(decode_headers(&[1, 0, 0, 0, 5, 0, 0, 0, b'a']).is_none());
    assert!(decode_response(&mbuf[..size - 1]).is_none());
}

#[test]
fn layout_regions_do_not_overlap_and_page_formulas_hold() {
    for w in REGIONS.windows(2) {
        let (n1, b1, l1) = w[0];
        let (n2, b2, _) = w[1];
        assert_eq!(b1 + l1, b2, "{n1} does not abut {n2}");
    }
    let (_, last_b, last_l) = REGIONS[REGIONS.len() - 1];
    assert_eq!(last_b + last_l, TRAP_SLOT_END);
    assert_eq!(TRAP_SLOT_END, 0xD4010);
    const { assert!(TRAP_SLOT_END < STATIC_BASE) };
    assert_eq!(RUNTIME_STACK_TOP, 0x80000);
    assert_eq!(RUNTIME_DATA_BASE, 0x80000);
    assert_eq!(RUNTIME_DATA_END, 0xC0000);
    assert_eq!(SHADOW_STACK_BYTES, 0x4000);
    assert_eq!(TRAP_SCRATCH_END, 0xD4000);
    assert_eq!(TRAP_SLOT_BASE, 0xD4000);
    assert_eq!(TRAP_SLOT_LEN_OFFSET, 0);
    assert_eq!(TRAP_SLOT_SCRATCH_OFFSET, 4);
    assert_eq!(TRAP_SLOT_SHADOW_DEPTH_OFFSET, 8);
    assert_eq!(TRAP_SLOT_SHADOW_OVERFLOW_OFFSET, 12);
    assert_eq!(STATIC_BASE, 0x400000);
    assert_eq!(align_up(0, 16), 0);
    assert_eq!(align_up(1, 16), 16);
    assert_eq!(align_up(16, 16), 16);
    assert_eq!(heap_start(STATIC_BASE + 1), STATIC_BASE + 16);
    let hs = STATIC_BASE;
    assert_eq!(
        initial_pages(hs),
        (hs as u64 + INITIAL_HEAP_BYTES).div_ceil(PAGE_SIZE as u64) as u32
    );
    assert_eq!(max_pages(hs, None), MAX_MEMORY_PAGES);
    assert_eq!(max_pages(hs, Some(0)), initial_pages(hs));
    assert_eq!(max_pages(hs, Some(u64::MAX)), MAX_MEMORY_PAGES);
    assert_eq!(
        max_pages(hs, Some(64 * 1024 * 1024)),
        ((hs as u64 + 64 * 1024 * 1024).div_ceil(PAGE_SIZE as u64) as u32)
    );
    assert_eq!(clamp_heap_limit_i64(u64::MAX), i64::MAX);
    assert_eq!(clamp_heap_limit_i64(1 << 20), 1 << 20);
}

#[test]
fn static_data_header_and_cell_constants() {
    let mut buf = vec![0u8; STATIC_DATA_HEADER_BYTES];
    // magic/version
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
    assert_eq!(CELL_HEADER_BYTES, 32);
    assert_eq!(CELL_MAGIC, 0x4345_4c4c);
    assert_eq!(STATIC_DATA_HEADER_BYTES, 96);
    assert_eq!(TYPE_DESC_BYTES, 60);
    assert_eq!(FIELD_DESC_BYTES, 16);
    assert_eq!(MEMBER_DESC_BYTES, 16);
    assert_eq!(VTABLE_DESC_BYTES, 16);
    assert_eq!(VTABLE_ENTRY_BYTES, 16);
    assert_eq!(header_offset::VTABLE_ENTRY_COUNT, 84);
    assert_eq!(header_offset::VTABLE_ENTRIES_OFF, 88);
    assert_eq!(TRACE_FN_DESC_BYTES, 24);
    assert_eq!(trace_fn_offset::MODULE_OFF, 16);
    assert_eq!(trace_fn_offset::MODULE_LEN, 20);
    assert_eq!(TRACE_SITE_DESC_BYTES, 16);
    assert_eq!(trace_site_offset::LINE, 0);
    assert_eq!(trace_site_offset::COL, 4);
    assert_eq!(trace_site_offset::FN_ID, 8);
    assert_eq!(trace_site_offset::CALL_SITE, 12);
    assert_eq!(CellKind::from_u32(8), Some(CellKind::Future));
    assert_eq!(TypeKind::from_u32(18), Some(TypeKind::Struct));
    assert!(TypeKind::Str.is_ref());
    assert!(!TypeKind::I32.is_ref());
}

#[test]
fn runtime_statuses_imports_exports_and_lowering_tables() {
    assert_eq!(PollStatus::Pending as i32, 0);
    assert_eq!(PollStatus::Done as i32, 1);
    assert_eq!(PollStatus::Failed as i32, 2);
    assert_eq!(PollStatus::Cancelled as i32, 3);
    assert_eq!(HostFutureStatus::Running as i32, 0);
    assert_eq!(HostFutureStatus::Done as i32, 1);
    assert_eq!(HostFutureStatus::Failed as i32, 2);
    assert_eq!(HostFutureStatus::Cancelled as i32, 3);
    assert_eq!(SettleStatus::Ok as u32, 0);
    assert_eq!(SettleStatus::Failed as u32, 1);
    assert_eq!(SettleStatus::Cancelled as u32, 2);
    assert_eq!(FutureAwaitStatus::Ready as i32, 0);
    assert_eq!(FutureAwaitStatus::Pending as i32, 1);
    assert_eq!(FutureAwaitStatus::Failed as i32, 2);
    assert_eq!(FutureAwaitStatus::Cancelled as i32, 3);
    assert_eq!(FutureAwaitStatus::ColdStarted as i32, 4);
    assert_eq!(FUEL_GLOBAL, "__fuel");
    assert_eq!(FUEL_USED_GLOBAL, "__fuel_used");
    assert_eq!(FUEL_INIT, -1);
    assert_eq!(FUEL_USED_INIT, 0);
    assert_eq!(RUNTIME_GLOBALS.len(), 2);
    assert_eq!(ENGINE_IMPORTS.len(), 13);
    assert_eq!(
        engine_import("fatal_trap").unwrap().sig,
        Sig::void(&[Val::I32])
    );
    assert_eq!(
        engine_import("host_future_len").unwrap().sig,
        Sig::new(&[Val::I32], Some(Val::I64))
    );
    assert_eq!(
        engine_import("host_result_read").unwrap().sig,
        Sig::new(&[Val::I32, Val::I32, Val::I32], Some(Val::I32))
    );
    assert!(engine_import("none").is_none());
    // all runtime export names unique
    let mut names = std::collections::BTreeSet::new();
    for e in RUNTIME_EXPORTS.iter().chain(VALUES).chain(FLOAT_EXPORTS) {
        assert!(names.insert(e.name), "duplicate export {}", e.name);
    }
    let mut intrinsic_exports = std::collections::BTreeSet::new();
    for row in IntrinsicTable::get().rows() {
        if let Some(export) = row.runtime_export() {
            assert!(
                intrinsic_exports.insert(export),
                "duplicate intrinsic export {export}"
            );
            assert!(names.insert(export), "duplicate export {export}");
        }
    }
    assert_eq!(
        runtime_export("rut_runtime_init").unwrap().sig,
        S_I32_I64_VOID
    );
    assert_eq!(
        runtime_export("rut_runtime_host_future_settle")
            .unwrap()
            .sig,
        S_I32X3_I32
    );
    assert!(runtime_export("rut_runtime_drain").is_none());
    assert_eq!(FLOAT_EXPORTS.len(), 54);
    assert_eq!(VALUES.len(), 50);
    assert_eq!(rut_abi::runtime::values::ACCESSORS.len(), 7);
    for a in rut_abi::runtime::values::ACCESSORS {
        assert!(
            runtime_export(a.name).is_some(),
            "accessor {} missing",
            a.name
        );
    }
    // every non-future Nat lowering names an implemented runtime export or
    // an inline wasm instruction.
    let mut nats = std::collections::BTreeSet::new();
    for row in NAT_LOWERING {
        assert!(nats.insert(row.nat), "duplicate nat {}", row.nat);
        match row.lowering {
            values::Lowering::Runtime(name) => {
                assert!(
                    runtime_export(name).is_some(),
                    "nat {} lowers to missing export {name}",
                    row.nat
                );
            }
            values::Lowering::Inline(ins) => assert!(ins.contains('.')),
        }
    }
    assert_eq!(NAT_LOWERING.len(), 78);
    assert_eq!(nat_lowering("Concat").unwrap().nat, "Concat");
    // the one canonical ABI intrinsic catalog pins every row, owner,
    // category and runtime export
    let table = IntrinsicTable::get();
    assert_eq!(table.rows().len(), 55);
    let mut leaves = std::collections::BTreeSet::new();
    let mut categories = [0usize; 3];
    for (id, row) in table.rows().iter().enumerate() {
        assert_eq!(row.owner, "builtin");
        assert!(
            leaves.insert(row.leaf),
            "duplicate intrinsic leaf {}",
            row.leaf
        );
        categories[match row.category {
            IntrinsicCategory::Reflect => 0,
            IntrinsicCategory::Builtin => 1,
            IntrinsicCategory::Launcher => 2,
        }] += 1;
        assert!(table.by_id(id as u32).is_some());
        if let Some(export) = row.runtime_export() {
            assert!(runtime_export(export).is_some());
            assert_eq!(table.by_export(export).map(|r| r.leaf), Some(row.leaf));
        } else {
            assert_eq!(row.leaf, "panic");
        }
    }
    assert_eq!(categories, [30, 18, 7]);
    for (leaf, export) in [
        ("reflect_value_type", "rut_runtime_reflect_value_type"),
        ("reflect_value_length", "rut_runtime_reflect_value_length"),
        ("reflect_type_element", "rut_runtime_reflect_type_element"),
        (
            "reflect_type_value_type",
            "rut_runtime_reflect_type_value_type",
        ),
        ("reflect_option", "rut_runtime_reflect_option"),
        ("length", "rut_runtime_stack_trace_length"),
        ("column", "rut_runtime_stack_trace_column"),
    ] {
        assert_eq!(
            table.row("builtin", leaf).map(|r| r.entry.name),
            Some(export),
            "{leaf}"
        );
        assert_eq!(table.export(leaf), Some(export), "{leaf}");
        assert_eq!(table.by_export(export).map(|r| r.leaf), Some(leaf));
    }
    for old in [
        "reflect_value_ty",
        "reflect_value_len",
        "reflect_type_elem",
        "reflect_type_val_type",
        "reflect_opt",
    ] {
        assert!(table.row("builtin", old).is_none(), "{old}");
    }
    assert_eq!(
        table.row("builtin", "launch").map(|r| r.category),
        Some(IntrinsicCategory::Launcher)
    );
    assert!(table.row("other", "reflect_value_type").is_none());
    assert_eq!(
        table.export("capture"),
        Some("rut_runtime_stack_trace_capture")
    );
    assert_eq!(table.export("launch"), Some("rut_runtime_launch"));
    assert_eq!(table.export("panic"), None);
    assert_eq!(table.export("not_a_builtin"), None);
    assert!(table.is_builtin_row("reflect.rut", "reflect_value_type"));
    assert!(table.is_builtin_row("launcher.rut", "launch"));
    assert!(!table.is_builtin_row("index.rut", "not_a_builtin"));
    // feature allowlist exact
    assert_eq!(
        ALLOWED_FEATURES,
        &["mutable-globals", "sign-ext", "bulk-memory", "multi-value"]
    );
    assert!(WASM_TARGET_FEATURES.contains("+bulk-memory"));
    assert!(WASM_TARGET_FEATURES.contains("-reference-types"));
    assert!(FORBIDDEN_FEATURES.contains(&"reference-types"));
    assert!(FORBIDDEN_FEATURES.contains(&"threads"));
    assert!(!ALLOWED_FEATURES.contains(&"threads"));
    assert!(WASM_TARGET_FEATURES.contains("-atomics"));
    assert!(WASM_TARGET_FEATURES.contains("-relaxed-atomics"));
    // thunk signatures
    assert_eq!(
        OFFER_ADAPTER,
        Sig::new(&[Val::I32, Val::I32], Some(Val::I32))
    );
    assert_eq!(RELEASE, Sig::void(&[Val::I32]));
    assert_eq!(
        POLL_SELECTOR,
        Sig::new(&[Val::I32, Val::I32, Val::I32], Some(Val::I32))
    );
    assert_eq!(THUNK_SIGS.len(), 5);
    assert_eq!(rut_abi::thunks::THUNK_INDEX_NONE, 0);
    // hash helpers deterministic
    assert_eq!(fnv1a64(b"rut"), fnv1a64_str(FNV_OFFSET_BASIS, "rut"));
    assert_ne!(fnv1a64(b"a"), fnv1a64(b"b"));
    assert_eq!(
        hash_bytes(FNV_OFFSET_BASIS, b"x"),
        fnv1a64_extend(fnv1a64_u32(FNV_OFFSET_BASIS, 1), b"x")
    );
}

#[test]
fn portable_wasm_features_refuse_threads_and_atomics_and_mirror_flag_env() {
    assert_eq!(
        WASM_TARGET_FEATURES,
        "+bulk-memory,+mutable-globals,+sign-ext,+multivalue,-reference-types,-nontrapping-fptoint,-simd128,-relaxed-simd,-tail-call,-extended-const,-atomics,-relaxed-atomics"
    );
    assert!(FORBIDDEN_FEATURES.contains(&"threads"));
    assert!(!ALLOWED_FEATURES.contains(&"threads"));
    assert!(WASM_TARGET_FEATURES.contains("-atomics"));
    assert!(WASM_TARGET_FEATURES.contains("-relaxed-atomics"));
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
        value, WASM_TARGET_FEATURES,
        "scripts/wasm-flags.env must mirror WASM_TARGET_FEATURES"
    );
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
