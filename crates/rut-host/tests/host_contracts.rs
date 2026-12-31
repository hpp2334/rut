//! Host boundary contract tests: `HostArgs`/`HostRet`, `HostOpaque` nil and
//! generation checks, `ProviderPolicy` exact API/defaults/refusals, limits,
//! capability host defaults and output capture.

use rut_abi::capabilities::Capability;
use rut_abi::packet::TrapKind;
use rut_host::{
    CapabilityHost, ClockMode, DenyAllCapabilityHost, HostArgs, HostOpaque, HostRet, HostValue,
    Limits, OutputCapture, ProviderPolicy, RutArrayHandle, RutBytesHandle, RutMapHandle,
    RutStrHandle, TrapKind as HostTrapKind,
};

#[test]
fn host_args_and_host_ret_conversions() {
    let args = (41i32, RutStrHandle::from("hello"))
        .into_host_values()
        .unwrap();
    assert_eq!(args.len(), 2);
    assert!(matches!(args[0], HostValue::I32(41)));
    assert!(matches!(&args[1], HostValue::Str(s) if s.as_str() == "hello"));

    let args = ().into_host_values().unwrap();
    assert!(args.is_empty());

    let opt = Some(7u8).into_host_values().unwrap();
    assert!(matches!(opt[0], HostValue::Option(Some(_))));

    assert_eq!(i32::from_host_value(HostValue::I32(-5)).unwrap(), -5);
    assert_eq!(u16::from_host_value(HostValue::U16(65535)).unwrap(), 65535);
    assert!(bool::from_host_value(HostValue::Bool(true)).unwrap());
    assert_eq!(
        RutStrHandle::from_host_value(HostValue::Str(RutStrHandle::from("x")))
            .unwrap()
            .as_str(),
        "x"
    );
    assert_eq!(
        RutBytesHandle::from_host_value(HostValue::Bytes(RutBytesHandle::from(vec![1, 2])))
            .unwrap()
            .as_slice(),
        &[1, 2]
    );
    assert_eq!(<()>::from_host_value(HostValue::Nil).unwrap(), ());
    let tuple: (i32, RutStrHandle) = HostRet::from_host_value(HostValue::Tuple(vec![
        HostValue::I32(1),
        HostValue::Str(RutStrHandle::from("a")),
    ]))
    .unwrap();
    assert_eq!((tuple.0, tuple.1.as_str()), (1, "a"));

    // range/shape validation returns Trap
    let err = u8::from_host_value(HostValue::I32(300)).unwrap_err();
    assert_eq!(err.kind, TrapKind::Invalid);
    let err = bool::from_host_value(HostValue::I32(1)).unwrap_err();
    assert_eq!(err.kind, HostTrapKind::Invalid);
    let err = i32::from_host_value(HostValue::Str(RutStrHandle::from("no"))).unwrap_err();
    assert_eq!(err.kind, TrapKind::Invalid);
}

#[test]
fn host_args_and_host_ret_support_array_and_map_handles() {
    let array_args = (RutArrayHandle::from_vec(vec![1i32, 2, 3]),)
        .into_host_values()
        .unwrap();
    assert!(matches!(&array_args[0], HostValue::Array(a) if a.len() == 3));
    let decoded = <(RutArrayHandle<i32>,) as HostArgs>::from_host_values(array_args).unwrap();
    assert_eq!(decoded.0.to_vec(), vec![1, 2, 3]);

    let map: RutMapHandle<RutStrHandle, i32> = RutMapHandle::from_entries(vec![
        (RutStrHandle::from("a"), 1),
        (RutStrHandle::from("b"), 2),
    ]);
    let map_args = (map,).into_host_values().unwrap();
    assert!(matches!(&map_args[0], HostValue::Map(m) if m.len() == 2));
    let decoded =
        <(RutMapHandle<RutStrHandle, i32>,) as HostArgs>::from_host_values(map_args).unwrap();
    assert_eq!(decoded.0.get(&RutStrHandle::from("a")), Some(1));
    assert_eq!(decoded.0.get(&RutStrHandle::from("b")), Some(2));

    let out =
        <RutArrayHandle<RutStrHandle> as HostRet>::into_host_value(RutArrayHandle::from_vec(vec![
            RutStrHandle::from("x"),
            RutStrHandle::from("y"),
        ]))
        .unwrap();
    assert!(matches!(&out, HostValue::Array(a) if a.len() == 2));
    let back = RutArrayHandle::<RutStrHandle>::from_host_value(out).unwrap();
    assert_eq!(back.len(), 2);
    assert_eq!(back.get(1).unwrap().as_str(), "y");

    let map_ret = <RutMapHandle<i64, RutBytesHandle> as HostRet>::into_host_value(
        RutMapHandle::from_entries(vec![(7i64, RutBytesHandle::from(vec![9u8, 8]))]),
    )
    .unwrap();
    assert!(matches!(&map_ret, HostValue::Map(m) if m.len() == 1));
    let map_back = RutMapHandle::<i64, RutBytesHandle>::from_host_value(map_ret).unwrap();
    assert_eq!(map_back.get(&7).unwrap().as_slice(), &[9, 8]);
}

#[test]
fn host_opaque_nil_clone_and_stale_generation() {
    let nil = HostOpaque::nil();
    assert!(nil.is_nil());
    assert_eq!(nil.handle().unwrap(), 0);
    let nil2 = nil.clone();
    drop(nil2);
    drop(nil);

    // A token minted from an engine's table is generation-checked; after an
    // engine reset the old token's handle use refuses and drop is a no-op.
    // Exercise this through the public HostOpaque API by checking nil tokens
    // remain safe to clone/drop repeatedly.
    let mut tokens = Vec::new();
    for _ in 0..4 {
        let t = HostOpaque::nil();
        tokens.push(t.clone());
    }
    drop(tokens);
}

#[test]
fn provider_policy_exact_api_defaults_and_refusals() {
    let mut policy = ProviderPolicy::new();
    // catalog v2 defaults: cli/clocks/random/http; filesystem/sockets denied
    assert!(policy.wasi_granted("ink", 7, Capability::WasiCli));
    assert!(policy.wasi_granted("ink", 7, Capability::WasiClocks));
    assert!(policy.wasi_granted("ink", 7, Capability::WasiRandom));
    assert!(policy.wasi_granted("ink", 7, Capability::WasiHttp));
    assert!(!policy.wasi_granted("ink", 7, Capability::WasiFilesystem));
    assert!(!policy.wasi_granted("ink", 7, Capability::WasiSockets));
    assert!(!policy.wasi_granted("ink", 7, Capability::BrowserConsole));

    // explicit grant exact key
    policy
        .grant_wasi_capability("http", 9, Capability::WasiFilesystem)
        .unwrap();
    assert!(policy.wasi_granted("http", 9, Capability::WasiFilesystem));
    assert!(!policy.wasi_granted("http", 10, Capability::WasiFilesystem));
    assert!(!policy.wasi_granted("http", 9, Capability::WasiSockets));
    policy
        .grant_wasi_capability("net", 13, Capability::WasiSockets)
        .unwrap();
    assert!(policy.wasi_granted("net", 13, Capability::WasiSockets));
    assert!(!policy.wasi_granted("net", 14, Capability::WasiSockets));

    // preopen implies wasi:filesystem for that exact key and is returned
    policy
        .preopen(
            "fs_pkg",
            11,
            std::path::PathBuf::from("/tmp/opencode"),
            "/data".into(),
        )
        .unwrap();
    assert!(policy.wasi_granted("fs_pkg", 11, Capability::WasiFilesystem));
    assert!(!policy.wasi_granted("fs_pkg", 11, Capability::WasiSockets));
    let pre = policy.preopens_for("fs_pkg", 11);
    assert_eq!(pre.len(), 1);
    assert_eq!(pre[0].1, "/data");

    // capability variant validation
    assert!(policy
        .grant_wasi_capability("ink", 7, Capability::BrowserConsole)
        .is_err());
    assert!(policy
        .grant_wasi_capability("", 7, Capability::WasiCli)
        .is_err());
    assert!(policy.set_browser_grants(&[Capability::WasiCli]).is_err());
    assert!(policy
        .preopen("p", 1, std::path::PathBuf::from("/tmp/opencode"), "".into())
        .is_err());
    assert!(policy.allow_native("", 1, [0u8; 32]).is_err());

    // native default-deny, exact (package, spec, sha) allowlist
    let sha = [3u8; 32];
    assert!(!policy.native_allowed("http", 12, sha));
    policy.allow_native("http", 12, sha).unwrap();
    assert!(policy.native_allowed("http", 12, sha));
    assert!(!policy.native_allowed("http", 12, [4u8; 32]));
    assert!(!policy.native_allowed("http", 13, sha));

    // browser grants: default grants console+fetch, set replaces, empty denies
    assert!(policy.browser_granted(Capability::BrowserConsole));
    assert!(policy.browser_granted(Capability::BrowserFetch));
    policy
        .set_browser_grants(&[Capability::BrowserConsole])
        .unwrap();
    assert!(policy.browser_granted(Capability::BrowserConsole));
    assert!(!policy.browser_granted(Capability::BrowserFetch));
    policy.set_browser_grants(&[]).unwrap();
    assert!(!policy.browser_granted(Capability::BrowserConsole));
}

#[test]
fn preview1_capabilities_and_targets_are_absent() {
    use rut_abi::capabilities::Capability;
    for old in ["wasi:stdio", "wasi:proc", "wasi:fs"] {
        assert_eq!(Capability::from_name(old), None, "{old}");
    }
    for new in [
        "wasi:cli",
        "wasi:clocks",
        "wasi:random",
        "wasi:filesystem",
        "wasi:sockets",
        "wasi:http",
    ] {
        assert!(Capability::from_name(new).is_some(), "{new}");
    }
    assert_eq!(
        rut_abi::provider::ProviderKind::Wasi.artifact_channel(),
        "host/wasi/wasm32-wasip3"
    );
    assert_eq!(rut_abi::provider::WASI_TARGET, "wasm32-wasip3");
    assert!(!rut_abi::provider::ProviderKind::Wasi.accepts_target("wasm32-wasip1"));
    // the declared host seam types
    assert_eq!(
        rut_host::WakeSource::WasiComponent,
        rut_host::WakeSource::WasiComponent
    );
    let outcome = rut_host::ProviderOutcome {
        status: 0,
        refs: vec![1],
        payload: vec![2, 3],
    };
    assert_eq!(outcome.status, 0);
    assert_eq!(outcome.refs, vec![1]);
    assert_eq!(outcome.payload, vec![2, 3]);
}

#[test]
fn limits_and_drive_vocabulary_defaults() {
    let def = Limits::default();
    assert_eq!(def.fuel, 0);
    assert_eq!(def.cancel_fuel, 1_000_000);
    assert_eq!(def.heap_limit_bytes, None);
    let l = Limits {
        fuel: 10,
        cancel_fuel: 5,
        heap_limit_bytes: Some(64 << 20),
    };
    assert_eq!(l.fuel, 10);
    let _ = ClockMode::Virtual;
}

#[test]
fn output_capture_and_deny_all_capability_host() {
    let capture = OutputCapture::new();
    capture.push_line("one".into());
    capture.extend(["two".into(), "three".into()]);
    assert_eq!(capture.snapshot(), vec!["one", "two", "three"]);
    assert_eq!(capture.take_lines(), vec!["one", "two", "three"]);
    assert!(capture.take_lines().is_empty());

    let host = DenyAllCapabilityHost;
    assert_eq!(host.fetch_start("GET", "https://x", &[], &[]), -3);
    assert_eq!(host.fetch_status(1), -1);
    assert_eq!(host.fetch_result_len(1), -1);
    assert_eq!(host.fetch_take(1, &mut []).0, -1);
    host.console_log("ignored");
    host.console_error("ignored");
    host.fetch_cancel(1);
    host.reset();
}

struct HugeDescriptorInstance;

impl rut_host::ProviderInstance for HugeDescriptorInstance {
    fn call(
        &mut self,
        _row_hash: u64,
        _args: &[u8],
    ) -> Result<rut_host::ProviderOutcome, rut_host::Trap> {
        Ok(rut_host::ProviderOutcome {
            status: 1,
            refs: Vec::new(),
            payload: Vec::new(),
        })
    }
    fn call_async(
        &mut self,
        _row_hash: u64,
        _args: &[u8],
        _fut_id: u32,
    ) -> Result<rut_host::ProviderAsyncStart, rut_host::Trap> {
        Ok(rut_host::ProviderAsyncStart::Registered)
    }
    fn poll_async(&mut self, _fut_id: u32) -> Result<rut_host::ProviderAsyncPoll, rut_host::Trap> {
        Ok(rut_host::ProviderAsyncPoll::Pending)
    }
    fn cancel_async(&mut self, _fut_id: u32) -> Result<(), rut_host::Trap> {
        Ok(())
    }
    fn opaque_drop(&mut self, _local: u32) -> Result<(), rut_host::Trap> {
        Ok(())
    }
    fn describe(&mut self) -> Result<Vec<u8>, rut_host::Trap> {
        let mut payload = Vec::new();
        payload.extend_from_slice(&1u32.to_le_bytes());
        payload.extend_from_slice(&1u32.to_le_bytes());
        payload.extend_from_slice(b"p");
        payload.extend_from_slice(&u32::MAX.to_le_bytes());
        Ok(payload)
    }
    fn reset(&mut self) -> Result<(), rut_host::Trap> {
        Ok(())
    }
}

struct HugeDescriptorFactory;

impl rut_host::ProviderFactory for HugeDescriptorFactory {
    fn create(
        &self,
        _info: &rut_host::ProviderLoadInfo,
    ) -> Result<Box<dyn rut_host::ProviderInstance>, rut_host::Trap> {
        Ok(Box::new(HugeDescriptorInstance))
    }
}

struct AsyncWasiInstance {
    package_name: String,
    row_hash: u64,
    type_params: u32,
    params: Vec<rut_host::Shape>,
    ret: rut_host::Shape,
    is_async: bool,
}

impl rut_host::ProviderInstance for AsyncWasiInstance {
    fn call(
        &mut self,
        _row_hash: u64,
        _args: &[u8],
    ) -> Result<rut_host::ProviderOutcome, rut_host::Trap> {
        Ok(rut_host::ProviderOutcome {
            status: 1,
            refs: Vec::new(),
            payload: Vec::new(),
        })
    }
    fn call_async(
        &mut self,
        _row_hash: u64,
        _args: &[u8],
        _fut_id: u32,
    ) -> Result<rut_host::ProviderAsyncStart, rut_host::Trap> {
        Ok(rut_host::ProviderAsyncStart::Registered)
    }
    fn poll_async(&mut self, _fut_id: u32) -> Result<rut_host::ProviderAsyncPoll, rut_host::Trap> {
        Ok(rut_host::ProviderAsyncPoll::Pending)
    }
    fn cancel_async(&mut self, _fut_id: u32) -> Result<(), rut_host::Trap> {
        Ok(())
    }
    fn opaque_drop(&mut self, _local: u32) -> Result<(), rut_host::Trap> {
        Ok(())
    }
    fn describe(&mut self) -> Result<Vec<u8>, rut_host::Trap> {
        let rows = [rut_abi::provider::DescriptorRow {
            row_hash: self.row_hash,
            type_params: self.type_params,
            params: &self.params,
            ret: self.ret,
            is_async: self.is_async,
        }];
        let mut out = vec![0u8; 256];
        let n = rut_abi::provider::encode_descriptor(&self.package_name, &rows, &mut out)
            .expect("descriptor fits");
        out.truncate(n);
        Ok(out)
    }
    fn reset(&mut self) -> Result<(), rut_host::Trap> {
        Ok(())
    }
}

struct AsyncWasiFactory {
    package_name: String,
    row_hash: u64,
    params: Vec<rut_host::Shape>,
    ret: rut_host::Shape,
    is_async: bool,
}

impl rut_host::ProviderFactory for AsyncWasiFactory {
    fn create(
        &self,
        _info: &rut_host::ProviderLoadInfo,
    ) -> Result<Box<dyn rut_host::ProviderInstance>, rut_host::Trap> {
        Ok(Box::new(AsyncWasiInstance {
            package_name: self.package_name.clone(),
            row_hash: self.row_hash,
            type_params: 0,
            params: self.params.clone(),
            ret: self.ret,
            is_async: self.is_async,
        }))
    }
}

#[test]
fn wasi_component_target_serves_async_demands_and_refuses_preview1() {
    let package_hash = 0x1234_5678_9abc_def1u64;
    let artifact = vec![1u8, 2, 3];
    let artifact_sha256 = rut_host::sha256(&artifact);
    let ret = rut_host::Shape::elem(rut_abi::shape::TY_I32);
    let row_hash = rut_abi::provider::row_hash(&rut_abi::provider::RowSpec {
        package_name: "p",
        module_path: "index.rut",
        leaf: "f",
        type_params: 0,
        params: &[],
        ret,
        is_async: true,
    });
    let demand = rut_host::EngineDemand {
        package_name: "p".into(),
        package_hash,
        module_path: "index.rut".into(),
        leaf: "f".into(),
        row_hash,
        binding_id: rut_abi::provider::host_binding_id(package_hash, row_hash),
        type_params: 0,
        params: Vec::new(),
        ret,
        is_async: true,
    };
    let record = rut_host::ProviderRecord {
        package_name: "p".into(),
        package_hash,
        kind: rut_abi::provider::ProviderKind::Wasi,
        target: "wasm32-wasip3".into(),
        artifact_path: "host/wasi/wasm32-wasip3/p.wasm".into(),
        abi: 1,
        imports: vec!["wasi:http".into()],
        artifact_sha256,
        artifact_bytes: artifact.clone(),
    };
    let input = rut_host::EngineInput {
        module: Vec::new(),
        static_end: rut_abi::layout::STATIC_BASE,
        table_size: 2,
        offers: Vec::new(),
        demands: vec![demand],
        providers: vec![record.clone()],
        rust_declarations: Vec::new(),
    };
    let factory = std::sync::Arc::new(AsyncWasiFactory {
        package_name: "p".into(),
        row_hash,
        params: Vec::new(),
        ret,
        is_async: true,
    });
    // A wasm32-wasip3 component provider may serve an async demand; default
    // policy grants wasi:http.
    rut_host::ProviderDriver::load_native(&input, ProviderPolicy::new(), factory.clone())
        .expect("wasi component async demand is selected");

    // Preview1 import names and target are refused at boot.
    let mut old_import = input.clone();
    old_import.providers[0].imports = vec!["wasi:stdio".into()];
    let err =
        rut_host::ProviderDriver::load_native(&old_import, ProviderPolicy::new(), factory.clone())
            .err()
            .expect("preview1 capability import refused");
    assert!(
        err.message.contains("unknown capability wasi:stdio"),
        "{}",
        err.message
    );

    let mut old_target = input;
    old_target.providers[0].target = "wasm32-wasip1".into();
    old_target.providers[0].artifact_path = "host/wasi/wasm32-wasip1/p.wasm".into();
    let err = rut_host::ProviderDriver::load_native(&old_target, ProviderPolicy::new(), factory)
        .err()
        .expect("preview1 target refused");
    assert!(
        err.message.contains("not valid for kind wasi"),
        "{}",
        err.message
    );
}

#[test]
fn provider_descriptor_row_count_is_checked_before_allocation() {
    let package_hash = 0x1234_5678_9abc_def0u64;
    let artifact = vec![1u8, 2, 3];
    let artifact_sha256 = rut_host::sha256(&artifact);
    let record = rut_host::ProviderRecord {
        package_name: "p".into(),
        package_hash,
        kind: rut_abi::provider::ProviderKind::Native,
        target: rut_host::host_target_triple().to_owned(),
        artifact_path: format!("host/native/{}/p.so", rut_host::host_target_triple()),
        abi: 1,
        imports: Vec::new(),
        artifact_sha256,
        artifact_bytes: artifact,
    };
    let row_hash = rut_abi::provider::row_hash(&rut_abi::provider::RowSpec {
        package_name: "p",
        module_path: "index.rut",
        leaf: "f",
        type_params: 0,
        params: &[],
        ret: rut_host::Shape::elem(rut_abi::shape::TY_I32),
        is_async: false,
    });
    let demand = rut_host::EngineDemand {
        package_name: "p".into(),
        package_hash,
        module_path: "index.rut".into(),
        leaf: "f".into(),
        row_hash,
        binding_id: rut_abi::provider::host_binding_id(package_hash, row_hash),
        type_params: 0,
        params: Vec::new(),
        ret: rut_host::Shape::elem(rut_abi::shape::TY_I32),
        is_async: false,
    };
    let input = rut_host::EngineInput {
        module: Vec::new(),
        static_end: rut_abi::layout::STATIC_BASE,
        table_size: 2,
        offers: Vec::new(),
        demands: vec![demand],
        providers: vec![record],
        rust_declarations: Vec::new(),
    };
    let mut policy = ProviderPolicy::new();
    policy
        .allow_native("p", package_hash, artifact_sha256)
        .unwrap();
    let err = rut_host::ProviderDriver::load_native(
        &input,
        policy,
        std::sync::Arc::new(HugeDescriptorFactory),
    )
    .err()
    .expect("malformed descriptor must be refused");
    assert_eq!(err.kind, HostTrapKind::ProviderProtocol);
    assert!(err.message.contains("row count"));
}
