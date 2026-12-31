//! Rust provider boot join and in-process `ProviderDriver` integration:
//! exact-`Spec` registration, one-for-one row validation, browser/native
//! selection, sync/async normalized results, opaque pins and ordered reset.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use rut_abi::packet::{
    PacketHeader, ProviderResultStatus, RutPacketStatus, TrapKind, TrapPacket, PACKET_HEADER_BYTES,
};
use rut_abi::provider::{
    encode_descriptor, host_binding_id, DescriptorRow, ProviderKind, RowSpec, WEB_WASM_TARGET,
};
use rut_abi::shape::{Shape, TY_INT32};
use rut_host::rust::{RustFuture, RustPoll, RustProvider, RustRow, RustWake};
use rut_host::{
    EngineDemand, EngineInput, HostOpaque, HostValue, ProviderAsyncPoll, ProviderAsyncStart,
    ProviderDriver, ProviderFactory, ProviderInstance, ProviderLoadInfo, ProviderOutcome,
    ProviderPolicy, ProviderRecord, RustProviderDecl, RustProviderRegistration, RutArrayHandle,
    RutMapHandle, RutStringHandle, Trap,
};

const H1: u64 = 0x1111_2222_3333_4444;
const H2: u64 = 0x5555_6666_7777_8888;

fn make_input(
    demands: Vec<EngineDemand>,
    providers: Vec<ProviderRecord>,
    rust_declarations: Vec<RustProviderDecl>,
) -> EngineInput {
    EngineInput {
        module: Vec::new(),
        static_end: rut_abi::layout::STATIC_BASE,
        table_size: 2,
        offers: Vec::new(),
        demands,
        providers,
        rust_declarations,
    }
}

fn decl(package: &str, hash: u64) -> RustProviderDecl {
    RustProviderDecl {
        package_name: package.to_owned(),
        package_hash: hash,
        abi: 1,
    }
}

fn demand(package: &str, hash: u64, row: &RustRow) -> EngineDemand {
    EngineDemand {
        package_name: package.to_owned(),
        package_hash: hash,
        module_path: row.module_path().to_owned(),
        leaf: row.leaf().to_owned(),
        row_hash: row.row_hash(),
        binding_id: host_binding_id(hash, row.row_hash()),
        type_params: row.type_params(),
        params: row.params().to_vec(),
        ret: row.ret(),
        is_async: row.is_async(),
    }
}

fn web_record(package: &str, hash: u64) -> ProviderRecord {
    let artifact = vec![1u8, 2, 3];
    ProviderRecord {
        package_name: package.to_owned(),
        package_hash: hash,
        kind: ProviderKind::WebWasm,
        target: WEB_WASM_TARGET.to_owned(),
        artifact_path: format!("host/web-wasm/{package}.web.wasm"),
        abi: 1,
        imports: Vec::new(),
        artifact_sha256: rut_host::sha256(&artifact),
        artifact_bytes: artifact,
    }
}

struct NoExternalFactory;

impl ProviderFactory for NoExternalFactory {
    fn create(&self, _info: &ProviderLoadInfo) -> Result<Box<dyn ProviderInstance>, Trap> {
        Err(Trap::new(
            TrapKind::ProviderProtocol,
            "unexpected external provider load",
        ))
    }
}

fn load_native_ok(input: &EngineInput, regs: Vec<RustProviderRegistration>) -> ProviderDriver {
    ProviderDriver::load_native_with_rust(
        input,
        ProviderPolicy::new(),
        Arc::new(NoExternalFactory),
        regs,
    )
    .expect("native rust provider boot join")
}

fn load_native_err(input: &EngineInput, regs: Vec<RustProviderRegistration>) -> Trap {
    match ProviderDriver::load_native_with_rust(
        input,
        ProviderPolicy::new(),
        Arc::new(NoExternalFactory),
        regs,
    ) {
        Ok(_) => panic!("expected native boot join refusal"),
        Err(trap) => trap,
    }
}

fn assert_refused(trap: &Trap, needles: &[&str]) {
    assert_eq!(trap.kind, TrapKind::ProviderProtocol, "{}", trap.message);
    for needle in needles {
        assert!(
            trap.message.contains(needle),
            "error {:?} does not mention {needle:?}",
            trap.message
        );
    }
    assert!(
        !trap.message.contains("Shape {")
            && !trap.message.contains("TypeId(")
            && !trap.message.contains("nodes:"),
        "provider diagnostic leaks raw Shape internals: {}",
        trap.message
    );
}

fn packet(status: RutPacketStatus, refs: &[u32], payload: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; PACKET_HEADER_BYTES + refs.len() * 4 + payload.len()];
    PacketHeader::new(status, payload.len() as u32, refs.len() as u32)
        .encode(&mut out)
        .unwrap();
    let mut at = PACKET_HEADER_BYTES;
    for r in refs {
        out[at..at + 4].copy_from_slice(&r.to_le_bytes());
        at += 4;
    }
    out[at..].copy_from_slice(payload);
    out
}

fn args_i32(x: i32) -> Vec<u8> {
    packet(RutPacketStatus::Ok, &[], &x.to_le_bytes())
}

fn args_i32_i32(a: i32, b: i32) -> Vec<u8> {
    let mut payload = Vec::new();
    payload.extend_from_slice(&a.to_le_bytes());
    payload.extend_from_slice(&b.to_le_bytes());
    packet(RutPacketStatus::Ok, &[], &payload)
}

fn args_unit() -> Vec<u8> {
    packet(RutPacketStatus::Ok, &[], &[])
}

fn args_opaque(handle: u32) -> Vec<u8> {
    packet(RutPacketStatus::Ok, &[handle], &[])
}

fn read_token(driver: &mut ProviderDriver, token: i32) -> Vec<u8> {
    let len = driver.host_result_len(token);
    assert!(len >= PACKET_HEADER_BYTES as i64);
    let mut out = Vec::new();
    assert_eq!(
        driver.host_result_read(token, len as i32, &mut |bytes| {
            out.extend_from_slice(bytes);
            true
        }),
        0
    );
    out
}

fn read_future(driver: &mut ProviderDriver, handle: i32) -> Vec<u8> {
    let len = driver.host_future_len(handle);
    assert!(len >= PACKET_HEADER_BYTES as i64);
    let mut out = Vec::new();
    assert_eq!(
        driver.host_future_read(handle, len as i32, &mut |bytes| {
            out.extend_from_slice(bytes);
            true
        }),
        0
    );
    out
}

fn packet_parts(bytes: &[u8]) -> (PacketHeader, Vec<u32>, Vec<u8>) {
    let hdr = PacketHeader::decode(bytes).expect("packet header");
    assert_eq!(hdr.total_len(), Some(bytes.len()));
    let mut at = PACKET_HEADER_BYTES;
    let mut refs = Vec::new();
    for _ in 0..hdr.opaque_ref_count {
        refs.push(u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()));
        at += 4;
    }
    (hdr, refs, bytes[at..].to_vec())
}

fn payload_i32(bytes: &[u8]) -> i32 {
    let (_, _, payload) = packet_parts(bytes);
    i32::from_le_bytes(payload.as_slice().try_into().expect("i32 payload"))
}

fn decode_trap(payload: &[u8]) -> Trap {
    let tp = TrapPacket::decode(payload).expect("trap packet");
    Trap::from_packet(&tp)
}

fn failed_trap(bytes: &[u8]) -> Trap {
    let (hdr, _, payload) = packet_parts(bytes);
    assert_eq!(
        RutPacketStatus::from_u32(hdr.status),
        Some(RutPacketStatus::Failed)
    );
    decode_trap(&payload)
}

struct ReadyFuture(Option<Result<HostValue, Trap>>);

impl ReadyFuture {
    fn ok(value: HostValue) -> ReadyFuture {
        ReadyFuture(Some(Ok(value)))
    }

    fn err(trap: Trap) -> ReadyFuture {
        ReadyFuture(Some(Err(trap)))
    }
}

impl RustFuture for ReadyFuture {
    fn poll(&mut self, _wake: &RustWake) -> RustPoll {
        RustPoll::Ready(self.0.take().expect("polled after completion"))
    }

    fn cancel(&mut self) {
        self.0 = None;
    }
}

struct GateFuture {
    ready: Arc<AtomicBool>,
    polls: Arc<AtomicUsize>,
    cancellations: Arc<AtomicUsize>,
    saved_wake: Arc<Mutex<Option<RustWake>>>,
    value: i32,
}

impl RustFuture for GateFuture {
    fn poll(&mut self, wake: &RustWake) -> RustPoll {
        self.polls.fetch_add(1, Ordering::SeqCst);
        *self.saved_wake.lock().unwrap() = Some(wake.clone());
        if self.ready.load(Ordering::SeqCst) {
            RustPoll::Ready(Ok(HostValue::Int32(self.value)))
        } else {
            RustPoll::Pending { wakeable: true }
        }
    }

    fn cancel(&mut self) {
        self.cancellations.fetch_add(1, Ordering::SeqCst);
    }
}

struct UnwakeableFuture {
    cancellations: Arc<AtomicUsize>,
}

impl RustFuture for UnwakeableFuture {
    fn poll(&mut self, _wake: &RustWake) -> RustPoll {
        RustPoll::Pending { wakeable: false }
    }

    fn cancel(&mut self) {
        self.cancellations.fetch_add(1, Ordering::SeqCst);
    }
}

struct CancelledFuture;

impl RustFuture for CancelledFuture {
    fn poll(&mut self, _wake: &RustWake) -> RustPoll {
        RustPoll::Cancelled
    }

    fn cancel(&mut self) {}
}

struct PollPanicFuture;

impl RustFuture for PollPanicFuture {
    fn poll(&mut self, _wake: &RustWake) -> RustPoll {
        panic!("poll boom")
    }

    fn cancel(&mut self) {}
}

struct HoldOpaqueFuture {
    _opaque: HostOpaque,
    cancellations: Arc<AtomicUsize>,
}

impl RustFuture for HoldOpaqueFuture {
    fn poll(&mut self, _wake: &RustWake) -> RustPoll {
        RustPoll::Pending { wakeable: true }
    }

    fn cancel(&mut self) {
        self.cancellations.fetch_add(1, Ordering::SeqCst);
    }
}

#[derive(Debug)]
struct Tracked {
    drops: Arc<AtomicUsize>,
}

impl Drop for Tracked {
    fn drop(&mut self) {
        self.drops.fetch_add(1, Ordering::SeqCst);
    }
}

#[derive(Clone)]
struct FakeWebRow {
    row_hash: u64,
    type_params: u32,
    params: Vec<Shape>,
    ret: Shape,
    is_async: bool,
}

impl FakeWebRow {
    fn from_row(row: &rut_host::rust::RustRow) -> FakeWebRow {
        FakeWebRow {
            row_hash: row.row_hash(),
            type_params: row.type_params(),
            params: row.params().to_vec(),
            ret: row.ret(),
            is_async: row.is_async(),
        }
    }
}

struct FakeWebInstance {
    package_name: String,
    rows: Vec<FakeWebRow>,
}

impl ProviderInstance for FakeWebInstance {
    fn call(&mut self, row_hash: u64, _args: &[u8]) -> Result<ProviderOutcome, Trap> {
        if !self.rows.iter().any(|row| row.row_hash == row_hash) {
            return Err(Trap::new(TrapKind::ProviderProtocol, "unknown row hash"));
        }
        Ok(ProviderOutcome {
            status: ProviderResultStatus::Ok as u32,
            refs: Vec::new(),
            payload: 99i32.to_le_bytes().to_vec(),
        })
    }

    fn call_async(
        &mut self,
        _row_hash: u64,
        _args: &[u8],
        _fut_id: u32,
    ) -> Result<ProviderAsyncStart, Trap> {
        Ok(ProviderAsyncStart::StartupFailed("unused".into()))
    }

    fn poll_async(&mut self, _fut_id: u32) -> Result<ProviderAsyncPoll, Trap> {
        Ok(ProviderAsyncPoll::Pending)
    }

    fn cancel_async(&mut self, _fut_id: u32) -> Result<(), Trap> {
        Ok(())
    }

    fn opaque_drop(&mut self, _local: u32) -> Result<(), Trap> {
        Ok(())
    }

    fn describe(&mut self) -> Result<Vec<u8>, Trap> {
        let rows: Vec<DescriptorRow<'_>> = self
            .rows
            .iter()
            .map(|row| DescriptorRow {
                row_hash: row.row_hash,
                type_params: row.type_params,
                params: &row.params,
                ret: row.ret,
                is_async: row.is_async,
            })
            .collect();
        let mut buf = vec![0u8; 4096];
        let n = encode_descriptor(&self.package_name, &rows, &mut buf)
            .ok_or_else(|| Trap::new(TrapKind::Invalid, "descriptor encode"))?;
        buf.truncate(n);
        Ok(buf)
    }

    fn reset(&mut self) -> Result<(), Trap> {
        Ok(())
    }
}

struct FakeWebFactory {
    package_name: String,
    rows: Vec<FakeWebRow>,
}

impl FakeWebFactory {
    fn one(package_name: &str, row: &rut_host::rust::RustRow) -> FakeWebFactory {
        FakeWebFactory {
            package_name: package_name.to_owned(),
            rows: vec![FakeWebRow::from_row(row)],
        }
    }
}

impl ProviderFactory for FakeWebFactory {
    fn create(&self, info: &ProviderLoadInfo) -> Result<Box<dyn ProviderInstance>, Trap> {
        if info.record.kind != ProviderKind::WebWasm {
            return Err(Trap::new(
                TrapKind::ProviderProtocol,
                "fake web loader only loads web-wasm",
            ));
        }
        Ok(Box::new(FakeWebInstance {
            package_name: self.package_name.clone(),
            rows: self.rows.clone(),
        }))
    }
}

#[test]
fn native_boot_requires_registration_and_rejects_injection_duplicates_and_ambiguity() {
    let provider = RustProvider::new("p")
        .sync_row::<(i32,), i32, _>("index.rut", "ping", |(x,)| Ok(x + 1))
        .build()
        .unwrap();
    let row = &provider.rows()[0];
    let input = make_input(vec![demand("p", H1, row)], Vec::new(), vec![decl("p", H1)]);

    // load_native without registrations fails with a precise missing error.
    let err =
        ProviderDriver::load_native(&input, ProviderPolicy::new(), Arc::new(NoExternalFactory))
            .err()
            .expect("missing registration must fail");
    let spec = format!("{H1:016x}");
    assert_refused(
        &err,
        &[
            "missing rust provider registration",
            "package `p`",
            &spec,
            "row count 1",
        ],
    );
    let err = load_native_err(&input, Vec::new());
    assert_refused(
        &err,
        &[
            "missing rust provider registration",
            "package `p`",
            &spec,
            "row count 1",
        ],
    );

    // Registration for a package with no rust declaration is injection.
    let external_only = make_input(Vec::new(), vec![web_record("ext", H2)], Vec::new());
    let injected = RustProvider::new("ext").build().unwrap();
    let err = load_native_err(
        &external_only,
        vec![RustProviderRegistration::bare(injected)],
    );
    assert_refused(&err, &["ext", "injection refused"]);

    let missing_decl = RustProvider::new("ext").build().unwrap();
    let err = load_native_err(
        &external_only,
        vec![RustProviderRegistration::for_hash(H2, missing_decl)],
    );
    assert_refused(&err, &["ext", "injection refused"]);

    // Explicit registration hash that matches no declaration is refused,
    // naming the declared Spec(s) instead of calling a declared package an
    // injection.
    let wrong_hash = RustProvider::new("p").build().unwrap();
    let err = load_native_err(
        &input,
        vec![RustProviderRegistration::for_hash(H2, wrong_hash)],
    );
    assert_refused(
        &err,
        &[
            "package `p`",
            &format!("{H2:016x}"),
            "matches no declared Spec",
            &spec,
            "register with the declared Spec",
        ],
    );
    assert!(
        !err.message.contains("injection refused"),
        "declared package wrong Spec must not read as injection: {}",
        err.message
    );

    // Provider package name at another package's declared Spec names both
    // packages and the declared Spec(s) of the named package.
    let wrong_name = RustProvider::new("other").build().unwrap();
    let err = load_native_err(
        &input,
        vec![RustProviderRegistration::for_hash(H1, wrong_name)],
    );
    assert_refused(
        &err,
        &[
            "other",
            "that Spec belongs to package `p`",
            "package `other` is declared at none",
        ],
    );
    assert!(
        !err.message.contains("injection refused"),
        "swapped Spec must not read as injection: {}",
        err.message
    );

    // Swapping Specs between two declared packages names the owning package
    // and the registering package's own declared Spec.
    let two_packages = make_input(Vec::new(), Vec::new(), vec![decl("p", H1), decl("q", H2)]);
    let err = load_native_err(
        &two_packages,
        vec![RustProviderRegistration::for_hash(
            H2,
            RustProvider::new("p").build().unwrap(),
        )],
    );
    assert_refused(
        &err,
        &[
            "package `p`",
            &format!("{H2:016x}"),
            "that Spec belongs to package `q`",
            &format!("package `p` is declared at {H1:016x}"),
        ],
    );
    assert!(!err.message.contains("injection refused"));

    // Duplicate registration of the same exact Spec is refused.
    let provider_b = RustProvider::new("p").build().unwrap();
    let err = load_native_err(
        &input,
        vec![
            RustProviderRegistration::bare(provider),
            RustProviderRegistration::bare(provider_b),
        ],
    );
    assert_refused(
        &err,
        &["duplicate rust provider registration", "package `p`", &spec],
    );

    // Multiple loaded specs of the same name make a bare registration ambiguous.
    let multi = make_input(Vec::new(), Vec::new(), vec![decl("p", H1), decl("p", H2)]);
    let ambiguous = RustProvider::new("p").build().unwrap();
    let err = load_native_err(&multi, vec![RustProviderRegistration::bare(ambiguous)]);
    assert_refused(
        &err,
        &[
            "ambiguous rust provider registration",
            "package `p`",
            &format!("{H1:016x}"),
            &format!("{H2:016x}"),
        ],
    );
}

#[test]
fn bare_registration_binds_and_sync_row_returns_normalized_result() {
    let provider = RustProvider::new("p")
        .sync_row::<(i32,), i32, _>("index.rut", "ping", |(x,)| Ok(x + 1))
        .build()
        .unwrap();
    let row = &provider.rows()[0];
    let binding_id = host_binding_id(H1, row.row_hash());
    let input = make_input(vec![demand("p", H1, row)], Vec::new(), vec![decl("p", H1)]);
    let mut driver = load_native_ok(&input, vec![RustProviderRegistration::bare(provider)]);

    let token = driver.handle_host_row(binding_id, args_i32(41)).unwrap();
    assert_eq!(driver.host_result_status(token), 0);
    let bytes = read_token(&mut driver, token);
    let (hdr, refs, _) = packet_parts(&bytes);
    assert_eq!(
        RutPacketStatus::from_u32(hdr.status),
        Some(RutPacketStatus::Ok)
    );
    assert!(refs.is_empty());
    assert_eq!(payload_i32(&bytes), 42);
    driver.host_result_release(token).unwrap();
}

#[test]
fn explicit_hash_selection_binds_multi_spec_same_name_providers() {
    let provider_a = RustProvider::new("p")
        .sync_row::<(i32,), i32, _>("index.rut", "ping", |(x,)| Ok(x + 1))
        .build()
        .unwrap();
    let provider_b = RustProvider::new("p")
        .sync_row::<(i32,), i32, _>("index.rut", "ping", |(x,)| Ok(x + 100))
        .build()
        .unwrap();
    let row_a = &provider_a.rows()[0];
    let row_b = &provider_b.rows()[0];
    let binding_a = host_binding_id(H1, row_a.row_hash());
    let binding_b = host_binding_id(H2, row_b.row_hash());
    assert_eq!(row_a.row_hash(), row_b.row_hash());
    assert_ne!(binding_a, binding_b);

    let input = make_input(
        vec![demand("p", H1, row_a), demand("p", H2, row_b)],
        Vec::new(),
        vec![decl("p", H1), decl("p", H2)],
    );
    let mut driver = load_native_ok(
        &input,
        vec![
            RustProviderRegistration::for_hash(H1, provider_a),
            RustProviderRegistration::for_hash(H2, provider_b),
        ],
    );

    let token_a = driver.handle_host_row(binding_a, args_i32(1)).unwrap();
    let bytes_a = read_token(&mut driver, token_a);
    assert_eq!(payload_i32(&bytes_a), 2);
    driver.host_result_release(token_a).unwrap();

    let token_b = driver.handle_host_row(binding_b, args_i32(1)).unwrap();
    let bytes_b = read_token(&mut driver, token_b);
    assert_eq!(payload_i32(&bytes_b), 101);
    driver.host_result_release(token_b).unwrap();
}

#[test]
fn zero_demand_rust_declaration_requires_registration_and_accepts_empty_provider() {
    let input = make_input(Vec::new(), Vec::new(), vec![decl("empty", H1)]);
    let err = load_native_err(&input, Vec::new());
    assert_refused(
        &err,
        &[
            "missing rust provider registration",
            "package `empty`",
            &format!("{H1:016x}"),
            "row count 0",
        ],
    );

    let empty = RustProvider::new("empty").build().unwrap();
    load_native_ok(&input, vec![RustProviderRegistration::bare(empty)]);

    let extra = RustProvider::new("empty")
        .sync_row::<(), (), _>("index.rut", "ping", |()| Ok(()))
        .build()
        .unwrap();
    let extra_hash = format!("{:016x}", extra.rows()[0].row_hash());
    let err = load_native_err(&input, vec![RustProviderRegistration::bare(extra)]);
    assert_refused(
        &err,
        &[
            "extra row",
            "index.rut/ping",
            "package `empty`",
            &extra_hash,
            "type_params 0",
            "is_async false",
        ],
    );
}

#[test]
fn rust_row_mismatch_refusals_name_spec_locator_and_hash() {
    let provider = RustProvider::new("p")
        .sync_row::<(i32,), i32, _>("index.rut", "ping", |(x,)| Ok(x + 1))
        .sync_row::<(i32, i32), i32, _>("net/index.rut", "sum", |(a, b)| Ok(a + b))
        .build()
        .unwrap();
    let ping = &provider.rows()[0];
    let sum = &provider.rows()[1];
    let spec = format!("{H1:016x}");

    // Missing row: the compiled demand has a row the provider lacks.
    let input = make_input(
        vec![demand("p", H1, ping), demand("p", H1, sum)],
        Vec::new(),
        vec![decl("p", H1)],
    );
    let only_ping = RustProvider::new("p")
        .sync_row::<(i32,), i32, _>("index.rut", "ping", |(x,)| Ok(x + 1))
        .build()
        .unwrap();
    let err = load_native_err(&input, vec![RustProviderRegistration::bare(only_ping)]);
    assert_refused(
        &err,
        &[
            "missing row",
            "package `p`",
            &spec,
            "net/index.rut/sum",
            &format!("{:016x}", sum.row_hash()),
            "type_params 0",
            "is_async false",
            "params [int32, int32], ret int32",
        ],
    );

    // Missing and extra rows are collected in one row-set block: every
    // missing demand and every extra provider row is listed with its locator
    // and hash instead of a count-only failure.
    let input_mixed = make_input(
        vec![demand("p", H1, ping), demand("p", H1, sum)],
        Vec::new(),
        vec![decl("p", H1)],
    );
    let err = load_native_err(
        &input_mixed,
        vec![RustProviderRegistration::bare(
            RustProvider::new("p")
                .sync_row::<(i32,), i32, _>("index.rut", "ping", |(x,)| Ok(x + 1))
                .sync_row::<(), (), _>("index.rut", "extra", |()| Ok(()))
                .build()
                .unwrap(),
        )],
    );
    assert_refused(
        &err,
        &[
            "missing/extra rows",
            "missing row",
            "net/index.rut/sum",
            &format!("{:016x}", sum.row_hash()),
            "extra row",
            "index.rut/extra",
        ],
    );

    // Extra row: the provider has an undeclared row.
    let only_ping_input = make_input(vec![demand("p", H1, ping)], Vec::new(), vec![decl("p", H1)]);
    let err = load_native_err(
        &only_ping_input,
        vec![RustProviderRegistration::bare(
            RustProvider::new("p")
                .sync_row::<(i32,), i32, _>("index.rut", "ping", |(x,)| Ok(x + 1))
                .sync_row::<(i32, i32), i32, _>("net/index.rut", "sum", |(a, b)| Ok(a + b))
                .build()
                .unwrap(),
        )],
    );
    assert_refused(
        &err,
        &[
            "extra row",
            "package `p`",
            &spec,
            "net/index.rut/sum",
            &format!("{:016x}", sum.row_hash()),
            "type_params 0",
            "is_async false",
            "params [int32, int32], ret int32",
        ],
    );

    // Shape mismatch: same locator, different parameter/return shapes.
    let wrong_shape = RustProvider::new("p")
        .sync_row::<(i32,), RutStringHandle, _>("index.rut", "ping", |(x,)| {
            Ok(RutStringHandle::from(x.to_string()))
        })
        .build()
        .unwrap();
    let err = load_native_err(
        &only_ping_input,
        vec![RustProviderRegistration::bare(wrong_shape)],
    );
    assert_refused(
        &err,
        &[
            "mismatches compiled demand",
            "index.rut/ping",
            "package `p`",
            &spec,
            &format!("{:016x}", ping.row_hash()),
            "params [int32], ret string",
            "params [int32], ret int32",
        ],
    );

    // Async mismatch: same locator/shapes but sync vs async differs.
    let async_ping = RustProvider::new("p")
        .async_row::<(i32,), i32, _>("index.rut", "ping", |(x,)| {
            Box::new(ReadyFuture::ok(HostValue::Int32(x + 1)))
        })
        .build()
        .unwrap();
    let err = load_native_err(
        &only_ping_input,
        vec![RustProviderRegistration::bare(async_ping)],
    );
    assert_refused(
        &err,
        &[
            "mismatches compiled demand",
            "index.rut/ping",
            "is_async",
            "package `p`",
            &spec,
        ],
    );

    // Duplicate compiled demand row hash is refused one-for-one.
    let mut dup = demand("p", H1, ping);
    dup.binding_id = dup.binding_id.wrapping_add(1);
    let dup_input = make_input(
        vec![demand("p", H1, ping), dup],
        Vec::new(),
        vec![decl("p", H1)],
    );
    let good = RustProvider::new("p")
        .sync_row::<(i32,), i32, _>("index.rut", "ping", |(x,)| Ok(x + 1))
        .build()
        .unwrap();
    let err = load_native_err(&dup_input, vec![RustProviderRegistration::bare(good)]);
    assert_refused(
        &err,
        &[
            "duplicate demand row hash",
            "package `p`",
            &spec,
            "index.rut/ping",
        ],
    );
}

#[test]
fn sync_rows_normalize_ok_trap_and_panic_results() {
    let full_trap = Trap {
        kind: TrapKind::Overflow,
        message: "boom 8".into(),
        site: Some(rut_host::TrapSite {
            module: String::new(),
            span_start: 3,
            span_end: 9,
            line: 0,
            column: 0,
        }),
        frames: vec![rut_host::TrapFrame {
            module: String::new(),
            line: 1,
            column: 2,
        }],
        truncated: true,
    };
    let fail_trap = full_trap.clone();
    let provider = RustProvider::new("p")
        .sync_row::<(i32,), i32, _>("index.rut", "ping", |(x,)| Ok(x + 1))
        .sync_row::<(i32,), i32, _>("index.rut", "fail", move |_| Err(fail_trap.clone()))
        .sync_row::<(i32,), i32, _>("index.rut", "panic", |_| panic!("sync boom"))
        .build()
        .unwrap();
    let rows: Vec<EngineDemand> = provider
        .rows()
        .iter()
        .map(|row| demand("p", H1, row))
        .collect();
    let ping_binding = rows[0].binding_id;
    let fail_binding = rows[1].binding_id;
    let panic_binding = rows[2].binding_id;
    let input = make_input(rows, Vec::new(), vec![decl("p", H1)]);
    let mut driver = load_native_ok(&input, vec![RustProviderRegistration::bare(provider)]);

    let token = driver.handle_host_row(ping_binding, args_i32(41)).unwrap();
    assert_eq!(driver.host_result_status(token), 0);
    assert_eq!(payload_i32(&read_token(&mut driver, token)), 42);
    driver.host_result_release(token).unwrap();

    let token = driver.handle_host_row(fail_binding, args_i32(8)).unwrap();
    assert_eq!(driver.host_result_status(token), 1);
    assert_eq!(failed_trap(&read_token(&mut driver, token)), full_trap);
    driver.host_result_release(token).unwrap();

    let token = driver.handle_host_row(panic_binding, args_i32(1)).unwrap();
    let trap = failed_trap(&read_token(&mut driver, token));
    assert_eq!(trap.kind, TrapKind::Panic);
    assert!(trap.message.contains("sync boom"), "{}", trap.message);
    driver.host_result_release(token).unwrap();
}

#[test]
fn async_rows_eager_poll_settle_and_start_errors_are_host_futures() {
    let provider = RustProvider::new("p")
        .async_row::<(i32,), i32, _>("index.rut", "ready", |(x,)| {
            Box::new(ReadyFuture::ok(HostValue::Int32(x + 1)))
        })
        .async_row::<(i32,), i32, _>("index.rut", "trap", |_| {
            Box::new(ReadyFuture::err(Trap::new(
                TrapKind::DivByZero,
                "future trap",
            )))
        })
        .async_row::<(i32,), i32, _>("index.rut", "cancelled", |_| Box::new(CancelledFuture))
        .async_row::<(i32,), i32, _>("index.rut", "poll_panic", |_| Box::new(PollPanicFuture))
        .async_row::<(i32,), i32, _>("index.rut", "start_panic", |_| panic!("start boom"))
        .build()
        .unwrap();
    let rows: Vec<EngineDemand> = provider
        .rows()
        .iter()
        .map(|row| demand("p", H1, row))
        .collect();
    let bindings: Vec<u32> = rows.iter().map(|row| row.binding_id).collect();
    let input = make_input(rows, Vec::new(), vec![decl("p", H1)]);
    let mut driver = load_native_ok(&input, vec![RustProviderRegistration::bare(provider)]);

    // Ready ok: eager poll settles immediately at mint.
    let handle = driver.handle_host_row(bindings[0], args_i32(4)).unwrap();
    assert_eq!(driver.host_future_status(handle), 1);
    let bytes = read_future(&mut driver, handle);
    assert_eq!(payload_i32(&bytes), 5);
    driver.host_future_release(handle).unwrap();

    // Ready Err(Trap) preserves the trap.
    let handle = driver.handle_host_row(bindings[1], args_i32(1)).unwrap();
    assert_eq!(driver.host_future_status(handle), 2);
    let trap = failed_trap(&read_future(&mut driver, handle));
    assert_eq!(trap.kind, TrapKind::DivByZero);
    assert_eq!(trap.message, "future trap");
    driver.host_future_release(handle).unwrap();

    // Cancelled result maps to CANCELLED host future.
    let handle = driver.handle_host_row(bindings[2], args_i32(1)).unwrap();
    assert_eq!(driver.host_future_status(handle), 3);
    let bytes = read_future(&mut driver, handle);
    let (hdr, refs, payload) = packet_parts(&bytes);
    assert_eq!(
        RutPacketStatus::from_u32(hdr.status),
        Some(RutPacketStatus::Cancelled)
    );
    assert!(refs.is_empty());
    assert!(payload.is_empty());
    driver.host_future_release(handle).unwrap();

    // A panic in poll is confined to a FAILED panic trap future.
    let handle = driver.handle_host_row(bindings[3], args_i32(1)).unwrap();
    assert_eq!(driver.host_future_status(handle), 2);
    let trap = failed_trap(&read_future(&mut driver, handle));
    assert_eq!(trap.kind, TrapKind::Panic);
    assert!(trap.message.contains("poll boom"), "{}", trap.message);
    driver.host_future_release(handle).unwrap();

    // A panic while starting the future is exposed as a failed future, not a
    // driver trap.
    let handle = driver.handle_host_row(bindings[4], args_i32(1)).unwrap();
    assert_eq!(driver.host_future_status(handle), 2);
    let trap = failed_trap(&read_future(&mut driver, handle));
    assert_eq!(trap.kind, TrapKind::Panic);
    assert!(trap.message.contains("start boom"), "{}", trap.message);
    driver.host_future_release(handle).unwrap();
}

#[test]
fn async_pending_wake_cancel_and_unwakeable_handling() {
    let ready = Arc::new(AtomicBool::new(false));
    let polls = Arc::new(AtomicUsize::new(0));
    let cancellations = Arc::new(AtomicUsize::new(0));
    let saved_wake: Arc<Mutex<Option<RustWake>>> = Arc::new(Mutex::new(None));

    let ready_row = ready.clone();
    let polls_row = polls.clone();
    let cancel_row = cancellations.clone();
    let wake_row = saved_wake.clone();
    let cancellations_unwakeable = cancellations.clone();
    let provider = RustProvider::new("p")
        .async_row::<(i32,), i32, _>("index.rut", "gate", move |_| {
            Box::new(GateFuture {
                ready: ready_row.clone(),
                polls: polls_row.clone(),
                cancellations: cancel_row.clone(),
                saved_wake: wake_row.clone(),
                value: 77,
            })
        })
        .async_row::<(i32,), i32, _>("index.rut", "unwakeable", move |_| {
            Box::new(UnwakeableFuture {
                cancellations: cancellations_unwakeable.clone(),
            })
        })
        .build()
        .unwrap();
    let rows: Vec<EngineDemand> = provider
        .rows()
        .iter()
        .map(|row| demand("p", H1, row))
        .collect();
    let gate_binding = rows[0].binding_id;
    let unwakeable_binding = rows[1].binding_id;
    let input = make_input(rows, Vec::new(), vec![decl("p", H1)]);
    let mut driver = load_native_ok(&input, vec![RustProviderRegistration::bare(provider)]);

    // Wakeable pending future: eager poll runs once, inventory marks it
    // wakeable, and a cross-thread wake callback never re-enters the guest.
    let handle = driver.handle_host_row(gate_binding, args_i32(1)).unwrap();
    assert_eq!(driver.host_future_status(handle), 0);
    assert_eq!(polls.load(Ordering::SeqCst), 1);
    assert!(driver.has_wakeable_running());
    assert!(!driver.has_unwakeable_running());
    assert!(driver.poll_host_futures().unwrap().is_empty());

    let wake = saved_wake.lock().unwrap().take().expect("wake stored");
    std::thread::spawn(move || wake()).join().unwrap();
    ready.store(true, Ordering::SeqCst);
    let settles = driver.poll_host_futures().unwrap();
    assert_eq!(settles.len(), 1);
    assert_eq!(settles[0].0, handle);
    assert_eq!(
        RutPacketStatus::from_u32(packet_parts(&settles[0].1).0.status),
        Some(RutPacketStatus::Ok)
    );
    assert_eq!(payload_i32(&settles[0].1), 77);
    assert_eq!(driver.host_future_status(handle), 1);
    driver.host_future_release(handle).unwrap();

    // Pending with wakeable:false has no wake source -> Unwakeable.
    let handle = driver
        .handle_host_row(unwakeable_binding, args_i32(1))
        .unwrap();
    assert_eq!(driver.host_future_status(handle), 0);
    assert!(driver.has_unwakeable_running());
    assert!(!driver.has_wakeable_running());
    assert!(driver.poll_host_futures().unwrap().is_empty());
    driver.host_future_release(handle).unwrap();
    assert_eq!(cancellations.load(Ordering::SeqCst), 1);

    // Cancel calls RustFuture::cancel once; release does not cancel again.
    ready.store(false, Ordering::SeqCst);
    let cancellations_before = cancellations.load(Ordering::SeqCst);
    let handle = driver.handle_host_row(gate_binding, args_i32(1)).unwrap();
    assert_eq!(driver.host_future_status(handle), 0);
    assert_eq!(driver.host_future_cancel(handle).unwrap(), 0);
    assert_eq!(driver.host_future_status(handle), 3);
    assert_eq!(
        cancellations.load(Ordering::SeqCst),
        cancellations_before + 1
    );
    driver.host_future_release(handle).unwrap();
    assert_eq!(
        cancellations.load(Ordering::SeqCst),
        cancellations_before + 1
    );

    // Dropping/releasing a running future also invokes cancel then drops it.
    let handle = driver.handle_host_row(gate_binding, args_i32(1)).unwrap();
    assert_eq!(driver.host_future_status(handle), 0);
    driver.host_future_release(handle).unwrap();
    assert_eq!(
        cancellations.load(Ordering::SeqCst),
        cancellations_before + 2
    );
}

#[test]
fn async_opaque_args_stay_pinned_for_future_lifetime() {
    let drops = Arc::new(AtomicUsize::new(0));
    let cancellations = Arc::new(AtomicUsize::new(0));
    let cancel_row = cancellations.clone();
    let provider = RustProvider::new("p")
        .async_row::<(HostOpaque,), (), _>("index.rut", "hold", move |(opaque,)| {
            Box::new(HoldOpaqueFuture {
                _opaque: opaque,
                cancellations: cancel_row.clone(),
            }) as Box<dyn RustFuture>
        })
        .build()
        .unwrap();
    let row = &provider.rows()[0];
    let binding_id = host_binding_id(H1, row.row_hash());
    let input = make_input(vec![demand("p", H1, row)], Vec::new(), vec![decl("p", H1)]);
    let mut driver = load_native_ok(&input, vec![RustProviderRegistration::bare(provider)]);

    let token = HostOpaque::new(Tracked {
        drops: drops.clone(),
    });
    let handle = token.handle().unwrap();
    // Simulate the guest packet pin held for the async call's arg refs.
    assert_eq!(driver.opaque_retain(handle as i32), 0);
    let fut = driver
        .handle_host_row(binding_id, args_opaque(handle))
        .unwrap();
    assert_eq!(driver.host_future_status(fut), 0);
    drop(token);
    assert_eq!(
        drops.load(Ordering::SeqCst),
        0,
        "arg payload stays pinned while the future is live"
    );

    driver.host_future_release(fut).unwrap();
    assert_eq!(cancellations.load(Ordering::SeqCst), 1);
    assert_eq!(
        drops.load(Ordering::SeqCst),
        1,
        "dropping the future releases the arg pin once"
    );
}

#[test]
fn opaque_crossing_rejects_non_payload_handles() {
    let provider = RustProvider::new("p")
        .sync_row::<(HostOpaque,), i32, _>("index.rut", "get", |(opaque,)| {
            let value = opaque.downcast::<i32>()?;
            Ok(*value)
        })
        .build()
        .unwrap();
    let row = &provider.rows()[0];
    let binding_id = host_binding_id(H1, row.row_hash());
    let input = make_input(vec![demand("p", H1, row)], Vec::new(), vec![decl("p", H1)]);
    let mut driver = load_native_ok(&input, vec![RustProviderRegistration::bare(provider)]);

    // A stale non-nil handle with no Rust-hosted payload faults Invalid at
    // the crossing boundary.
    let token = HostOpaque::new(5_i32);
    let handle = token.handle().unwrap();
    drop(token);
    let err = driver
        .handle_host_row(binding_id, args_opaque(handle))
        .expect_err("stale opaque crossing must fault");
    assert_eq!(err.kind, TrapKind::Invalid);

    // opaque(nil) crosses as handle 0 and a payload read faults Invalid as a
    // normalized FAILED row result.
    let token = driver.handle_host_row(binding_id, args_opaque(0)).unwrap();
    assert_eq!(driver.host_result_status(token), 1);
    let trap = failed_trap(&read_token(&mut driver, token));
    assert_eq!(trap.kind, TrapKind::Invalid);
    driver.host_result_release(token).unwrap();
}

#[test]
fn opaque_results_and_ordered_reset_release_payloads_once() {
    let make_drops = Arc::new(AtomicUsize::new(0));
    let arg_drops = Arc::new(AtomicUsize::new(0));
    let outside_drops = Arc::new(AtomicUsize::new(0));
    let cancellations = Arc::new(AtomicUsize::new(0));

    let make_counter = make_drops.clone();
    let cancel_row = cancellations.clone();
    let provider = RustProvider::new("p")
        .sync_row::<(), HostOpaque, _>("index.rut", "make", move |()| {
            Ok(HostOpaque::new(Tracked {
                drops: make_counter.clone(),
            }))
        })
        .async_row::<(HostOpaque,), (), _>("index.rut", "hold", move |(opaque,)| {
            Box::new(HoldOpaqueFuture {
                _opaque: opaque,
                cancellations: cancel_row.clone(),
            }) as Box<dyn RustFuture>
        })
        .sync_row::<(i32,), i32, _>("index.rut", "ping", |(x,)| Ok(x + 1))
        .build()
        .unwrap();
    let rows: Vec<EngineDemand> = provider
        .rows()
        .iter()
        .map(|row| demand("p", H1, row))
        .collect();
    let make_binding = rows[0].binding_id;
    let hold_binding = rows[1].binding_id;
    let ping_binding = rows[2].binding_id;
    let input = make_input(rows, Vec::new(), vec![decl("p", H1)]);
    let mut driver = load_native_ok(&input, vec![RustProviderRegistration::bare(provider)]);

    // Sync opaque result: normalized packet carries one pinned global ref.
    let token = driver.handle_host_row(make_binding, args_unit()).unwrap();
    let bytes = read_token(&mut driver, token);
    let (hdr, refs, payload) = packet_parts(&bytes);
    assert_eq!(
        RutPacketStatus::from_u32(hdr.status),
        Some(RutPacketStatus::Ok)
    );
    assert_eq!(refs.len(), 1);
    assert_ne!(refs[0], 0);
    assert!(payload.is_empty());
    assert_eq!(make_drops.load(Ordering::SeqCst), 0);
    driver.host_result_release(token).unwrap();

    // Async opaque arg pin lives until reset releases/cancels the future.
    let arg_token = HostOpaque::new(Tracked {
        drops: arg_drops.clone(),
    });
    let arg_handle = arg_token.handle().unwrap();
    assert_eq!(driver.opaque_retain(arg_handle as i32), 0);
    let fut = driver
        .handle_host_row(hold_binding, args_opaque(arg_handle))
        .unwrap();
    assert_eq!(driver.host_future_status(fut), 0);
    drop(arg_token);
    assert_eq!(arg_drops.load(Ordering::SeqCst), 0);

    // A live payload token held outside the driver is dropped once by reset
    // and becomes stale afterwards.
    let outside = HostOpaque::new(Tracked {
        drops: outside_drops.clone(),
    });
    assert_eq!(outside_drops.load(Ordering::SeqCst), 0);

    driver.ordered_reset().unwrap();
    assert_eq!(cancellations.load(Ordering::SeqCst), 1);
    assert_eq!(arg_drops.load(Ordering::SeqCst), 1);
    assert_eq!(make_drops.load(Ordering::SeqCst), 1);
    assert_eq!(outside_drops.load(Ordering::SeqCst), 1);
    assert_eq!(driver.host_future_status(fut), -1);
    assert_eq!(driver.host_result_status(token), -1);
    assert_eq!(outside.handle().unwrap_err().kind, TrapKind::Invalid);
    assert_eq!(
        outside.downcast::<Tracked>().unwrap_err().kind,
        TrapKind::Invalid
    );
    drop(outside);
    assert_eq!(outside_drops.load(Ordering::SeqCst), 1);

    // Registrations persist across reset: rows still work in the new
    // OpaqueTable generation and release freshly minted payloads once.
    let token = driver.handle_host_row(ping_binding, args_i32(10)).unwrap();
    assert_eq!(payload_i32(&read_token(&mut driver, token)), 11);
    driver.host_result_release(token).unwrap();

    let token = driver.handle_host_row(make_binding, args_unit()).unwrap();
    driver.host_result_release(token).unwrap();
    assert_eq!(make_drops.load(Ordering::SeqCst), 2);
}

#[test]
fn browser_ignores_rust_declarations_and_requires_web_wasi() {
    let rust_provider = RustProvider::new("mixed")
        .sync_row::<(), i32, _>("index.rut", "ping", |()| Ok(7))
        .build()
        .unwrap();
    let row = &rust_provider.rows()[0];
    let row_hash = row.row_hash();
    let binding_id = host_binding_id(H1, row_hash);

    // Rust-only demanded package fails browser boot with missing web-wasm.
    let rust_only = make_input(
        vec![demand("mixed", H1, row)],
        Vec::new(),
        vec![decl("mixed", H1)],
    );
    let err = ProviderDriver::load_browser(
        &rust_only,
        ProviderPolicy::new(),
        Arc::new(NoExternalFactory),
    )
    .err()
    .expect("browser must not load rust providers");
    assert_refused(
        &err,
        &["no web-wasm provider", "mixed", &format!("{H1:016x}")],
    );

    // Malformed rust declarations are still refused loudly in browser boot,
    // even with no demands.
    let mut malformed = make_input(Vec::new(), Vec::new(), vec![decl("mixed", H1)]);
    malformed.rust_declarations[0].abi = 2;
    let err = ProviderDriver::load_browser(
        &malformed,
        ProviderPolicy::new(),
        Arc::new(NoExternalFactory),
    )
    .err()
    .expect("malformed rust declaration must fail browser validation");
    assert_refused(&err, &["rust provider declaration", "abi"]);

    // rust + web-wasm: native binds the rust provider, browser binds web-wasm.
    let mixed = make_input(
        vec![demand("mixed", H1, row)],
        vec![web_record("mixed", H1)],
        vec![decl("mixed", H1)],
    );
    let web_factory = FakeWebFactory::one("mixed", row);
    let mut native = load_native_ok(&mixed, vec![RustProviderRegistration::bare(rust_provider)]);
    let token = native.handle_host_row(binding_id, args_unit()).unwrap();
    assert_eq!(payload_i32(&read_token(&mut native, token)), 7);
    native.host_result_release(token).unwrap();

    let mut browser =
        ProviderDriver::load_browser(&mixed, ProviderPolicy::new(), Arc::new(web_factory))
            .expect("browser rust + web-wasm boot");
    let token = browser.handle_host_row(binding_id, args_unit()).unwrap();
    assert_eq!(payload_i32(&read_token(&mut browser, token)), 99);
    browser.host_result_release(token).unwrap();
}

#[test]
fn external_provider_row_set_reports_every_missing_extra_and_mismatch_row() {
    let provider = RustProvider::new("p")
        .sync_row::<(i32,), i32, _>("index.rut", "ping", |(x,)| Ok(x + 1))
        .sync_row::<(i32, i32), i32, _>("net/index.rut", "sum", |(a, b)| Ok(a + b))
        .sync_row::<(), (), _>("index.rut", "extra", |()| Ok(()))
        .build()
        .unwrap();
    let ping = &provider.rows()[0];
    let sum = &provider.rows()[1];
    let extra = &provider.rows()[2];
    let header = format!("provider p spec {H1:016x} kind web-wasm target {WEB_WASM_TARGET}:");

    // Missing and extra rows in one block, with the demand-side locator on
    // the missing line and the descriptor-side hash on the extra line.
    let input = make_input(
        vec![demand("p", H1, ping), demand("p", H1, sum)],
        vec![web_record("p", H1)],
        Vec::new(),
    );
    let err = ProviderDriver::load_browser(
        &input,
        ProviderPolicy::new(),
        Arc::new(FakeWebFactory {
            package_name: "p".into(),
            rows: vec![FakeWebRow::from_row(ping), FakeWebRow::from_row(extra)],
        }),
    )
    .err()
    .expect("row-set mismatch must fail");
    assert_refused(
        &err,
        &[
            &format!("{header} missing/extra rows:"),
            &format!(
                "missing row at net/index.rut/sum (row_hash {:016x}, type_params 0, is_async false, params [int32, int32], ret int32)",
                sum.row_hash()
            ),
            &format!(
                "extra row (row_hash {:016x}, type_params 0, is_async false, params [], ret nil)",
                extra.row_hash()
            ),
        ],
    );

    // Missing-only.
    let input = make_input(
        vec![demand("p", H1, ping), demand("p", H1, sum)],
        vec![web_record("p", H1)],
        Vec::new(),
    );
    let err = ProviderDriver::load_browser(
        &input,
        ProviderPolicy::new(),
        Arc::new(FakeWebFactory::one("p", ping)),
    )
    .err()
    .expect("missing row must fail");
    assert_refused(
        &err,
        &[
            &format!("{header} missing rows:"),
            &format!(
                "missing row at net/index.rut/sum (row_hash {:016x}, type_params 0, is_async false, params [int32, int32], ret int32)",
                sum.row_hash()
            ),
        ],
    );

    // Extra-only.
    let input = make_input(
        vec![demand("p", H1, ping)],
        vec![web_record("p", H1)],
        Vec::new(),
    );
    let err = ProviderDriver::load_browser(
        &input,
        ProviderPolicy::new(),
        Arc::new(FakeWebFactory {
            package_name: "p".into(),
            rows: vec![FakeWebRow::from_row(ping), FakeWebRow::from_row(extra)],
        }),
    )
    .err()
    .expect("extra row must fail");
    assert_refused(
        &err,
        &[
            &format!("{header} extra rows:"),
            &format!(
                "extra row (row_hash {:016x}, type_params 0, is_async false, params [], ret nil)",
                extra.row_hash()
            ),
        ],
    );

    // Shape/async mismatch names the locator, both row hashes and both flags.
    let input = make_input(
        vec![demand("p", H1, ping)],
        vec![web_record("p", H1)],
        Vec::new(),
    );
    let err = ProviderDriver::load_browser(
        &input,
        ProviderPolicy::new(),
        Arc::new(FakeWebFactory {
            package_name: "p".into(),
            rows: vec![FakeWebRow {
                row_hash: ping.row_hash(),
                type_params: ping.type_params(),
                params: ping.params().to_vec(),
                ret: ping.ret(),
                is_async: true,
            }],
        }),
    )
    .err()
    .expect("shape/async mismatch must fail");
    assert_refused(
        &err,
        &[
            &format!("{header} shape/async mismatch at index.rut/ping"),
            &format!(
                "descriptor row_hash {:016x}, type_params 0, is_async true, params [int32], ret int32; demand row_hash {:016x}, type_params 0, is_async false, params [int32], ret int32",
                ping.row_hash(),
                ping.row_hash()
            ),
        ],
    );

    // Duplicate demand row hash is refused before row matching.
    let mut dup = demand("p", H1, ping);
    dup.binding_id = dup.binding_id.wrapping_add(1);
    let input = make_input(
        vec![demand("p", H1, ping), dup],
        vec![web_record("p", H1)],
        Vec::new(),
    );
    let err = ProviderDriver::load_browser(
        &input,
        ProviderPolicy::new(),
        Arc::new(FakeWebFactory::one("p", ping)),
    )
    .err()
    .expect("duplicate demand hash must fail");
    assert_refused(
        &err,
        &[
            &format!("duplicate demand row hash {:016x}", ping.row_hash()),
            &format!("package `p` spec {H1:016x} at index.rut/ping"),
        ],
    );
}

#[test]
fn row_hash_includes_locator_and_generic_shapes_bind_exactly() {
    let provider = RustProvider::new("p")
        .sync_generic::<(u32, i32), i32, _>("net/index.rut", "pick", 1, |(tid, x)| {
            Ok(tid as i32 + x)
        })
        .build()
        .unwrap();
    let row = &provider.rows()[0];
    let expected = rut_abi::provider::row_hash(&RowSpec {
        package_name: "p",
        module_path: "net/index.rut",
        leaf: "pick",
        type_params: 1,
        params: &[
            Shape::elem(rut_abi::shape::TY_UINT32),
            Shape::elem(TY_INT32),
        ],
        ret: Shape::elem(TY_INT32),
        is_async: false,
    });
    assert_eq!(row.row_hash(), expected);
    let binding_id = host_binding_id(H1, row.row_hash());
    let input = make_input(vec![demand("p", H1, row)], Vec::new(), vec![decl("p", H1)]);
    let mut driver = load_native_ok(&input, vec![RustProviderRegistration::bare(provider)]);
    // args: (ty=70, x=7)
    let token = driver
        .handle_host_row(binding_id, args_i32_i32(70, 7))
        .unwrap();
    assert_eq!(payload_i32(&read_token(&mut driver, token)), 77);
    driver.host_result_release(token).unwrap();
}

#[test]
fn array_and_map_rows_round_trip_normalized_packets() {
    let provider = RustProvider::new("p")
        .sync_row::<(RutArrayHandle<i32>,), i32, _>("index.rut", "sum", |(xs,)| Ok(xs.iter().sum()))
        .sync_row::<(), RutMapHandle<RutStringHandle, i32>, _>("index.rut", "scores", |()| {
            Ok(RutMapHandle::from_entries(vec![
                (RutStringHandle::from("a"), 3),
                (RutStringHandle::from("b"), 5),
            ]))
        })
        .sync_row::<(RutMapHandle<RutStringHandle, i32>,), i32, _>("index.rut", "total", |(m,)| {
            Ok(m.iter().map(|(_, v)| v).sum())
        })
        .build()
        .unwrap();
    let sum = &provider.rows()[0];
    let scores = &provider.rows()[1];
    let total = &provider.rows()[2];
    let bind_sum = host_binding_id(H1, sum.row_hash());
    let bind_scores = host_binding_id(H1, scores.row_hash());
    let bind_total = host_binding_id(H1, total.row_hash());
    let input = make_input(
        vec![
            demand("p", H1, sum),
            demand("p", H1, scores),
            demand("p", H1, total),
        ],
        Vec::new(),
        vec![decl("p", H1)],
    );
    let mut driver = load_native_ok(&input, vec![RustProviderRegistration::bare(provider)]);

    // Array argument: len=2, [4, 6] -> 10.
    let mut array_payload = Vec::new();
    array_payload.extend_from_slice(&2u32.to_le_bytes());
    array_payload.extend_from_slice(&4i32.to_le_bytes());
    array_payload.extend_from_slice(&6i32.to_le_bytes());
    let token = driver
        .handle_host_row(bind_sum, packet(RutPacketStatus::Ok, &[], &array_payload))
        .unwrap();
    assert_eq!(payload_i32(&read_token(&mut driver, token)), 10);
    driver.host_result_release(token).unwrap();

    // Map result: len=2, ("a", 3), ("b", 5).
    let token = driver.handle_host_row(bind_scores, args_unit()).unwrap();
    let bytes = read_token(&mut driver, token);
    let (_, refs, out) = packet_parts(&bytes);
    assert!(refs.is_empty());
    let mut at = 0usize;
    let n = u32::from_le_bytes(out[at..at + 4].try_into().unwrap());
    at += 4;
    assert_eq!(n, 2);
    for (key, value) in [("a", 3i32), ("b", 5i32)] {
        let len = u32::from_le_bytes(out[at..at + 4].try_into().unwrap()) as usize;
        at += 4;
        assert_eq!(&out[at..at + len], key.as_bytes());
        at += len;
        assert_eq!(
            i32::from_le_bytes(out[at..at + 4].try_into().unwrap()),
            value
        );
        at += 4;
    }
    assert_eq!(at, out.len());
    driver.host_result_release(token).unwrap();

    // Map argument: len=2, ("x", 7), ("y", 2) -> 9.
    let mut map_payload = Vec::new();
    map_payload.extend_from_slice(&2u32.to_le_bytes());
    for (key, value) in [("x", 7i32), ("y", 2i32)] {
        map_payload.extend_from_slice(&(key.len() as u32).to_le_bytes());
        map_payload.extend_from_slice(key.as_bytes());
        map_payload.extend_from_slice(&value.to_le_bytes());
    }
    let token = driver
        .handle_host_row(bind_total, packet(RutPacketStatus::Ok, &[], &map_payload))
        .unwrap();
    assert_eq!(payload_i32(&read_token(&mut driver, token)), 9);
    driver.host_result_release(token).unwrap();
}
