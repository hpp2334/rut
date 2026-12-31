//! Provider ABI v1 driver: selection/policy/descriptor-row binding,
//! result-block normalization/copy/free, sync result tokens, host-future
//! records (eager first poll, poll/cancel barriers), opaque translation and
//! ordered reset/recreate.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use rut_abi::capabilities::Capability;
use rut_abi::packet::{
    encode_trap_packet, ProviderResultStatus, RutPacketStatus, TrapFrameRef, TrapKind, TrapSiteRef,
    MAX_ENCODED_TRAP_PACKET_BYTES,
};
use rut_abi::provider::{ProviderKind, ABI_VERSION};
use rut_abi::refs::{RutArrayHandle, RutBytesHandle, RutMapHandle};

use crate::codec::{
    build_packet, decode_normalized_payload, decode_provider_payload, encode_normalized_payload,
    encode_provider_payload, host_values_to_pvals, parse_owned_packet, pval_single_to_host_value,
    trap_from_packet_bytes, trap_packet_bytes, PVal,
};
use crate::opaque::OpaqueTable;
use crate::policy::ProviderPolicy;
use crate::rust::{
    cancel_future, poll_future, RustFuture, RustPoll, RustProvider, RustRow, RustWake,
};
use crate::sha256::sha256;
use crate::value::{HostOpaque, HostValue};
use crate::{DriveOutcome, EngineDemand, EngineInput, ProviderRecord, RustProviderDecl, Trap};

/// One explicit wake source registered on a running host-future record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WakeSource {
    /// Native provider registered a fut_id via its wake vtable.
    NativeWake,
    /// Web-wasm provider registered a fut_id via `rut:provider_api.wake`.
    WebWake,
    /// Web-wasm provider has a pending browser fetch id for this future.
    BrowserFetch(i32),
    /// Timer-backed wake source.
    Timer,
    /// In-process Rust provider future signalled its `RustWake` callback.
    Rust,
    /// WASI 0.3 component provider worker completed a `call-async` task and
    /// signalled the engine.
    WasiComponent,
}

/// One explicit embedder registration of an in-process Rust host provider for
/// the native engine boot join. `package_hash: None` is a bare registration
/// selected by the provider/package name; `Some(hash)` selects that exact
/// package `Spec` hash (required when multiple loaded specs share a name).
pub struct RustProviderRegistration {
    pub package_hash: Option<u64>,
    pub provider: RustProvider,
}

impl RustProviderRegistration {
    /// Register a Rust provider by package name (ambiguous if the input
    /// carries multiple loaded specs for that name).
    pub fn bare(provider: RustProvider) -> RustProviderRegistration {
        RustProviderRegistration {
            package_hash: None,
            provider,
        }
    }

    /// Register a Rust provider for the exact package `Spec` hash.
    pub fn for_hash(package_hash: u64, provider: RustProvider) -> RustProviderRegistration {
        RustProviderRegistration {
            package_hash: Some(package_hash),
            provider,
        }
    }
}

/// Normalized provider outcome returned across the host seam: a status
/// code (`ProviderResultStatus`), provider-local opaque refs and the
/// payload bytes. Core-ABI adapters decode/free their raw result block into
/// this shape and the component adapter returns canonical-ABI values
/// directly.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderOutcome {
    pub status: u32,
    pub refs: Vec<u32>,
    pub payload: Vec<u8>,
}

/// Async start outcome: registered/running or immediate startup failure.
#[derive(Clone, Debug)]
pub enum ProviderAsyncStart {
    Registered,
    StartupFailed(String),
}

/// Async poll outcome.
#[derive(Clone, Debug)]
pub enum ProviderAsyncPoll {
    Pending,
    Ready(ProviderOutcome),
}

/// One provider instance adapter instantiated by an engine in its own store.
/// Adapters own their artifact-specific decoding/freeing (core-ABI result
/// blocks, component canonical-ABI values) and return the normalized
/// [`ProviderOutcome`] shape.
pub trait ProviderInstance {
    fn call(&mut self, row_hash: u64, args: &[u8]) -> Result<ProviderOutcome, Trap>;
    fn call_async(
        &mut self,
        row_hash: u64,
        args: &[u8],
        fut_id: u32,
    ) -> Result<ProviderAsyncStart, Trap>;
    fn poll_async(&mut self, fut_id: u32) -> Result<ProviderAsyncPoll, Trap>;
    fn cancel_async(&mut self, fut_id: u32) -> Result<(), Trap>;
    fn opaque_drop(&mut self, local: u32) -> Result<(), Trap>;
    fn describe(&mut self) -> Result<Vec<u8>, Trap>;
    fn reset(&mut self) -> Result<(), Trap>;
    /// Drain provider wake notifications (generation-tagged fut ids).
    fn take_wakes(&mut self) -> Vec<u32> {
        Vec::new()
    }
    /// Explicit wake sources currently registered for `fut_id` (per-record).
    fn future_wake_sources(&mut self, fut_id: u32) -> Vec<WakeSource> {
        let _ = fut_id;
        Vec::new()
    }
}

/// Selected provider record + allowed capabilities handed to a factory.
#[derive(Clone, Debug)]
pub struct ProviderLoadInfo {
    pub record: ProviderRecord,
    pub allowed_capabilities: Vec<Capability>,
}

/// Engine-specific provider instance factory (instantiate/load/validate).
pub trait ProviderFactory {
    fn create(&self, info: &ProviderLoadInfo) -> Result<Box<dyn ProviderInstance>, Trap>;
}

/// The direct `HostValue` call boundary of one in-process Rust provider
/// instance (no provider packet wire): same role as [`ProviderInstance`] for
/// external wasi/native/web-wasm artifacts.
struct RustProviderInstance {
    provider: RustProvider,
    futures: BTreeMap<u32, RustFutureSlot>,
    wakes: Arc<Mutex<Vec<u32>>>,
}

struct RustFutureSlot {
    future: Box<dyn RustFuture>,
    wakeable: bool,
}

enum RustCallOutcome {
    Value(HostValue),
    Failed(Trap),
}

enum RustAsyncStart {
    Registered,
    Failed(Trap),
}

enum RustPollOutcome {
    Pending,
    Ready(Result<HostValue, Trap>),
    Cancelled,
}

impl RustProviderInstance {
    fn new(provider: RustProvider) -> RustProviderInstance {
        RustProviderInstance {
            provider,
            futures: BTreeMap::new(),
            wakes: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn row(&self, row_hash: u64) -> Result<&crate::rust::RustRow, Trap> {
        self.provider
            .rows()
            .iter()
            .find(|row| row.row_hash() == row_hash)
            .ok_or_else(|| {
                protocol(format!(
                    "rust provider {} has no row hash {row_hash:016x}",
                    self.provider.package_name()
                ))
            })
    }

    fn call(&mut self, row_hash: u64, args: Vec<HostValue>) -> Result<RustCallOutcome, Trap> {
        let result = self.row(row_hash)?.call(args);
        Ok(match result {
            Ok(value) => RustCallOutcome::Value(value),
            Err(trap) => RustCallOutcome::Failed(trap),
        })
    }

    fn call_async(
        &mut self,
        row_hash: u64,
        args: Vec<HostValue>,
        fut_id: u32,
    ) -> Result<RustAsyncStart, Trap> {
        let started = self.row(row_hash)?.start(args);
        match started {
            Ok(future) => {
                self.futures.insert(
                    fut_id,
                    RustFutureSlot {
                        future,
                        wakeable: false,
                    },
                );
                Ok(RustAsyncStart::Registered)
            }
            Err(trap) => Ok(RustAsyncStart::Failed(trap)),
        }
    }

    fn wake_callback(&self, fut_id: u32) -> RustWake {
        let wakes = self.wakes.clone();
        Arc::new(move || {
            let mut queue = wakes.lock().unwrap();
            if !queue.contains(&fut_id) {
                queue.push(fut_id);
            }
        })
    }

    fn poll_async(&mut self, fut_id: u32) -> Result<RustPollOutcome, Trap> {
        let Some(mut slot) = self.futures.remove(&fut_id) else {
            return Err(protocol(format!(
                "rust provider {} polled unknown future {fut_id}",
                self.provider.package_name()
            )));
        };
        let wake = self.wake_callback(fut_id);
        match poll_future(slot.future.as_mut(), &wake) {
            RustPoll::Pending { wakeable } => {
                slot.wakeable = wakeable;
                self.futures.insert(fut_id, slot);
                Ok(RustPollOutcome::Pending)
            }
            RustPoll::Ready(result) => Ok(RustPollOutcome::Ready(result)),
            RustPoll::Cancelled => Ok(RustPollOutcome::Cancelled),
        }
    }

    fn cancel_async(&mut self, fut_id: u32) -> Result<(), Trap> {
        let result = if let Some(mut slot) = self.futures.remove(&fut_id) {
            cancel_future(slot.future.as_mut())
        } else {
            Ok(())
        };
        self.wakes.lock().unwrap().retain(|&id| id != fut_id);
        result
    }

    fn reset(&mut self) -> Result<(), Trap> {
        let mut first_err: Option<Trap> = None;
        let slots = std::mem::take(&mut self.futures);
        for (_, mut slot) in slots {
            if let Err(trap) = cancel_future(slot.future.as_mut()) {
                if first_err.is_none() {
                    first_err = Some(trap);
                }
            }
        }
        self.wakes.lock().unwrap().clear();
        match first_err {
            Some(trap) => Err(trap),
            None => Ok(()),
        }
    }

    fn take_wakes(&mut self) -> Vec<u32> {
        std::mem::take(&mut *self.wakes.lock().unwrap())
    }

    fn future_wake_sources(&self, fut_id: u32) -> Vec<WakeSource> {
        if self.futures.get(&fut_id).is_some_and(|slot| slot.wakeable) {
            vec![WakeSource::Rust]
        } else {
            Vec::new()
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Flavor {
    Native,
    Browser,
}

#[derive(Clone, Debug)]
struct DescriptorRowOwned {
    row_hash: u64,
    type_params: u32,
    params_bytes: Vec<u8>,
    ret_bytes: Vec<u8>,
    is_async: bool,
}

fn protocol(msg: impl Into<String>) -> Trap {
    Trap::new(TrapKind::ProviderProtocol, msg)
}

fn reset_required(msg: impl Into<String>) -> Trap {
    Trap::new(TrapKind::ProviderResetRequired, msg)
}

/// Encode a full [`Trap`] (kind, message, span and trace frames) as the one
/// bounded trap-packet schema, preserving an explicit truncated flag.
fn trap_packet_of(trap: &Trap) -> Vec<u8> {
    let site = trap.site.as_ref().map(|s| TrapSiteRef {
        module: s.module.as_bytes(),
        span_start: s.span_start,
        span_end: s.span_end,
        line: s.line,
        col: s.col,
    });
    let frames: Vec<TrapFrameRef<'_>> = trap
        .frames
        .iter()
        .map(|f| TrapFrameRef {
            module: f.module.as_bytes(),
            line: f.line,
            col: f.col,
        })
        .collect();
    let mut buf = vec![0u8; MAX_ENCODED_TRAP_PACKET_BYTES];
    let (n, _) = encode_trap_packet(
        trap.kind.as_u32(),
        site,
        trap.message.as_bytes(),
        &frames,
        trap.truncated,
        &mut buf,
    )
    .unwrap_or((0, false));
    buf.truncate(n);
    buf
}

fn validate_host_value_opaque(value: &HostValue) -> Result<(), Trap> {
    match value {
        HostValue::Opaque(opaque) => opaque.assert_current(),
        HostValue::Array(items) => {
            for item in items.iter() {
                validate_host_value_opaque(&item)?;
            }
            Ok(())
        }
        HostValue::Tuple(items) => {
            for item in items {
                validate_host_value_opaque(item)?;
            }
            Ok(())
        }
        HostValue::Map(entries) => {
            for (key, value) in entries.iter() {
                validate_host_value_opaque(&key)?;
                validate_host_value_opaque(&value)?;
            }
            Ok(())
        }
        HostValue::Option(Some(inner)) => validate_host_value_opaque(inner),
        _ => Ok(()),
    }
}

fn encode_shape_list(shapes: &[rut_abi::shape::Shape]) -> Vec<u8> {
    let mut out = Vec::new();
    for s in shapes {
        let (b, n) = s.to_bytes();
        out.extend_from_slice(&b[..n]);
    }
    out
}

fn format_shape_list(shapes: &[rut_abi::shape::Shape]) -> String {
    let mut out = String::from("[");
    for (i, shape) in shapes.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        out.push_str(&shape.to_string());
    }
    out.push(']');
    out
}

fn shape_bytes_end(bytes: &[u8], at: &mut usize, depth: usize) -> Option<()> {
    if depth > rut_abi::shape::SHAPE_CAP {
        return None;
    }
    let tag = *bytes.get(*at)?;
    *at += 1;
    match tag {
        0 => {
            let end = (*at).checked_add(4)?;
            bytes.get(*at..end)?;
            *at = end;
            Some(())
        }
        1 | 2 | 4 => shape_bytes_end(bytes, at, depth + 1),
        5 => {
            shape_bytes_end(bytes, at, depth + 1)?;
            shape_bytes_end(bytes, at, depth + 1)
        }
        3 => {
            let count = *bytes.get(*at)?;
            *at += 1;
            if count == 0 {
                return None;
            }
            for _ in 0..count {
                shape_bytes_end(bytes, at, depth + 1)?;
            }
            Some(())
        }
        _ => None,
    }
}

fn decode_shape(bytes: &[u8]) -> Option<rut_abi::shape::Shape> {
    let mut at = 0usize;
    shape_bytes_end(bytes, &mut at, 0)?;
    if at != bytes.len() {
        return None;
    }
    rut_abi::shape::Shape::from_bytes(bytes)
}

fn decode_shape_list(bytes: &[u8]) -> Option<Vec<rut_abi::shape::Shape>> {
    let mut shapes = Vec::new();
    let mut at = 0usize;
    while at < bytes.len() {
        let start = at;
        shape_bytes_end(bytes, &mut at, 0)?;
        shapes.push(rut_abi::shape::Shape::from_bytes(&bytes[start..at])?);
    }
    Some(shapes)
}

fn format_descriptor_params_ret(params_bytes: &[u8], ret_bytes: &[u8]) -> String {
    let params = decode_shape_list(params_bytes)
        .map(|shapes| format_shape_list(&shapes))
        .unwrap_or_else(|| "[<bad shape>]".to_owned());
    let ret = decode_shape(ret_bytes)
        .map(|shape| shape.to_string())
        .unwrap_or_else(|| "<bad shape>".to_owned());
    format!("params {params}, ret {ret}")
}

fn parse_descriptor(payload: &[u8]) -> Result<(String, Vec<DescriptorRowOwned>), Trap> {
    let mut at = 0usize;
    let take = |at: &mut usize, n: usize| -> Result<&[u8], Trap> {
        let end = at
            .checked_add(n)
            .ok_or_else(|| protocol("descriptor length overflow"))?;
        let s = payload
            .get(*at..end)
            .ok_or_else(|| protocol("truncated descriptor"))?;
        *at = end;
        Ok(s)
    };
    let u32_at = |at: &mut usize| -> Result<u32, Trap> {
        let s = take(at, 4)?;
        Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    };
    let u64_at = |at: &mut usize| -> Result<u64, Trap> {
        let s = take(at, 8)?;
        Ok(u64::from_le_bytes([
            s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7],
        ]))
    };
    let version = u32_at(&mut at)?;
    if version != 1 {
        return Err(protocol(format!(
            "unsupported provider descriptor version {version}"
        )));
    }
    let pkg_len = u32_at(&mut at)? as usize;
    let pkg = String::from_utf8(take(&mut at, pkg_len)?.to_vec())
        .map_err(|_| protocol("invalid utf-8 package name in descriptor"))?;
    let row_count = u32_at(&mut at)? as usize;
    const MIN_DESCRIPTOR_ROW_BYTES: usize = 8 + 4 + 4 + 4 + 1;
    let remaining = payload.len().saturating_sub(at);
    let min_row_bytes = row_count
        .checked_mul(MIN_DESCRIPTOR_ROW_BYTES)
        .ok_or_else(|| protocol("descriptor row count overflow"))?;
    if min_row_bytes > remaining {
        return Err(protocol("descriptor row count exceeds payload length"));
    }
    let mut rows = Vec::with_capacity(row_count);
    for _ in 0..row_count {
        let row_hash = u64_at(&mut at)?;
        let type_params = u32_at(&mut at)?;
        let params_len = u32_at(&mut at)? as usize;
        let params_bytes = take(&mut at, params_len)?.to_vec();
        let ret_len = u32_at(&mut at)? as usize;
        let ret_bytes = take(&mut at, ret_len)?.to_vec();
        let is_async = match take(&mut at, 1)?[0] {
            0 => false,
            1 => true,
            _ => return Err(protocol("invalid is_async byte in descriptor")),
        };
        rows.push(DescriptorRowOwned {
            row_hash,
            type_params,
            params_bytes,
            ret_bytes,
            is_async,
        });
    }
    if at != payload.len() {
        return Err(protocol("trailing bytes in provider descriptor"));
    }
    Ok((pkg, rows))
}

fn validate_record_metadata(record: &ProviderRecord) -> Result<(), Trap> {
    if record.kind == ProviderKind::Rust {
        return Err(protocol(format!(
            "provider {} kind rust is an in-process declaration, not an artifact record",
            record.package_name
        )));
    }
    if !record.kind.accepts_target(&record.target) {
        return Err(protocol(format!(
            "provider {} target {} is not valid for kind {}",
            record.package_name,
            record.target,
            record.kind.name()
        )));
    }
    if record.abi != ABI_VERSION {
        return Err(protocol(format!(
            "provider {} abi {} (want {ABI_VERSION})",
            record.package_name, record.abi
        )));
    }
    if record.artifact_path.starts_with('/') || record.artifact_path.split('/').any(|s| s == "..") {
        return Err(protocol(format!(
            "provider {} artifact path is not package-relative canonical: {}",
            record.package_name, record.artifact_path
        )));
    }
    let channel_prefix = match record.kind {
        ProviderKind::Native => format!("host/native/{}/", record.target),
        ProviderKind::Wasi => format!("{}/", ProviderKind::Wasi.artifact_channel()),
        ProviderKind::WebWasm => format!("{}/", ProviderKind::WebWasm.artifact_channel()),
        ProviderKind::Rust => String::new(),
    };
    if !record.artifact_path.starts_with(&channel_prefix)
        || record.artifact_path.len() <= channel_prefix.len()
    {
        return Err(protocol(format!(
            "provider {} artifact {} is outside its channel directory {}",
            record.package_name, record.artifact_path, channel_prefix
        )));
    }
    if record.kind == ProviderKind::Native && !record.imports.is_empty() {
        return Err(protocol(format!(
            "native provider {} must not declare imports",
            record.package_name
        )));
    }
    let mut seen = Vec::new();
    for name in &record.imports {
        let cap = Capability::from_name(name).ok_or_else(|| {
            protocol(format!(
                "provider {} declares unknown capability {name}",
                record.package_name
            ))
        })?;
        let ok_kind = match record.kind {
            ProviderKind::Wasi => cap.is_wasi(),
            ProviderKind::WebWasm => cap.is_browser(),
            ProviderKind::Native | ProviderKind::Rust => false,
        };
        if !ok_kind {
            return Err(protocol(format!(
                "provider {} kind {} cannot declare capability {name}",
                record.package_name,
                record.kind.name()
            )));
        }
        if seen.contains(&cap) {
            return Err(protocol(format!(
                "provider {} duplicate capability {name}",
                record.package_name
            )));
        }
        seen.push(cap);
    }
    Ok(())
}

#[derive(Clone)]
struct Selected {
    info: ProviderLoadInfo,
}

fn select_records(
    input: &EngineInput,
    policy: &ProviderPolicy,
    flavor: Flavor,
) -> Result<Vec<Selected>, Trap> {
    let records = &input.providers;
    // Basic manifest row validation applies to every declared row,
    // independent of host selection.
    for (i, r) in records.iter().enumerate() {
        validate_record_metadata(r)?;
        for prev in &records[..i] {
            if prev.package_name == r.package_name
                && prev.package_hash == r.package_hash
                && prev.kind == r.kind
                && prev.target == r.target
            {
                return Err(protocol(format!(
                    "duplicate provider row {} kind {} target {}",
                    r.package_name,
                    r.kind.name(),
                    r.target
                )));
            }
        }
    }
    policy.validate_entries(records)?;

    // Validate demands and group by exact package/spec.
    let mut seen_binding = Vec::new();
    let mut groups: Vec<(String, u64, Vec<EngineDemand>)> = Vec::new();
    for d in &input.demands {
        if seen_binding.contains(&d.binding_id) {
            return Err(protocol(format!(
                "duplicate host binding id {:08x} for {}/{}",
                d.binding_id, d.package_name, d.leaf
            )));
        }
        seen_binding.push(d.binding_id);
        if d.ret.is_future() {
            return Err(protocol(format!(
                "demand {}/{} ret must be answer-only inner T, not Future",
                d.package_name, d.leaf
            )));
        }
        if let Some((_, _, ds)) = groups
            .iter_mut()
            .find(|(n, h, _)| *n == d.package_name && *h == d.package_hash)
        {
            ds.push(d.clone());
        } else {
            groups.push((d.package_name.clone(), d.package_hash, vec![d.clone()]));
        }
    }

    let rust_served = |name: &str, hash: u64| {
        flavor == Flavor::Native
            && input
                .rust_declarations
                .iter()
                .any(|d| d.package_name == name && d.package_hash == hash)
    };
    let mut selected = Vec::new();
    for (package_name, package_hash, _demands) in groups {
        if rust_served(&package_name, package_hash) {
            continue;
        }
        let candidates: Vec<&ProviderRecord> = records
            .iter()
            .filter(|r| r.package_name == package_name && r.package_hash == package_hash)
            .collect();
        let pick: Option<&ProviderRecord> = match flavor {
            Flavor::Native => {
                // WASI 0.3 components serve both sync and async rows.
                let wasi = candidates.iter().copied().find(|r| {
                    r.kind == ProviderKind::Wasi && r.target == rut_abi::provider::WASI_TARGET
                });
                if let Some(w) = wasi {
                    Some(w)
                } else {
                    let natives: Vec<&ProviderRecord> = candidates
                        .iter()
                        .copied()
                        .filter(|r| r.kind == ProviderKind::Native)
                        .collect();
                    if natives.is_empty() {
                        return Err(protocol(format!(
                            "no provider selected for demanded package {package_name} spec {package_hash:016x}"
                        )));
                    }
                    let matching_target: Vec<&ProviderRecord> = natives
                        .into_iter()
                        .filter(|r| r.target == crate::host_target_triple())
                        .collect();
                    if matching_target.is_empty() {
                        return Err(protocol(format!(
                            "no native provider for host target {} for package {package_name} spec {package_hash:016x}",
                            crate::host_target_triple()
                        )));
                    }
                    let allowed: Vec<&ProviderRecord> = matching_target
                        .into_iter()
                        .filter(|r| {
                            policy.native_allowed(
                                &r.package_name,
                                r.package_hash,
                                r.artifact_sha256,
                            )
                        })
                        .collect();
                    if allowed.is_empty() {
                        return Err(protocol(format!(
                            "native provider for package {package_name} spec {package_hash:016x} is not allowlisted by policy"
                        )));
                    }
                    Some(allowed[0])
                }
            }
            Flavor::Browser => {
                let web: Vec<&ProviderRecord> = candidates
                    .iter()
                    .copied()
                    .filter(|r| {
                        r.kind == ProviderKind::WebWasm
                            && r.target == rut_abi::provider::WEB_WASM_TARGET
                    })
                    .collect();
                if web.is_empty() {
                    return Err(protocol(format!(
                        "no web-wasm provider for demanded package {package_name} spec {package_hash:016x}"
                    )));
                }
                Some(web[0])
            }
        };
        let record = pick.ok_or_else(|| protocol("internal provider selection miss"))?;
        let digest = sha256(&record.artifact_bytes);
        if digest != record.artifact_sha256 {
            return Err(protocol(format!(
                "provider {} kind {} target {} artifact sha256 mismatch",
                record.package_name,
                record.kind.name(),
                record.target
            )));
        }
        let mut allowed_capabilities = Vec::new();
        for name in &record.imports {
            let cap = Capability::from_name(name)
                .ok_or_else(|| protocol(format!("unknown capability {name}")))?;
            let granted = match record.kind {
                ProviderKind::Wasi => policy.wasi_granted(&package_name, package_hash, cap),
                ProviderKind::WebWasm => policy.browser_granted(cap),
                ProviderKind::Native | ProviderKind::Rust => false,
            };
            if !granted {
                return Err(protocol(format!(
                    "provider {package_name} spec {package_hash:016x} kind {} capability {} denied by policy",
                    record.kind.name(),
                    cap.name()
                )));
            }
            allowed_capabilities.push(cap);
        }
        selected.push(Selected {
            info: ProviderLoadInfo {
                record: record.clone(),
                allowed_capabilities,
            },
        });
    }
    Ok(selected)
}

struct RustJoinEntry {
    provider: RustProvider,
    demands: Vec<EngineDemand>,
}

fn loaded_package_hashes(input: &EngineInput, package_name: &str) -> Vec<u64> {
    let mut specs = Vec::new();
    let mut push = |hash: u64| {
        if !specs.contains(&hash) {
            specs.push(hash);
        }
    };
    for decl in &input.rust_declarations {
        if decl.package_name == package_name {
            push(decl.package_hash);
        }
    }
    for record in &input.providers {
        if record.package_name == package_name {
            push(record.package_hash);
        }
    }
    for demand in &input.demands {
        if demand.package_name == package_name {
            push(demand.package_hash);
        }
    }
    specs.sort_unstable();
    specs
}

fn declared_spec_list(decls: &[RustProviderDecl], package_name: &str) -> String {
    let mut specs: Vec<u64> = decls
        .iter()
        .filter(|decl| decl.package_name == package_name)
        .map(|decl| decl.package_hash)
        .collect();
    specs.sort_unstable();
    specs.dedup();
    if specs.is_empty() {
        "none".to_owned()
    } else {
        specs
            .iter()
            .map(|hash| format!("{hash:016x}"))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

fn shape_bytes_equal(a: rut_abi::shape::Shape, b: rut_abi::shape::Shape) -> bool {
    let (abuf, an) = a.to_bytes();
    let (bbuf, bn) = b.to_bytes();
    abuf[..an] == bbuf[..bn]
}

fn validate_rust_rows(
    decl: &RustProviderDecl,
    provider: &RustProvider,
    demands: &[EngineDemand],
) -> Result<(), Trap> {
    let package = &decl.package_name;
    let spec = decl.package_hash;
    if provider.package_name() != package.as_str() {
        return Err(protocol(format!(
            "rust provider package `{}` does not match package `{package}` spec {spec:016x}",
            provider.package_name()
        )));
    }
    let rows = provider.rows();
    let mut seen_provider_hashes = Vec::new();
    for row in rows {
        if seen_provider_hashes.contains(&row.row_hash()) {
            return Err(protocol(format!(
                "duplicate rust provider row hash {:016x} for package `{package}` spec {spec:016x} at {}/{}",
                row.row_hash(),
                row.module_path(),
                row.leaf()
            )));
        }
        seen_provider_hashes.push(row.row_hash());
    }
    let mut seen_bindings = Vec::new();
    let mut seen_hashes = Vec::new();
    let mut seen_locators: Vec<(&str, &str)> = Vec::new();
    for demand in demands {
        if seen_bindings.contains(&demand.binding_id) {
            return Err(protocol(format!(
                "duplicate demand binding id {:08x} for package `{package}` spec {spec:016x}",
                demand.binding_id
            )));
        }
        seen_bindings.push(demand.binding_id);
        if seen_hashes.contains(&demand.row_hash) {
            return Err(protocol(format!(
                "duplicate demand row hash {:016x} for package `{package}` spec {spec:016x} at {}/{}",
                demand.row_hash, demand.module_path, demand.leaf
            )));
        }
        seen_hashes.push(demand.row_hash);
        let locator = (demand.module_path.as_str(), demand.leaf.as_str());
        if seen_locators.contains(&locator) {
            return Err(protocol(format!(
                "duplicate demand row at {}/{} for package `{package}` spec {spec:016x}",
                demand.module_path, demand.leaf
            )));
        }
        seen_locators.push(locator);
    }
    let mut matched_rows = vec![false; rows.len()];
    let mut missing: Vec<&EngineDemand> = Vec::new();
    let mut demand_row: Vec<Option<usize>> = Vec::with_capacity(demands.len());
    for demand in demands {
        let found = (0..rows.len()).find(|&idx| {
            !matched_rows[idx]
                && rows[idx].module_path() == demand.module_path
                && rows[idx].leaf() == demand.leaf
        });
        match found {
            Some(row_idx) => {
                matched_rows[row_idx] = true;
                demand_row.push(Some(row_idx));
            }
            None => {
                demand_row.push(None);
                missing.push(demand);
            }
        }
    }
    let extra: Vec<&RustRow> = rows
        .iter()
        .enumerate()
        .filter(|(row_idx, _)| !matched_rows[*row_idx])
        .map(|(_, row)| row)
        .collect();
    if !missing.is_empty() || !extra.is_empty() {
        let problem = match (missing.is_empty(), extra.is_empty()) {
            (false, true) => "missing",
            (true, false) => "extra",
            _ => "missing/extra",
        };
        let mut message =
            format!("rust provider for package `{package}` spec {spec:016x}: {problem} rows:");
        for demand in &missing {
            message.push_str(&format!(
                "\nmissing row for package `{package}` spec {spec:016x} at {}/{} \
                 (row_hash {:016x}, type_params {}, is_async {}, params {}, ret {})",
                demand.module_path,
                demand.leaf,
                demand.row_hash,
                demand.type_params,
                demand.is_async,
                format_shape_list(&demand.params),
                demand.ret
            ));
        }
        for row in &extra {
            message.push_str(&format!(
                "\nextra row at {}/{} (row_hash {:016x}, type_params {}, is_async {}, params {}, ret {})",
                row.module_path(),
                row.leaf(),
                row.row_hash(),
                row.type_params(),
                row.is_async(),
                format_shape_list(row.params()),
                row.ret()
            ));
        }
        return Err(protocol(message));
    }
    for (pos, demand) in demands.iter().enumerate() {
        let row_idx = demand_row[pos].expect("paired above");
        let row = &rows[row_idx];
        let matches = row.row_hash() == demand.row_hash
            && row.type_params() == demand.type_params
            && row.is_async() == demand.is_async
            && encode_shape_list(row.params()) == encode_shape_list(&demand.params)
            && shape_bytes_equal(row.ret(), demand.ret);
        if !matches {
            return Err(protocol(format!(
                "rust provider row `{}/{}` for package `{package}` spec {spec:016x} mismatches \
                 compiled demand (row_hash/shape/async): provider row_hash {:016x}, type_params {}, \
                 is_async {}, params {}, ret {}; demand row_hash {:016x}, type_params {}, \
                 is_async {}, params {}, ret {}",
                demand.module_path,
                demand.leaf,
                row.row_hash(),
                row.type_params(),
                row.is_async(),
                format_shape_list(row.params()),
                row.ret(),
                demand.row_hash,
                demand.type_params,
                demand.is_async,
                format_shape_list(&demand.params),
                demand.ret
            )));
        }
    }
    Ok(())
}

fn build_rust_join(
    input: &EngineInput,
    registrations: Vec<RustProviderRegistration>,
) -> Result<Vec<RustJoinEntry>, Trap> {
    let decls = &input.rust_declarations;
    let mut resolved: Vec<Option<RustProvider>> = (0..decls.len()).map(|_| None).collect();
    for registration in registrations {
        let RustProviderRegistration {
            package_hash,
            provider,
        } = registration;
        let name = provider.package_name().to_owned();
        let decl_idx = match package_hash {
            Some(hash) => {
                if let Some(idx) = decls
                    .iter()
                    .position(|decl| decl.package_name == name && decl.package_hash == hash)
                {
                    idx
                } else if let Some(other) = decls
                    .iter()
                    .find(|decl| decl.package_name != name && decl.package_hash == hash)
                {
                    let declared = declared_spec_list(decls, &name);
                    return Err(protocol(format!(
                        "rust provider registration for package `{name}` spec {hash:016x}: that \
                         Spec belongs to package `{}`; package `{name}` is declared at {declared}",
                        other.package_name
                    )));
                } else if decls.iter().any(|decl| decl.package_name == name) {
                    let declared = declared_spec_list(decls, &name);
                    return Err(protocol(format!(
                        "rust provider registration for package `{name}` spec {hash:016x} matches \
                         no declared Spec — declared `kind:\"rust\"` Spec(s) for `{name}`: \
                         {declared}; register with the declared Spec"
                    )));
                } else {
                    return Err(protocol(format!(
                        "rust provider registration for package `{name}` spec {hash:016x} matches \
                         no manifest `kind:\"rust\"` declaration (injection refused)"
                    )));
                }
            }
            None => {
                let specs = loaded_package_hashes(input, &name);
                match specs.as_slice() {
                    [] => {
                        return Err(protocol(format!(
                            "rust provider registration for package `{name}` matches no loaded \
                             package (injection refused)"
                        )))
                    }
                    [hash] => decls
                        .iter()
                        .position(|decl| decl.package_name == name && decl.package_hash == *hash)
                        .ok_or_else(|| {
                            protocol(format!(
                                "rust provider registration for package `{name}` spec \
                                 {hash:016x}: package manifest has no `kind:\"rust\"` declaration \
                                 (injection refused)"
                            ))
                        })?,
                    many => {
                        let candidates = many
                            .iter()
                            .map(|hash| format!("{hash:016x}"))
                            .collect::<Vec<_>>()
                            .join(", ");
                        return Err(protocol(format!(
                            "ambiguous rust provider registration for package `{name}`: loaded \
                             package specs {candidates}; register explicitly with \
                             rust_provider_for(package_hash, provider)"
                        )));
                    }
                }
            }
        };
        let decl = &decls[decl_idx];
        if resolved[decl_idx].is_some() {
            return Err(protocol(format!(
                "duplicate rust provider registration for package `{}` spec {:016x}",
                decl.package_name, decl.package_hash
            )));
        }
        resolved[decl_idx] = Some(provider);
    }
    for (idx, decl) in decls.iter().enumerate() {
        if resolved[idx].is_none() {
            let row_count = input
                .demands
                .iter()
                .filter(|demand| {
                    demand.package_name == decl.package_name
                        && demand.package_hash == decl.package_hash
                })
                .count();
            return Err(protocol(format!(
                "missing rust provider registration for package `{}` spec {:016x} \
                 (row count {row_count}): manifest declares `kind:\"rust\"`; register one \
                 explicitly on the native engine builder",
                decl.package_name, decl.package_hash
            )));
        }
    }
    let mut out = Vec::with_capacity(decls.len());
    for (idx, decl) in decls.iter().enumerate() {
        let provider = resolved[idx].take().expect("checked present above");
        let demands: Vec<EngineDemand> = input
            .demands
            .iter()
            .filter(|demand| {
                demand.package_name == decl.package_name && demand.package_hash == decl.package_hash
            })
            .cloned()
            .collect();
        validate_rust_rows(decl, &provider, &demands)?;
        out.push(RustJoinEntry { provider, demands });
    }
    Ok(out)
}

#[derive(Clone, Debug)]
struct Packet {
    status: RutPacketStatus,
    refs: Vec<u32>,
    payload: Vec<u8>,
    pins_owned: bool,
}

impl Packet {
    fn bytes(&self) -> Vec<u8> {
        build_packet(self.status, &self.refs, &self.payload)
    }
    fn total_len(&self) -> usize {
        24 + self.refs.len() * 4 + self.payload.len()
    }
}

struct TokenRecord {
    packet: Packet,
}

struct HostFutureRecord {
    provider: usize,
    fut_id: u32,
    demand: EngineDemand,
    status: rut_abi::runtime::HostFutureStatus,
    packet: Option<Packet>,
    arg_refs: Vec<u32>,
    wake_sources: Vec<WakeSource>,
    pending_settle: bool,
}

#[derive(Clone)]
struct Binding {
    provider: usize,
    demand: EngineDemand,
}

enum ProviderBackend {
    External {
        info: ProviderLoadInfo,
        instance: Option<Box<dyn ProviderInstance>>,
    },
    Rust(RustProviderInstance),
}

struct ProviderEntry {
    backend: ProviderBackend,
}

impl ProviderEntry {
    fn external_instance_mut(&mut self) -> Option<&mut Box<dyn ProviderInstance>> {
        match &mut self.backend {
            ProviderBackend::External { instance, .. } => instance.as_mut(),
            ProviderBackend::Rust(_) => None,
        }
    }

    fn rust_instance_mut(&mut self) -> Option<&mut RustProviderInstance> {
        match &mut self.backend {
            ProviderBackend::Rust(instance) => Some(instance),
            ProviderBackend::External { .. } => None,
        }
    }
}

/// The one engine-agnostic provider state machine.
pub struct ProviderDriver {
    factory: Arc<dyn ProviderFactory>,
    providers: Vec<ProviderEntry>,
    bindings: BTreeMap<u32, Binding>,
    table: Arc<Mutex<OpaqueTable>>,
    tokens: BTreeMap<i32, TokenRecord>,
    next_token: i32,
    host_futures: BTreeMap<i32, HostFutureRecord>,
    next_host_handle: i32,
    next_fut_id: u32,
}

impl ProviderDriver {
    /// Select, validate, instantiate and bind native-engine providers. A
    /// package whose manifest declares `kind: "rust"` has no registration
    /// here and fails the boot join with a missing-registration error.
    pub fn load_native(
        input: &EngineInput,
        policy: ProviderPolicy,
        factory: Arc<dyn ProviderFactory>,
    ) -> Result<ProviderDriver, Trap> {
        Self::load_native_with_rust(input, policy, factory, Vec::new())
    }

    /// Select, validate, instantiate and bind native-engine providers plus
    /// explicit in-process Rust provider registrations, joining each
    /// registration to its exact package `Spec` and manifest `kind: "rust"`
    /// declaration and validating its rows one-for-one against the compiled
    /// host demands.
    pub fn load_native_with_rust(
        input: &EngineInput,
        policy: ProviderPolicy,
        factory: Arc<dyn ProviderFactory>,
        rust_registrations: Vec<RustProviderRegistration>,
    ) -> Result<ProviderDriver, Trap> {
        Self::load_with_flavor(input, policy, factory, true, rust_registrations)
    }

    /// Select, validate, instantiate and bind browser-engine providers.
    /// Rust declarations are validated but ignored (browser never loads a
    /// Rust provider and never accepts registrations).
    pub fn load_browser(
        input: &EngineInput,
        policy: ProviderPolicy,
        factory: Arc<dyn ProviderFactory>,
    ) -> Result<ProviderDriver, Trap> {
        Self::load_with_flavor(input, policy, factory, false, Vec::new())
    }

    fn load_with_flavor(
        input: &EngineInput,
        policy: ProviderPolicy,
        factory: Arc<dyn ProviderFactory>,
        flavor_is_native: bool,
        rust_registrations: Vec<RustProviderRegistration>,
    ) -> Result<ProviderDriver, Trap> {
        let flavor = if flavor_is_native {
            Flavor::Native
        } else {
            Flavor::Browser
        };
        input.validate_rust_declarations().map_err(protocol)?;
        if flavor == Flavor::Browser && !rust_registrations.is_empty() {
            return Err(protocol(
                "browser engine never accepts Rust provider registrations",
            ));
        }
        let selected = select_records(input, &policy, flavor)?;
        let rust_entries = if flavor == Flavor::Native {
            build_rust_join(input, rust_registrations)?
        } else {
            Vec::new()
        };
        let table = crate::opaque::shared_opaque_table();
        let mut providers: Vec<ProviderEntry> = Vec::new();
        let mut bindings: BTreeMap<u32, Binding> = BTreeMap::new();
        for sel in selected {
            let mut instance = factory.create(&sel.info)?;
            let desc_payload = instance.describe().map_err(|e| {
                protocol(format!(
                    "provider {} kind {} target {} describe failed: {}",
                    sel.info.record.package_name,
                    sel.info.record.kind.name(),
                    sel.info.record.target,
                    e.message
                ))
            })?;
            let (desc_pkg, desc_rows) = parse_descriptor(&desc_payload)?;
            if desc_pkg != sel.info.record.package_name {
                return Err(protocol(format!(
                    "provider descriptor package {desc_pkg} does not match manifest package {}",
                    sel.info.record.package_name
                )));
            }
            let demands: Vec<&EngineDemand> = input
                .demands
                .iter()
                .filter(|d| {
                    d.package_name == sel.info.record.package_name
                        && d.package_hash == sel.info.record.package_hash
                })
                .collect();
            let provider_idx = providers.len();
            let mut seen_rows = Vec::new();
            let mut matched_desc = vec![false; desc_rows.len()];
            let mut missing: Vec<&EngineDemand> = Vec::new();
            let mut demand_row: Vec<Option<usize>> = Vec::with_capacity(demands.len());
            for d in &demands {
                if seen_rows.contains(&d.row_hash) {
                    return Err(protocol(format!(
                        "duplicate demand row hash {:016x} for package `{}` spec {:016x} at {}/{}",
                        d.row_hash,
                        sel.info.record.package_name,
                        sel.info.record.package_hash,
                        d.module_path,
                        d.leaf
                    )));
                }
                seen_rows.push(d.row_hash);
                let found = (0..desc_rows.len())
                    .find(|&idx| !matched_desc[idx] && desc_rows[idx].row_hash == d.row_hash);
                match found {
                    Some(idx) => {
                        matched_desc[idx] = true;
                        demand_row.push(Some(idx));
                    }
                    None => {
                        demand_row.push(None);
                        missing.push(d);
                    }
                }
            }
            let extra: Vec<&DescriptorRowOwned> = desc_rows
                .iter()
                .enumerate()
                .filter(|(idx, _)| !matched_desc[*idx])
                .map(|(_, row)| row)
                .collect();
            if !missing.is_empty() || !extra.is_empty() {
                let problem = match (missing.is_empty(), extra.is_empty()) {
                    (false, true) => "missing",
                    (true, false) => "extra",
                    _ => "missing/extra",
                };
                let mut message = format!(
                    "provider {} spec {:016x} kind {} target {}: {problem} rows:",
                    sel.info.record.package_name,
                    sel.info.record.package_hash,
                    sel.info.record.kind.name(),
                    sel.info.record.target,
                );
                for d in &missing {
                    message.push_str(&format!(
                        "\nmissing row at {}/{} (row_hash {:016x}, type_params {}, is_async {}, params {}, ret {})",
                        d.module_path,
                        d.leaf,
                        d.row_hash,
                        d.type_params,
                        d.is_async,
                        format_shape_list(&d.params),
                        d.ret
                    ));
                }
                for r in &extra {
                    message.push_str(&format!(
                        "\nextra row (row_hash {:016x}, type_params {}, is_async {}, {})",
                        r.row_hash,
                        r.type_params,
                        r.is_async,
                        format_descriptor_params_ret(&r.params_bytes, &r.ret_bytes)
                    ));
                }
                return Err(protocol(message));
            }
            for (pos, d) in demands.iter().enumerate() {
                let row = &desc_rows[demand_row[pos].expect("paired above")];
                let (rbuf, rn) = d.ret.to_bytes();
                if row.type_params != d.type_params
                    || row.is_async != d.is_async
                    || row.params_bytes != encode_shape_list(&d.params)
                    || row.ret_bytes != rbuf[..rn]
                {
                    return Err(protocol(format!(
                        "provider {} spec {:016x} kind {} target {}: shape/async mismatch at {}/{} \
                         (descriptor row_hash {:016x}, type_params {}, is_async {}, {}; demand \
                         row_hash {:016x}, type_params {}, is_async {}, params {}, ret {})",
                        sel.info.record.package_name,
                        sel.info.record.package_hash,
                        sel.info.record.kind.name(),
                        sel.info.record.target,
                        d.module_path,
                        d.leaf,
                        row.row_hash,
                        row.type_params,
                        row.is_async,
                        format_descriptor_params_ret(&row.params_bytes, &row.ret_bytes),
                        d.row_hash,
                        d.type_params,
                        d.is_async,
                        format_shape_list(&d.params),
                        d.ret
                    )));
                }
                bindings.insert(
                    d.binding_id,
                    Binding {
                        provider: provider_idx,
                        demand: (*d).clone(),
                    },
                );
            }
            providers.push(ProviderEntry {
                backend: ProviderBackend::External {
                    info: sel.info,
                    instance: Some(instance),
                },
            });
        }
        for entry in rust_entries {
            let provider_idx = providers.len();
            for demand in entry.demands {
                if bindings
                    .insert(
                        demand.binding_id,
                        Binding {
                            provider: provider_idx,
                            demand: demand.clone(),
                        },
                    )
                    .is_some()
                {
                    return Err(protocol(format!(
                        "duplicate host binding id {:08x} for {}/{}",
                        demand.binding_id, demand.package_name, demand.leaf
                    )));
                }
            }
            providers.push(ProviderEntry {
                backend: ProviderBackend::Rust(RustProviderInstance::new(entry.provider)),
            });
        }
        Ok(ProviderDriver {
            factory,
            providers,
            bindings,
            table,
            tokens: BTreeMap::new(),
            next_token: 1,
            host_futures: BTreeMap::new(),
            next_host_handle: 1,
            next_fut_id: 1,
        })
    }

    fn alloc_token(&mut self, packet: Packet) -> i32 {
        let mut id = self.next_token;
        if id <= 0 {
            id = 1;
        }
        while self.tokens.contains_key(&id) {
            id = id.wrapping_add(1);
            if id <= 0 {
                id = 1;
            }
        }
        self.next_token = id.wrapping_add(1);
        self.tokens.insert(id, TokenRecord { packet });
        id
    }

    fn alloc_host_handle(&mut self) -> i32 {
        let mut id = self.next_host_handle;
        if id <= 0 {
            id = 1;
        }
        while self.host_futures.contains_key(&id) {
            id = id.wrapping_add(1);
            if id <= 0 {
                id = 1;
            }
        }
        self.next_host_handle = id.wrapping_add(1);
        id
    }

    fn alloc_fut_id(&mut self) -> u32 {
        let id = self.next_fut_id.max(1);
        self.next_fut_id = id.wrapping_add(1);
        if self.next_fut_id == 0 {
            self.next_fut_id = 1;
        }
        id
    }

    fn release_refs(&mut self, refs: &[u32]) {
        let table = self.table.clone();
        let mut t = table.lock().unwrap();
        for &r in refs {
            if r != 0 {
                let _ = t.drop_handle(r);
            }
        }
    }

    fn normalize_provider_outcome(
        &mut self,
        provider_idx: usize,
        demand: &EngineDemand,
        outcome: ProviderOutcome,
        sync: bool,
    ) -> Result<Packet, Trap> {
        let ProviderOutcome {
            status: status_raw,
            refs: outcome_refs,
            payload: outcome_payload,
        } = outcome;
        let Some(status) = ProviderResultStatus::from_u32(status_raw) else {
            return Err(protocol("invalid provider result-block status"));
        };
        match status {
            ProviderResultStatus::Ok => {
                let shapes = [demand.ret];
                let backing = RutBytesHandle::from(outcome_payload);
                let mut vals = if outcome_refs.is_empty() {
                    decode_provider_payload(&shapes, backing).map_err(|e| {
                        protocol(format!("provider result decode failed: {}", e.message))
                    })?
                } else {
                    let (vals, used) = decode_normalized_payload(&shapes, backing, &outcome_refs)
                        .map_err(|e| {
                        protocol(format!("provider result decode failed: {}", e.message))
                    })?;
                    if used != outcome_refs.len() {
                        return Err(protocol("provider outcome opaque_refs count mismatch"));
                    }
                    vals
                };
                // translate provider-local opaque handles to global handles
                for v in &mut vals {
                    translate_pval_local_to_global(v, provider_idx, &self.table)?;
                }
                let mut identity = |global: u32| -> Result<u32, Trap> { Ok(global) };
                // values already carry global handles in Opaque slots; encode
                // normalized payload by emitting those globals into refs.
                let (payload, refs) = encode_normalized_payload(&shapes, &vals, &mut identity)?;
                Ok(Packet {
                    status: RutPacketStatus::Ok,
                    refs,
                    payload,
                    pins_owned: true,
                })
            }
            ProviderResultStatus::Failed => {
                trap_from_packet_bytes(&outcome_payload)
                    .map_err(|_| protocol("provider FAILED payload is not a valid trap packet"))?;
                Ok(Packet {
                    status: RutPacketStatus::Failed,
                    refs: Vec::new(),
                    payload: outcome_payload,
                    pins_owned: true,
                })
            }
            ProviderResultStatus::Cancelled => {
                if sync {
                    Ok(Packet {
                        status: RutPacketStatus::Failed,
                        refs: Vec::new(),
                        payload: trap_packet_bytes(TrapKind::Cancelled, "provider row cancelled"),
                        pins_owned: true,
                    })
                } else {
                    Ok(Packet {
                        status: RutPacketStatus::Cancelled,
                        refs: Vec::new(),
                        payload: Vec::new(),
                        pins_owned: true,
                    })
                }
            }
        }
    }

    fn release_host_packet(&mut self, packet: &Packet) {
        if packet.pins_owned {
            self.release_refs(&packet.refs);
        }
    }

    fn release_record(&mut self, record: HostFutureRecord) {
        if let Some(packet) = &record.packet {
            self.release_host_packet(packet);
        }
        self.release_refs(&record.arg_refs);
    }

    fn decode_provider_args(
        &mut self,
        binding: &Binding,
        args_bytes: Vec<u8>,
    ) -> Result<(Vec<u8>, Vec<u32>), Trap> {
        let (hdr, refs, payload) = match parse_owned_packet(args_bytes) {
            Ok(v) => v,
            Err(e) => return Err(Trap::new(TrapKind::InvalidPacket, e.message)),
        };
        if hdr.status != RutPacketStatus::Ok.as_u32() {
            self.release_refs(&refs);
            return Err(Trap::new(
                TrapKind::InvalidPacket,
                "host row args packet status is not OK",
            ));
        }
        let (mut vals, used) =
            match decode_normalized_payload(&binding.demand.params, payload, &refs) {
                Ok(v) => v,
                Err(e) => {
                    self.release_refs(&refs);
                    return Err(Trap::new(TrapKind::InvalidPacket, e.message));
                }
            };
        if used != refs.len() {
            self.release_refs(&refs);
            return Err(Trap::new(
                TrapKind::InvalidPacket,
                "host row args opaque_refs count mismatch",
            ));
        }
        let provider = binding.provider;
        let table = self.table.clone();
        {
            let mut t = table.lock().unwrap();
            for v in &mut vals {
                if let Err(e) = translate_pval_global_to_local(v, provider, &mut t) {
                    drop(t);
                    self.release_refs(&refs);
                    return Err(e);
                }
            }
        }
        match encode_provider_payload(&binding.demand.params, &vals) {
            Ok(buf) => Ok((buf, refs)),
            Err(e) => {
                self.release_refs(&refs);
                Err(e)
            }
        }
    }

    fn decode_rust_args(
        &mut self,
        binding: &Binding,
        args_bytes: Vec<u8>,
    ) -> Result<(Vec<HostValue>, Vec<u32>), Trap> {
        let (hdr, refs, payload) = match parse_owned_packet(args_bytes) {
            Ok(v) => v,
            Err(e) => return Err(Trap::new(TrapKind::InvalidPacket, e.message)),
        };
        if hdr.status != RutPacketStatus::Ok.as_u32() {
            self.release_refs(&refs);
            return Err(Trap::new(
                TrapKind::InvalidPacket,
                "host row args packet status is not OK",
            ));
        }
        let (vals, used) = match decode_normalized_payload(&binding.demand.params, payload, &refs) {
            Ok(v) => v,
            Err(e) => {
                self.release_refs(&refs);
                return Err(Trap::new(TrapKind::InvalidPacket, e.message));
            }
        };
        if used != refs.len() {
            self.release_refs(&refs);
            return Err(Trap::new(
                TrapKind::InvalidPacket,
                "host row args opaque_refs count mismatch",
            ));
        }
        let table = self.table.clone();
        let generation = table.lock().unwrap().generation;
        let mut out = Vec::with_capacity(vals.len());
        for (shape, val) in binding.demand.params.iter().zip(vals.iter()) {
            let mut adopt = |handle: u32| -> Result<HostOpaque, Trap> {
                if handle == 0 {
                    return Ok(HostOpaque::from_shared(table.clone(), generation, 0));
                }
                let mut guard = table.lock().unwrap();
                guard.token_current(generation, handle)?;
                // A non-nil handle must carry a Rust-hosted payload; a
                // provider-local handle or rut erasure box without one is an
                // Invalid crossing refusal.
                let _ = guard.payload(generation, handle)?;
                if guard.retain(handle) != 0 {
                    return Err(Trap::new(TrapKind::Invalid, "stale host opaque handle"));
                }
                drop(guard);
                Ok(HostOpaque::from_shared(table.clone(), generation, handle))
            };
            match pval_single_to_host_value(shape, val, &mut adopt) {
                Ok(value) => out.push(value),
                Err(e) => {
                    drop(out);
                    self.release_refs(&refs);
                    return Err(e);
                }
            }
        }
        Ok((out, refs))
    }

    fn encode_rust_result(&self, demand: &EngineDemand, value: HostValue) -> Result<Packet, Trap> {
        validate_host_value_opaque(&value)?;
        let values = [value];
        let shapes = [demand.ret];
        let vals = host_values_to_pvals(&shapes, &values)?;
        let table = self.table.clone();
        let mut retain_global = |handle: u32| -> Result<u32, Trap> {
            if handle == 0 {
                return Ok(0);
            }
            let mut guard = table.lock().unwrap();
            if guard.retain(handle) != 0 {
                return Err(Trap::new(TrapKind::Invalid, "stale host opaque handle"));
            }
            Ok(handle)
        };
        let (payload, refs) = encode_normalized_payload(&shapes, &vals, &mut retain_global)?;
        Ok(Packet {
            status: RutPacketStatus::Ok,
            refs,
            payload,
            pins_owned: true,
        })
    }

    fn handle_rust_sync_row(
        &mut self,
        binding: Binding,
        args: Vec<HostValue>,
        arg_refs: Vec<u32>,
    ) -> Result<i32, Trap> {
        let outcome = {
            let Some(inst) = self
                .providers
                .get_mut(binding.provider)
                .and_then(|p| p.rust_instance_mut())
            else {
                self.release_refs(&arg_refs);
                return Err(reset_required("rust provider instance unavailable"));
            };
            inst.call(binding.demand.row_hash, args)
        };
        let outcome = match outcome {
            Ok(o) => o,
            Err(e) => {
                self.release_refs(&arg_refs);
                return Err(reset_required(format!(
                    "rust provider call protocol failure: {}",
                    e.message
                )));
            }
        };
        let packet = match outcome {
            RustCallOutcome::Failed(trap) => Packet {
                status: RutPacketStatus::Failed,
                refs: Vec::new(),
                payload: trap_packet_of(&trap),
                pins_owned: true,
            },
            RustCallOutcome::Value(value) => {
                match self.encode_rust_result(&binding.demand, value) {
                    Ok(packet) => packet,
                    Err(trap) => Packet {
                        status: RutPacketStatus::Failed,
                        refs: Vec::new(),
                        payload: trap_packet_of(&trap),
                        pins_owned: true,
                    },
                }
            }
        };
        self.release_refs(&arg_refs);
        Ok(self.alloc_token(packet))
    }

    fn handle_rust_async_row(
        &mut self,
        binding: Binding,
        args: Vec<HostValue>,
        arg_refs: Vec<u32>,
    ) -> Result<i32, Trap> {
        let handle = self.alloc_host_handle();
        let provider_idx = binding.provider;
        let fut_id = self.alloc_fut_id();
        self.host_futures.insert(
            handle,
            HostFutureRecord {
                provider: provider_idx,
                fut_id,
                demand: binding.demand.clone(),
                status: rut_abi::runtime::HostFutureStatus::Running,
                packet: None,
                arg_refs,
                wake_sources: Vec::new(),
                pending_settle: false,
            },
        );
        let start = {
            let Some(inst) = self
                .providers
                .get_mut(provider_idx)
                .and_then(|p| p.rust_instance_mut())
            else {
                if let Some(rec) = self.host_futures.remove(&handle) {
                    self.release_record(rec);
                }
                return Err(reset_required("rust provider instance unavailable"));
            };
            inst.call_async(binding.demand.row_hash, args, fut_id)
        };
        match start {
            Err(e) => {
                if let Some(rec) = self.host_futures.remove(&handle) {
                    self.release_record(rec);
                }
                Err(reset_required(format!(
                    "rust provider call_async protocol failure: {}",
                    e.message
                )))
            }
            Ok(RustAsyncStart::Failed(trap)) => {
                let refs = if let Some(rec) = self.host_futures.get_mut(&handle) {
                    rec.status = rut_abi::runtime::HostFutureStatus::Failed;
                    rec.packet = Some(Packet {
                        status: RutPacketStatus::Failed,
                        refs: Vec::new(),
                        payload: trap_packet_of(&trap),
                        pins_owned: true,
                    });
                    std::mem::take(&mut rec.arg_refs)
                } else {
                    Vec::new()
                };
                self.release_refs(&refs);
                Ok(handle)
            }
            Ok(RustAsyncStart::Registered) => {
                if let Err(e) = self.poll_host_future(handle, true) {
                    if let Some(rec) = self.host_futures.remove(&handle) {
                        self.release_record(rec);
                    }
                    return Err(e);
                }
                Ok(handle)
            }
        }
    }

    /// Handle one guest `h{:08x}(args_ptr,args_len)` host-row import call.
    pub fn handle_host_row(&mut self, binding_id: u32, args_bytes: Vec<u8>) -> Result<i32, Trap> {
        let binding = self
            .bindings
            .get(&binding_id)
            .cloned()
            .ok_or_else(|| protocol(format!("unknown host binding {binding_id:08x}")))?;
        let is_rust = matches!(
            self.providers.get(binding.provider).map(|p| &p.backend),
            Some(ProviderBackend::Rust(_))
        );
        if is_rust {
            let (args, arg_refs) = self.decode_rust_args(&binding, args_bytes)?;
            if binding.demand.is_async {
                self.handle_rust_async_row(binding, args, arg_refs)
            } else {
                self.handle_rust_sync_row(binding, args, arg_refs)
            }
        } else {
            let (provider_args, arg_refs) = self.decode_provider_args(&binding, args_bytes)?;
            if binding.demand.is_async {
                self.handle_async_row(binding, provider_args, arg_refs)
            } else {
                self.handle_sync_row(binding, provider_args, arg_refs)
            }
        }
    }

    fn handle_sync_row(
        &mut self,
        binding: Binding,
        provider_args: Vec<u8>,
        arg_refs: Vec<u32>,
    ) -> Result<i32, Trap> {
        let outcome = {
            let Some(inst) = self
                .providers
                .get_mut(binding.provider)
                .and_then(|p| p.external_instance_mut())
            else {
                self.release_refs(&arg_refs);
                return Err(reset_required("provider instance unavailable"));
            };
            match inst.call(binding.demand.row_hash, &provider_args) {
                Ok(o) => Ok(o),
                Err(e) => Err(reset_required(format!(
                    "provider call protocol failure: {}",
                    e.message
                ))),
            }
        };
        let outcome = match outcome {
            Ok(o) => o,
            Err(e) => {
                self.release_refs(&arg_refs);
                return Err(e);
            }
        };
        let packet =
            match self.normalize_provider_outcome(binding.provider, &binding.demand, outcome, true)
            {
                Ok(p) => p,
                Err(e) => {
                    self.release_refs(&arg_refs);
                    return Err(e);
                }
            };
        self.release_refs(&arg_refs);
        Ok(self.alloc_token(packet))
    }

    fn handle_async_row(
        &mut self,
        binding: Binding,
        provider_args: Vec<u8>,
        arg_refs: Vec<u32>,
    ) -> Result<i32, Trap> {
        let handle = self.alloc_host_handle();
        let provider_idx = binding.provider;
        let fut_id = self.alloc_fut_id();
        self.host_futures.insert(
            handle,
            HostFutureRecord {
                provider: provider_idx,
                fut_id,
                demand: binding.demand.clone(),
                status: rut_abi::runtime::HostFutureStatus::Running,
                packet: None,
                arg_refs,
                wake_sources: Vec::new(),
                pending_settle: false,
            },
        );
        let start = {
            let Some(inst) = self
                .providers
                .get_mut(provider_idx)
                .and_then(|p| p.external_instance_mut())
            else {
                if let Some(rec) = self.host_futures.remove(&handle) {
                    self.release_record(rec);
                }
                return Err(reset_required("provider instance unavailable"));
            };
            inst.call_async(binding.demand.row_hash, &provider_args, fut_id)
        };
        match start {
            Err(e) => {
                if let Some(rec) = self.host_futures.remove(&handle) {
                    self.release_record(rec);
                }
                Err(reset_required(format!(
                    "provider call_async protocol failure: {}",
                    e.message
                )))
            }
            Ok(ProviderAsyncStart::StartupFailed(msg)) => {
                let refs = if let Some(rec) = self.host_futures.get_mut(&handle) {
                    rec.status = rut_abi::runtime::HostFutureStatus::Failed;
                    rec.packet = Some(Packet {
                        status: RutPacketStatus::Failed,
                        refs: Vec::new(),
                        payload: trap_packet_bytes(TrapKind::ProviderProtocol, &msg),
                        pins_owned: true,
                    });
                    std::mem::take(&mut rec.arg_refs)
                } else {
                    Vec::new()
                };
                // Free arg pins now: the immediate-failure future never polls.
                self.release_refs(&refs);
                Ok(handle)
            }
            Ok(ProviderAsyncStart::Registered) => {
                // eager first poll at mint
                if let Err(e) = self.poll_host_future(handle, true) {
                    if let Some(rec) = self.host_futures.remove(&handle) {
                        self.release_record(rec);
                    }
                    return Err(e);
                }
                Ok(handle)
            }
        }
    }

    fn refresh_wake_sources(&mut self, handle: i32) {
        let Some((provider, fut_id)) = self
            .host_futures
            .get(&handle)
            .map(|r| (r.provider, r.fut_id))
        else {
            return;
        };
        let sources = match self.providers.get_mut(provider).map(|p| &mut p.backend) {
            Some(ProviderBackend::External { instance, .. }) => instance
                .as_mut()
                .map(|inst| inst.future_wake_sources(fut_id))
                .unwrap_or_default(),
            Some(ProviderBackend::Rust(inst)) => inst.future_wake_sources(fut_id),
            None => Vec::new(),
        };
        if let Some(rec) = self.host_futures.get_mut(&handle) {
            rec.wake_sources = sources;
        }
    }

    fn poll_host_future(&mut self, handle: i32, eager: bool) -> Result<(), Trap> {
        let (provider, fut_id, demand, running) = match self.host_futures.get(&handle) {
            Some(rec) => (
                rec.provider,
                rec.fut_id,
                rec.demand.clone(),
                rec.status == rut_abi::runtime::HostFutureStatus::Running,
            ),
            None => return Ok(()),
        };
        if !running {
            return Ok(());
        }
        let is_rust = matches!(
            self.providers.get(provider).map(|p| &p.backend),
            Some(ProviderBackend::Rust(_))
        );
        let packet = if is_rust {
            let polled = {
                let Some(ProviderBackend::Rust(inst)) =
                    self.providers.get_mut(provider).map(|p| &mut p.backend)
                else {
                    return Err(reset_required("rust provider instance unavailable"));
                };
                inst.poll_async(fut_id)
            };
            match polled {
                Err(e) => {
                    return Err(reset_required(format!(
                        "rust provider poll_async protocol failure: {}",
                        e.message
                    )))
                }
                Ok(RustPollOutcome::Pending) => {
                    self.refresh_wake_sources(handle);
                    return Ok(());
                }
                Ok(RustPollOutcome::Ready(Ok(value))) => {
                    match self.encode_rust_result(&demand, value) {
                        Ok(packet) => packet,
                        Err(trap) => Packet {
                            status: RutPacketStatus::Failed,
                            refs: Vec::new(),
                            payload: trap_packet_of(&trap),
                            pins_owned: true,
                        },
                    }
                }
                Ok(RustPollOutcome::Ready(Err(trap))) => Packet {
                    status: RutPacketStatus::Failed,
                    refs: Vec::new(),
                    payload: trap_packet_of(&trap),
                    pins_owned: true,
                },
                Ok(RustPollOutcome::Cancelled) => Packet {
                    status: RutPacketStatus::Cancelled,
                    refs: Vec::new(),
                    payload: Vec::new(),
                    pins_owned: true,
                },
            }
        } else {
            let polled = {
                let Some(ProviderBackend::External { instance, .. }) =
                    self.providers.get_mut(provider).map(|p| &mut p.backend)
                else {
                    return Err(reset_required("provider instance unavailable"));
                };
                let Some(inst) = instance.as_mut() else {
                    return Err(reset_required("provider instance unavailable"));
                };
                inst.poll_async(fut_id)
            };
            let outcome = match polled {
                Err(e) => {
                    return Err(reset_required(format!(
                        "provider poll_async protocol failure: {}",
                        e.message
                    )))
                }
                Ok(ProviderAsyncPoll::Pending) => {
                    self.refresh_wake_sources(handle);
                    return Ok(());
                }
                Ok(ProviderAsyncPoll::Ready(o)) => o,
            };
            self.normalize_provider_outcome(provider, &demand, outcome, false)?
        };
        let status = match packet.status {
            RutPacketStatus::Ok => rut_abi::runtime::HostFutureStatus::Done,
            RutPacketStatus::Failed => rut_abi::runtime::HostFutureStatus::Failed,
            RutPacketStatus::Cancelled => rut_abi::runtime::HostFutureStatus::Cancelled,
        };
        if let Some(rec) = self.host_futures.get_mut(&handle) {
            rec.status = status;
            rec.packet = Some(packet);
            rec.pending_settle = !eager;
        }
        Ok(())
    }

    /// Poll all running host futures and return newly terminal normalized
    /// packets to settle: `(host_handle, packet_bytes)`. Pins are disowned
    /// into the returned bytes (the runtime settle is the sole freer).
    pub fn poll_host_futures(&mut self) -> Result<Vec<(i32, Vec<u8>)>, Trap> {
        let handles: Vec<i32> = self
            .host_futures
            .iter()
            .filter(|(_, r)| r.status == rut_abi::runtime::HostFutureStatus::Running)
            .map(|(h, _)| *h)
            .collect();
        for p in &mut self.providers {
            match &mut p.backend {
                ProviderBackend::External { instance, .. } => {
                    if let Some(inst) = instance.as_mut() {
                        let _ = inst.take_wakes();
                    }
                }
                ProviderBackend::Rust(inst) => {
                    let _ = inst.take_wakes();
                }
            }
        }
        for h in handles {
            self.poll_host_future(h, false)?;
        }
        let mut out = Vec::new();
        for (h, rec) in self.host_futures.iter_mut() {
            if rec.pending_settle {
                rec.pending_settle = false;
                if let Some(packet) = rec.packet.take() {
                    let bytes = packet.bytes();
                    out.push((*h, bytes));
                }
            }
        }
        Ok(out)
    }

    pub fn has_running_host_futures(&self) -> bool {
        self.host_futures
            .values()
            .any(|r| r.status == rut_abi::runtime::HostFutureStatus::Running)
    }

    pub fn has_wakeable_running(&self) -> bool {
        self.host_futures.values().any(|r| {
            r.status == rut_abi::runtime::HostFutureStatus::Running && !r.wake_sources.is_empty()
        })
    }

    pub fn has_unwakeable_running(&self) -> bool {
        self.host_futures.values().any(|r| {
            r.status == rut_abi::runtime::HostFutureStatus::Running && r.wake_sources.is_empty()
        })
    }

    // ---- runtime hook surface ----

    pub fn opaque_retain(&self, handle: i32) -> i32 {
        if handle <= 0 {
            return -1;
        }
        let mut t = self.table.lock().unwrap();
        t.retain(handle as u32)
    }

    pub fn opaque_drop(&self, handle: i32) -> i32 {
        if handle <= 0 {
            return -1;
        }
        let mut t = self.table.lock().unwrap();
        t.drop_handle(handle as u32)
    }

    pub fn flush_opaque_drops(&mut self) -> Result<(), Trap> {
        let mut first_err: Option<Trap> = None;
        loop {
            let queued = {
                let mut t = self.table.lock().unwrap();
                t.take_release_queue()
            };
            if queued.is_empty() {
                break;
            }
            for (provider, local) in queued {
                if let Some(inst) = self
                    .providers
                    .get_mut(provider)
                    .and_then(|p| p.external_instance_mut())
                {
                    if let Err(e) = inst.opaque_drop(local) {
                        if first_err.is_none() {
                            first_err = Some(reset_required(format!(
                                "provider opaque_drop failed: {}",
                                e.message
                            )));
                        }
                    }
                }
            }
        }
        match first_err {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    fn cancel_provider_future(&mut self, provider: usize, fut_id: u32) -> Result<(), Trap> {
        match self.providers.get_mut(provider).map(|p| &mut p.backend) {
            Some(ProviderBackend::External { instance, .. }) => match instance.as_mut() {
                Some(inst) => inst.cancel_async(fut_id).map_err(|e| {
                    reset_required(format!("provider cancel_async failed: {}", e.message))
                }),
                None => Ok(()),
            },
            Some(ProviderBackend::Rust(inst)) => inst.cancel_async(fut_id),
            None => Ok(()),
        }
    }

    pub fn host_future_cancel(&mut self, handle: i32) -> Result<i32, Trap> {
        if handle <= 0 {
            return Ok(-1);
        }
        let Some((provider, fut_id, running)) = self.host_futures.get(&handle).map(|r| {
            (
                r.provider,
                r.fut_id,
                r.status == rut_abi::runtime::HostFutureStatus::Running,
            )
        }) else {
            return Ok(0);
        };
        if running {
            self.cancel_provider_future(provider, fut_id)?;
            if let Some(rec) = self.host_futures.get_mut(&handle) {
                rec.status = rut_abi::runtime::HostFutureStatus::Cancelled;
            }
        }
        Ok(0)
    }

    pub fn host_future_status(&self, handle: i32) -> i32 {
        if handle <= 0 {
            return -1;
        }
        match self.host_futures.get(&handle) {
            Some(rec) => rec.status as i32,
            None => -1,
        }
    }

    pub fn host_future_len(&self, handle: i32) -> i64 {
        if handle <= 0 {
            return -1;
        }
        match self
            .host_futures
            .get(&handle)
            .and_then(|r| r.packet.as_ref())
        {
            Some(p) => p.total_len() as i64,
            None => -1,
        }
    }

    pub fn host_future_read(
        &mut self,
        handle: i32,
        len: i32,
        write: &mut dyn FnMut(&[u8]) -> bool,
    ) -> i32 {
        if handle <= 0 {
            return -1;
        }
        let Some(rec) = self.host_futures.get_mut(&handle) else {
            return -1;
        };
        let Some(packet) = rec.packet.as_mut() else {
            return -1;
        };
        let bytes = packet.bytes();
        if len < 0 || len as usize != bytes.len() {
            return -2;
        }
        if !write(&bytes) {
            return -2;
        }
        packet.pins_owned = false;
        0
    }

    pub fn host_future_release(&mut self, handle: i32) -> Result<(), Trap> {
        if handle <= 0 {
            return Ok(());
        }
        let Some(rec) = self.host_futures.remove(&handle) else {
            return Ok(());
        };
        if rec.status == rut_abi::runtime::HostFutureStatus::Running {
            if let Err(e) = self.cancel_provider_future(rec.provider, rec.fut_id) {
                self.release_record(rec);
                return Err(e);
            }
        }
        self.release_record(rec);
        Ok(())
    }

    pub fn host_result_status(&self, token: i32) -> i32 {
        if token <= 0 {
            return -1;
        }
        match self.tokens.get(&token) {
            Some(t) => t.packet.status.as_u32() as i32,
            None => -1,
        }
    }

    pub fn host_result_len(&self, token: i32) -> i64 {
        if token <= 0 {
            return -1;
        }
        match self.tokens.get(&token) {
            Some(t) => t.packet.total_len() as i64,
            None => -1,
        }
    }

    pub fn host_result_read(
        &mut self,
        token: i32,
        len: i32,
        write: &mut dyn FnMut(&[u8]) -> bool,
    ) -> i32 {
        if token <= 0 {
            return -1;
        }
        let Some(rec) = self.tokens.get_mut(&token) else {
            return -1;
        };
        let bytes = rec.packet.bytes();
        if len < 0 || len as usize != bytes.len() {
            return -2;
        }
        if !write(&bytes) {
            return -2;
        }
        rec.packet.pins_owned = false;
        0
    }

    pub fn host_result_release(&mut self, token: i32) -> Result<(), Trap> {
        if token <= 0 {
            return Ok(());
        }
        if let Some(rec) = self.tokens.remove(&token) {
            self.release_host_packet(&rec.packet);
        }
        Ok(())
    }

    // ---- reset / ordered teardown ----

    /// Ordered provider-side reset: quiesce/cancel futures, bump OpaqueTable
    /// generation + flush queued and live provider resources once, call
    /// provider reset, then recreate external instances (registered Rust
    /// providers stay in place with their state cleared). Failure still
    /// recreates and returns a ProviderResetRequired trap.
    pub fn ordered_reset(&mut self) -> Result<(), Trap> {
        let mut first_err: Option<String> = None;
        // 1. quiesce/cancel provider futures and wakes
        let handles: Vec<i32> = self.host_futures.keys().copied().collect();
        for h in handles {
            if let Some(rec) = self.host_futures.remove(&h) {
                if rec.status == rut_abi::runtime::HostFutureStatus::Running {
                    if let Err(e) = self.cancel_provider_future(rec.provider, rec.fut_id) {
                        if first_err.is_none() {
                            first_err = Some(format!("cancel_async: {}", e.message));
                        }
                    }
                }
            }
        }
        self.tokens.clear();
        // 2. atomically bump OpaqueTable generation and collect every queued
        //    and live provider local handle once
        let drops = {
            let mut t = self.table.lock().unwrap();
            t.bump_generation_and_drain()
        };
        for (provider, local) in drops {
            let Some(ProviderBackend::External {
                instance: Some(inst),
                ..
            }) = self.providers.get_mut(provider).map(|p| &mut p.backend)
            else {
                continue;
            };
            if let Err(e) = inst.opaque_drop(local) {
                if first_err.is_none() {
                    first_err = Some(format!("opaque_drop: {}", e.message));
                }
            }
        }
        // 3. provider reset final sweep
        for p in &mut self.providers {
            let result = match &mut p.backend {
                ProviderBackend::External {
                    instance: Some(inst),
                    ..
                } => inst.reset(),
                ProviderBackend::External { instance: None, .. } => Ok(()),
                ProviderBackend::Rust(inst) => inst.reset(),
            };
            if let Err(e) = result {
                if first_err.is_none() {
                    first_err = Some(format!("reset: {}", e.message));
                }
            }
        }
        // 4. drop/recreate external provider instances from the same artifacts
        for p in &mut self.providers {
            let ProviderBackend::External { info, instance } = &mut p.backend else {
                continue;
            };
            let old = instance.take();
            drop(old);
            match self.factory.create(info) {
                Ok(mut fresh) => {
                    // verify descriptor still describes the same rows
                    match fresh.describe() {
                        Ok(payload) => match parse_descriptor(&payload) {
                            Ok((pkg, _)) if pkg == info.record.package_name => {
                                *instance = Some(fresh);
                            }
                            Ok((pkg, _)) => {
                                if first_err.is_none() {
                                    first_err =
                                        Some(format!("recreated provider package mismatch {pkg}"));
                                }
                            }
                            Err(e) => {
                                if first_err.is_none() {
                                    first_err = Some(format!("recreated describe: {}", e.message));
                                }
                            }
                        },
                        Err(e) => {
                            if first_err.is_none() {
                                first_err = Some(format!("recreated describe: {}", e.message));
                            }
                        }
                    }
                }
                Err(e) => {
                    if first_err.is_none() {
                        first_err = Some(format!("recreate: {}", e.message));
                    }
                }
            }
        }
        self.next_token = 1;
        self.next_host_handle = 1;
        let err = first_err;
        match err {
            Some(msg) => Err(reset_required(format!("provider reset failed: {msg}"))),
            None => Ok(()),
        }
    }

    /// Cancel every still-running host-future provider record (graceful
    /// cancel orchestration).
    pub fn cancel_all_host_futures(&mut self) -> Result<(), Trap> {
        let handles: Vec<i32> = self.host_futures.keys().copied().collect();
        for h in handles {
            let running = self
                .host_futures
                .get(&h)
                .is_some_and(|r| r.status == rut_abi::runtime::HostFutureStatus::Running);
            if running {
                let _ = self.host_future_cancel(h)?;
            }
        }
        Ok(())
    }

    pub(crate) fn retain_for_packet(&self, global: u32) -> u32 {
        if global == 0 {
            return 0;
        }
        let mut t = self.table.lock().unwrap();
        let _ = t.retain(global);
        global
    }

    pub(crate) fn drop_packet_refs(&self, refs: &[u32]) {
        let mut t = self.table.lock().unwrap();
        for &r in refs {
            if r != 0 {
                let _ = t.drop_handle(r);
            }
        }
    }

    pub(crate) fn decode_and_translate_for_engine(
        &self,
        shapes: &[rut_abi::shape::Shape],
        payload: RutBytesHandle,
        refs: &[u32],
    ) -> Result<Vec<HostValue>, Trap> {
        let (vals, used) = decode_normalized_payload(shapes, payload, refs)?;
        if used != refs.len() {
            return Err(Trap::new(
                TrapKind::InvalidPacket,
                "packet opaque_refs count mismatch",
            ));
        }
        // Validate every opaque pin before creating any HostOpaque tokens so a
        // failed conversion never leaves partially adopted tokens to double
        // release on the error path.
        {
            let t = self.table.lock().unwrap();
            for &r in refs {
                if r != 0 {
                    t.token_current(t.generation, r)?;
                }
            }
        }
        let mut adopt = |h: u32| -> Result<HostOpaque, Trap> {
            if h != 0 {
                let t = self.table.lock().unwrap();
                t.token_current(t.generation, h)?;
            }
            let generation = self.table.lock().unwrap().generation;
            Ok(HostOpaque::from_shared(self.table.clone(), generation, h))
        };
        let mut out = Vec::with_capacity(vals.len());
        for (s, v) in shapes.iter().zip(vals.iter()) {
            out.push(pval_single_to_host_value(s, v, &mut adopt)?);
        }
        Ok(out)
    }

    pub fn drive_outcome_hint(&self) -> Option<DriveOutcome> {
        if self.has_running_host_futures() {
            Some(DriveOutcome::Blocked {
                next_deadline: None,
            })
        } else {
            None
        }
    }
}

fn translate_pval_local_to_global(
    v: &mut PVal,
    provider: usize,
    table: &Arc<Mutex<OpaqueTable>>,
) -> Result<(), Trap> {
    match v {
        PVal::Opaque(h) => {
            let mut t = table.lock().unwrap();
            let global = t.intern_local(provider, *h);
            *h = global;
            Ok(())
        }
        PVal::Opt(Some(inner)) => translate_pval_local_to_global(inner, provider, table),
        PVal::Tuple(items) => {
            for i in items {
                translate_pval_local_to_global(i, provider, table)?;
            }
            Ok(())
        }
        PVal::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            for mut item in items.iter() {
                translate_pval_local_to_global(&mut item, provider, table)?;
                out.push(item);
            }
            *items = RutArrayHandle::from_vec(out);
            Ok(())
        }
        PVal::Map(entries) => {
            let mut out = Vec::with_capacity(entries.len());
            for (mut key, mut value) in entries.iter() {
                translate_pval_local_to_global(&mut key, provider, table)?;
                translate_pval_local_to_global(&mut value, provider, table)?;
                out.push((key, value));
            }
            *entries = RutMapHandle::from_entries(out);
            Ok(())
        }
        _ => Ok(()),
    }
}

fn translate_pval_global_to_local(
    v: &mut PVal,
    provider: usize,
    table: &mut OpaqueTable,
) -> Result<(), Trap> {
    match v {
        PVal::Opaque(h) => {
            let local = table.local_of(provider, *h)?;
            *h = local;
            Ok(())
        }
        PVal::Opt(Some(inner)) => translate_pval_global_to_local(inner, provider, table),
        PVal::Tuple(items) => {
            for i in items {
                translate_pval_global_to_local(i, provider, table)?;
            }
            Ok(())
        }
        PVal::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            for mut item in items.iter() {
                translate_pval_global_to_local(&mut item, provider, table)?;
                out.push(item);
            }
            *items = RutArrayHandle::from_vec(out);
            Ok(())
        }
        PVal::Map(entries) => {
            let mut out = Vec::with_capacity(entries.len());
            for (mut key, mut value) in entries.iter() {
                translate_pval_global_to_local(&mut key, provider, table)?;
                translate_pval_global_to_local(&mut value, provider, table)?;
                out.push((key, value));
            }
            *entries = RutMapHandle::from_entries(out);
            Ok(())
        }
        _ => Ok(()),
    }
}
