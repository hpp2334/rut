//! Provider ABI v1 driver: selection/policy/descriptor-row binding,
//! result-block normalization/copy/free, sync result tokens, host-future
//! records (eager first poll, poll/cancel barriers), opaque translation and
//! ordered reset/recreate.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use rut_abi::capabilities::Capability;
use rut_abi::packet::{ProviderResultStatus, RutPacketStatus, TrapKind};
use rut_abi::provider::{ProviderKind, ABI_VERSION};

use crate::codec::{
    build_packet, decode_normalized_payload, decode_provider_payload, encode_normalized_payload,
    encode_provider_payload, parse_packet, pval_single_to_host_value, trap_from_packet_bytes,
    trap_packet_bytes, PVal,
};
use crate::opaque::OpaqueTable;
use crate::policy::ProviderPolicy;
use crate::sha256::sha256;
use crate::value::{HostOpaque, HostValue};
use crate::{DriveOutcome, EngineDemand, EngineInput, ProviderRecord, Trap};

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
}

/// Raw provider result-block outcome returned by a `ProviderInstance`.
#[derive(Clone, Debug)]
pub struct RawBlock {
    /// Target-width pointer (wasm u32 offset or native address); 0 invalid.
    pub ptr: u64,
    pub status: u32,
    pub payload: Vec<u8>,
    pub malformed: bool,
}

/// Sync call outcome of a provider instance adapter.
#[derive(Clone, Debug)]
pub enum RawOutcome {
    Block(RawBlock),
    /// Missing/null/out-of-range block: synthesize FAILED without calling free.
    Missing,
    /// Export trapped: synthesize FAILED row trap.
    ExportTrap(String),
}

/// Async start outcome: registered/running or immediate startup failure.
#[derive(Clone, Debug)]
pub enum RawAsyncStart {
    Registered,
    StartupFailed(String),
}

/// Async poll outcome.
#[derive(Clone, Debug)]
pub enum RawPollOutcome {
    Pending,
    Block(RawBlock),
    Missing,
    ExportTrap(String),
}

/// One provider instance adapter instantiated by an engine in its own store.
pub trait ProviderInstance: Send {
    fn call(&mut self, row_hash: u64, args: &[u8]) -> Result<RawOutcome, Trap>;
    fn call_async(
        &mut self,
        row_hash: u64,
        args: &[u8],
        fut_id: u32,
    ) -> Result<RawAsyncStart, Trap>;
    fn poll_async(&mut self, fut_id: u32) -> Result<RawPollOutcome, Trap>;
    fn cancel_async(&mut self, fut_id: u32) -> Result<(), Trap>;
    fn opaque_drop(&mut self, local: u32) -> Result<(), Trap>;
    fn describe(&mut self) -> Result<Vec<u8>, Trap>;
    fn reset(&mut self) -> Result<(), Trap>;
    fn result_free(&mut self, ptr: u64) -> Result<(), Trap>;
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
pub trait ProviderFactory: Send + Sync {
    fn create(&self, info: &ProviderLoadInfo) -> Result<Box<dyn ProviderInstance>, Trap>;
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

fn encode_shape_list(shapes: &[rut_abi::shape::Shape]) -> Vec<u8> {
    let mut out = Vec::new();
    for s in shapes {
        let (b, n) = s.to_bytes();
        out.extend_from_slice(&b[..n]);
    }
    out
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
            ProviderKind::Native => false,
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

    let mut selected = Vec::new();
    for (package_name, package_hash, demands) in groups {
        let candidates: Vec<&ProviderRecord> = records
            .iter()
            .filter(|r| r.package_name == package_name && r.package_hash == package_hash)
            .collect();
        let pick: Option<&ProviderRecord> = match flavor {
            Flavor::Native => {
                let wasi = candidates.iter().copied().find(|r| {
                    r.kind == ProviderKind::Wasi && r.target == rut_abi::provider::WASI_TARGET
                });
                if let Some(w) = wasi {
                    if demands.iter().any(|d| d.is_async) {
                        return Err(protocol(format!(
                            "wasi provider {package_name} spec {package_hash:016x} cannot serve async row(s): v1 wasi is sync-only"
                        )));
                    }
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
                ProviderKind::Native => false,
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

struct ProviderEntry {
    info: ProviderLoadInfo,
    instance: Option<Box<dyn ProviderInstance>>,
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
    /// Select, validate, instantiate and bind native-engine providers.
    pub fn load_native(
        input: &EngineInput,
        policy: ProviderPolicy,
        factory: Arc<dyn ProviderFactory>,
    ) -> Result<ProviderDriver, Trap> {
        Self::load_with_flavor(input, policy, factory, true)
    }

    /// Select, validate, instantiate and bind browser-engine providers.
    pub fn load_browser(
        input: &EngineInput,
        policy: ProviderPolicy,
        factory: Arc<dyn ProviderFactory>,
    ) -> Result<ProviderDriver, Trap> {
        Self::load_with_flavor(input, policy, factory, false)
    }

    fn load_with_flavor(
        input: &EngineInput,
        policy: ProviderPolicy,
        factory: Arc<dyn ProviderFactory>,
        flavor_is_native: bool,
    ) -> Result<ProviderDriver, Trap> {
        let flavor = if flavor_is_native {
            Flavor::Native
        } else {
            Flavor::Browser
        };
        let selected = select_records(input, &policy, flavor)?;
        let table = Arc::new(Mutex::new(OpaqueTable::new()));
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
            let mut demands: Vec<&EngineDemand> = input
                .demands
                .iter()
                .filter(|d| {
                    d.package_name == sel.info.record.package_name
                        && d.package_hash == sel.info.record.package_hash
                })
                .collect();
            if desc_rows.len() != demands.len() {
                return Err(protocol(format!(
                    "provider {} spec {:016x} descriptor rows {} != demands {}",
                    sel.info.record.package_name,
                    sel.info.record.package_hash,
                    desc_rows.len(),
                    demands.len()
                )));
            }
            let provider_idx = providers.len();
            let mut seen_rows = Vec::new();
            for d in demands.drain(..) {
                if seen_rows.contains(&d.row_hash) {
                    return Err(protocol(format!(
                        "duplicate demand row hash {:016x} for {}/{}",
                        d.row_hash, d.package_name, d.leaf
                    )));
                }
                seen_rows.push(d.row_hash);
                let row = desc_rows
                    .iter()
                    .find(|r| r.row_hash == d.row_hash)
                    .ok_or_else(|| {
                        protocol(format!(
                        "provider {} kind {} target {} missing descriptor row {:016x} for {}/{}",
                        d.package_name,
                        sel.info.record.kind.name(),
                        sel.info.record.target,
                        d.row_hash,
                        d.package_name,
                        d.leaf
                    ))
                    })?;
                let (rbuf, rn) = d.ret.to_bytes();
                if row.type_params != d.type_params
                    || row.is_async != d.is_async
                    || row.params_bytes != encode_shape_list(&d.params)
                    || row.ret_bytes != rbuf[..rn]
                {
                    return Err(protocol(format!(
                        "provider {} kind {} target {} descriptor row {:08x} shape/async mismatch for {}",
                        d.package_name,
                        sel.info.record.kind.name(),
                        sel.info.record.target,
                        d.row_hash,
                        d.leaf
                    )));
                }
                bindings.insert(
                    d.binding_id,
                    Binding {
                        provider: provider_idx,
                        demand: d.clone(),
                    },
                );
            }
            // descriptor must not carry extra rows
            for r in &desc_rows {
                if !seen_rows.contains(&r.row_hash) {
                    return Err(protocol(format!(
                        "provider {} descriptor has extra row {:016x}",
                        sel.info.record.package_name, r.row_hash
                    )));
                }
            }
            providers.push(ProviderEntry {
                info: sel.info,
                instance: Some(instance),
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

    fn normalize_provider_block(
        &mut self,
        provider_idx: usize,
        demand: &EngineDemand,
        raw: RawOutcome,
        sync: bool,
    ) -> Result<Packet, Trap> {
        let raw_block = match raw {
            RawOutcome::Block(b) => b,
            RawOutcome::Missing => {
                return Ok(Packet {
                    status: RutPacketStatus::Failed,
                    refs: Vec::new(),
                    payload: trap_packet_bytes(
                        TrapKind::ProviderProtocol,
                        "provider returned missing result block",
                    ),
                    pins_owned: true,
                })
            }
            RawOutcome::ExportTrap(msg) => {
                return Ok(Packet {
                    status: RutPacketStatus::Failed,
                    refs: Vec::new(),
                    payload: trap_packet_bytes(TrapKind::ProviderProtocol, &msg),
                    pins_owned: true,
                })
            }
        };
        if raw_block.malformed {
            // A malformed/unbounded block is not a validated block: synthesize
            // a FAILED trap without ever calling result_free on it.
            return Ok(Packet {
                status: RutPacketStatus::Failed,
                refs: Vec::new(),
                payload: trap_packet_bytes(
                    TrapKind::ProviderProtocol,
                    "malformed provider result block header",
                ),
                pins_owned: true,
            });
        }
        let Some(status) = ProviderResultStatus::from_u32(raw_block.status) else {
            self.free_result_block(provider_idx, raw_block.ptr)?;
            return Err(protocol("invalid provider result-block status"));
        };
        self.free_result_block(provider_idx, raw_block.ptr)?;
        match status {
            ProviderResultStatus::Ok => {
                let shapes = [demand.ret];
                let vals = decode_provider_payload(&shapes, &raw_block.payload).map_err(|e| {
                    protocol(format!("provider result decode failed: {}", e.message))
                })?;
                let mut vals = vals;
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
                trap_from_packet_bytes(&raw_block.payload)
                    .map_err(|_| protocol("provider FAILED payload is not a valid trap packet"))?;
                Ok(Packet {
                    status: RutPacketStatus::Failed,
                    refs: Vec::new(),
                    payload: raw_block.payload,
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

    fn free_result_block(&mut self, provider_idx: usize, ptr: u64) -> Result<(), Trap> {
        let inst = self
            .providers
            .get_mut(provider_idx)
            .and_then(|p| p.instance.as_mut())
            .ok_or_else(|| reset_required("provider instance unavailable"))?;
        inst.result_free(ptr)
            .map_err(|e| reset_required(format!("provider result_free failed: {}", e.message)))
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
        args_bytes: &[u8],
    ) -> Result<(Vec<u8>, Vec<u32>), Trap> {
        let (hdr, refs, payload) = match parse_packet(args_bytes) {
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

    /// Handle one guest `h{:08x}(args_ptr,args_len)` host-row import call.
    pub fn handle_host_row(&mut self, binding_id: u32, args_bytes: &[u8]) -> Result<i32, Trap> {
        let binding = self
            .bindings
            .get(&binding_id)
            .cloned()
            .ok_or_else(|| protocol(format!("unknown host binding {binding_id:08x}")))?;
        let (provider_args, arg_refs) = self.decode_provider_args(&binding, args_bytes)?;
        if binding.demand.is_async {
            self.handle_async_row(binding, provider_args, arg_refs)
        } else {
            self.handle_sync_row(binding, provider_args, arg_refs)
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
                .and_then(|p| p.instance.as_mut())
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
            match self.normalize_provider_block(binding.provider, &binding.demand, outcome, true) {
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
                .and_then(|p| p.instance.as_mut())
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
            Ok(RawAsyncStart::StartupFailed(msg)) => {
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
            Ok(RawAsyncStart::Registered) => {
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
        let sources = match self
            .providers
            .get_mut(provider)
            .and_then(|p| p.instance.as_mut())
        {
            Some(inst) => inst.future_wake_sources(fut_id),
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
        let polled = {
            let Some(inst) = self
                .providers
                .get_mut(provider)
                .and_then(|p| p.instance.as_mut())
            else {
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
            Ok(RawPollOutcome::Pending) => {
                self.refresh_wake_sources(handle);
                return Ok(());
            }
            Ok(RawPollOutcome::Block(b)) => RawOutcome::Block(b),
            Ok(RawPollOutcome::Missing) => RawOutcome::Missing,
            Ok(RawPollOutcome::ExportTrap(msg)) => RawOutcome::ExportTrap(msg),
        };
        let packet = self.normalize_provider_block(provider, &demand, outcome, false)?;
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
            if let Some(inst) = p.instance.as_mut() {
                let _ = inst.take_wakes();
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
                    .and_then(|p| p.instance.as_mut())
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
            if let Some(inst) = self
                .providers
                .get_mut(provider)
                .and_then(|p| p.instance.as_mut())
            {
                if let Err(e) = inst.cancel_async(fut_id) {
                    return Err(reset_required(format!(
                        "provider cancel_async failed: {}",
                        e.message
                    )));
                }
            }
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
            if let Some(inst) = self
                .providers
                .get_mut(rec.provider)
                .and_then(|p| p.instance.as_mut())
            {
                if let Err(e) = inst.cancel_async(rec.fut_id) {
                    self.release_record(rec);
                    return Err(reset_required(format!(
                        "provider cancel_async failed: {}",
                        e.message
                    )));
                }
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
    /// provider reset, then recreate instances. Failure still recreates and
    /// returns a ProviderResetRequired trap.
    pub fn ordered_reset(&mut self) -> Result<(), Trap> {
        let mut first_err: Option<String> = None;
        // 1. quiesce/cancel provider futures and wakes
        let handles: Vec<i32> = self.host_futures.keys().copied().collect();
        for h in handles {
            if let Some(rec) = self.host_futures.remove(&h) {
                if rec.status == rut_abi::runtime::HostFutureStatus::Running {
                    if let Some(inst) = self
                        .providers
                        .get_mut(rec.provider)
                        .and_then(|p| p.instance.as_mut())
                    {
                        if let Err(e) = inst.cancel_async(rec.fut_id) {
                            if first_err.is_none() {
                                first_err = Some(format!("cancel_async: {}", e.message));
                            }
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
            if let Some(inst) = self
                .providers
                .get_mut(provider)
                .and_then(|p| p.instance.as_mut())
            {
                if let Err(e) = inst.opaque_drop(local) {
                    if first_err.is_none() {
                        first_err = Some(format!("opaque_drop: {}", e.message));
                    }
                }
            }
        }
        // 3. provider reset final sweep
        for p in &mut self.providers {
            if let Some(inst) = p.instance.as_mut() {
                if let Err(e) = inst.reset() {
                    if first_err.is_none() {
                        first_err = Some(format!("reset: {}", e.message));
                    }
                }
            }
        }
        // 4. drop/recreate provider instances from the same artifacts
        for p in &mut self.providers {
            let old = p.instance.take();
            drop(old);
            match self.factory.create(&p.info) {
                Ok(mut fresh) => {
                    // verify descriptor still describes the same rows
                    match fresh.describe() {
                        Ok(payload) => match parse_descriptor(&payload) {
                            Ok((pkg, _)) if pkg == p.info.record.package_name => {
                                p.instance = Some(fresh);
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
        payload: &[u8],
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
        _ => Ok(()),
    }
}
