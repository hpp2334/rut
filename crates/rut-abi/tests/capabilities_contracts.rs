use rut_abi::capabilities::*;
use rut_abi::{Sig, Val};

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
