//! `HostEngine` trait, `GuestRuntime`/`GuestMemory` engine adapter traits,
//! trap signals, and the shared turn driver (`HostCore`).

use std::sync::{Arc, Mutex};
use std::time::Duration;

use rut_abi::packet::{RutPacketStatus, TrapKind, PACKET_HEADER_BYTES};
use rut_abi::runtime::HostFutureStatus;

use crate::capability::OutputCapture;
use crate::codec::{
    build_packet, encode_normalized_payload, host_values_to_pvals, parse_owned_packet,
    trap_from_packet_bytes,
};
use crate::input::{ClockMode, DriveOutcome, EngineInput, EngineOffer, Limits, Wait};
use crate::provider::ProviderDriver;
use crate::value::{FuelError, HostArgs, HostRet, HostValue, Trap};

/// A host operation failure; `terminal` marks traps needing the engine's
/// ordered hard-reset transaction.
#[derive(Clone, Debug)]
pub struct HostError {
    pub trap: Trap,
    pub terminal: bool,
}

impl HostError {
    pub fn terminal(trap: Trap) -> HostError {
        HostError {
            trap,
            terminal: true,
        }
    }
    pub fn nonterminal(trap: Trap) -> HostError {
        HostError {
            trap,
            terminal: false,
        }
    }
}

impl From<Trap> for HostError {
    fn from(t: Trap) -> HostError {
        HostError::terminal(t)
    }
}

/// Engine-supplied linear-memory access adapter.
pub trait GuestMemory {
    fn read(&mut self, ptr: u32, dst: &mut [u8]) -> Result<(), Trap>;
    fn write(&mut self, ptr: u32, src: &[u8]) -> Result<(), Trap>;
    fn size(&self) -> usize {
        u32::MAX as usize
    }
}

/// Engine-supplied runtime/guest call adapter used by the shared turn driver.
pub trait GuestRuntime: GuestMemory {
    fn runtime_init(&mut self, static_end: u32, heap_limit: i64) -> Result<(), Trap>;
    fn fuel_get(&mut self) -> Result<i64, Trap>;
    fn fuel_set(&mut self, value: i64) -> Result<(), Trap>;
    fn fuel_used_get(&mut self) -> Result<i64, Trap>;
    fn fuel_used_set(&mut self, value: i64) -> Result<(), Trap>;
    fn ready(&mut self) -> Result<i32, Trap>;
    fn task_poll_fn(&mut self, task: i32) -> Result<i32, Trap>;
    fn task_fut(&mut self, task: i32) -> Result<i32, Trap>;
    fn task_state_ptr(&mut self, task: i32) -> Result<i32, Trap>;
    fn complete_poll(&mut self, task: i32, status: i32) -> Result<(), Trap>;
    fn poll_selector(&mut self, poll_fn: i32, fut: i32, state: i32) -> Result<i32, Trap>;
    fn pending(&mut self) -> Result<i32, Trap>;
    fn next_deadline(&mut self) -> Result<i64, Trap>;
    fn advance(&mut self, now_ms: i64) -> Result<i32, Trap>;
    fn cancel_all(&mut self) -> Result<i32, Trap>;
    fn drain(&mut self) -> Result<(), Trap>;
    fn temp_alloc(&mut self, len: i32) -> Result<i32, Trap>;
    fn temp_free(&mut self, ptr: i32) -> Result<i32, Trap>;
    fn packet_free(&mut self, ptr: i32) -> Result<i32, Trap>;
    fn host_buffer(&mut self, len: i32) -> Result<i32, Trap>;
    fn host_future_settle(&mut self, handle: i32, ptr: i32, len: i32) -> Result<i32, Trap>;
    fn heap_used(&mut self) -> Result<i64, Trap>;
    fn terminal_trap_take(&mut self) -> Result<i32, Trap>;
    fn terminal_trap_len(&mut self) -> Result<i32, Trap>;
    fn call_offer_export(
        &mut self,
        symbol: &str,
        args_ptr: i32,
        args_len: i32,
    ) -> Result<i32, Trap>;
    fn fault_pending(&mut self) -> Result<i32, Trap>;
    fn fault_take(&mut self) -> Result<i32, Trap>;
    fn fault_raise(&mut self, handle: i32) -> Result<(), Trap>;
    fn terminal_trap(&mut self, handle: i32) -> Result<(), Trap>;
}

/// Shared trap-signal cell written by engine host hooks (`fatal_trap`,
/// `fuel_exhausted`, and pending host protocol traps) and read by engine
/// error classification.
#[derive(Debug, Default)]
pub struct TrapSignals {
    pub fatal_kind: Option<TrapKind>,
    pub fuel_exhausted: bool,
    pub pending_host_trap: Option<Trap>,
}

impl TrapSignals {
    pub fn clear(&mut self) {
        self.fatal_kind = None;
        self.fuel_exhausted = false;
        self.pending_host_trap = None;
    }
}

/// The concrete `HostEngine` trait every engine implements.
pub trait HostEngine {
    fn call_offer_value(&mut self, offer: &str, args: &[HostValue]) -> Result<HostValue, Trap>;

    fn call_offer<A: HostArgs, R: HostRet>(&mut self, offer: &str, args: A) -> Result<R, Trap> {
        let values = args.into_host_values()?;
        let out = self.call_offer_value(offer, &values)?;
        R::from_host_value(out)
    }

    fn drive(&mut self, wait: Wait) -> Result<DriveOutcome, Trap>;
    fn clock_mode(&mut self, mode: ClockMode);
    fn pending(&self) -> u32;
    fn next_deadline(&self) -> Option<u64>;
    fn set_now(&mut self, now_ms: u64);
    fn now_ms(&self) -> u64;
    fn set_fuel(&mut self, fuel: u64) -> Result<(), FuelError>;
    fn fuel_used(&self) -> u64;
    fn heap_used(&self) -> u64;
    fn take_output_lines(&mut self) -> Vec<String>;
    fn cancel_all(&mut self) -> Result<(), Trap>;
    fn reset(&mut self) -> Result<(), Trap>;
}

pub(crate) fn map_fuel(fuel: u64) -> i64 {
    if fuel == 0 {
        -1
    } else if fuel > i64::MAX as u64 {
        i64::MAX
    } else {
        fuel as i64
    }
}

/// Engine-agnostic host state and turn driver shared by `rut-wasmi` and
/// `rut-wasmtime`.
pub struct HostCore {
    offers: Vec<EngineOffer>,
    static_end: u32,
    limits: Limits,
    persisted_fuel: u64,
    clock_mode: ClockMode,
    now_ms: u64,
    driver: Arc<Mutex<ProviderDriver>>,
    output: Arc<OutputCapture>,
    base_fuel_used: u64,
    cached_fuel_used: u64,
    cached_heap_used: u64,
    wasm_active: bool,
}

impl HostCore {
    pub fn new(
        input: &EngineInput,
        limits: Limits,
        driver: Arc<Mutex<ProviderDriver>>,
        output: Arc<OutputCapture>,
    ) -> Result<HostCore, Trap> {
        if limits.heap_limit_bytes == Some(0) {
            return Err(Trap::new(
                TrapKind::Invalid,
                "Limits.heap_limit_bytes Some(0) is refused loud",
            ));
        }
        let mut seen_names = Vec::new();
        let mut seen_symbols = Vec::new();
        for o in &input.offers {
            if seen_names.contains(&o.name) {
                return Err(Trap::new(
                    TrapKind::Invalid,
                    format!("duplicate offer name {}", o.name),
                ));
            }
            if seen_symbols.contains(&o.export_symbol) {
                return Err(Trap::new(
                    TrapKind::Invalid,
                    format!("duplicate offer export symbol {}", o.export_symbol),
                ));
            }
            seen_names.push(o.name.clone());
            seen_symbols.push(o.export_symbol.clone());
        }
        Ok(HostCore {
            offers: input.offers.clone(),
            static_end: input.static_end,
            limits,
            persisted_fuel: limits.fuel,
            clock_mode: ClockMode::Real,
            now_ms: 0,
            driver,
            output,
            base_fuel_used: 0,
            cached_fuel_used: 0,
            cached_heap_used: 0,
            wasm_active: false,
        })
    }

    pub fn boot<R: GuestRuntime>(&mut self, rt: &mut R) -> Result<(), Trap> {
        rt.fuel_set(-1)?;
        rt.fuel_used_set(0)?;
        let heap_limit = match self.limits.heap_limit_bytes {
            None => 0,
            Some(n) => rut_abi::layout::clamp_heap_limit_i64(n),
        };
        rt.runtime_init(self.static_end, heap_limit)?;
        rt.fuel_set(map_fuel(self.persisted_fuel))?;
        if self.now_ms > 0 {
            let _ = rt.advance(self.now_ms as i64)?;
        }
        rt.drain()?;
        self.update_counters(rt);
        Ok(())
    }

    pub fn output_capture(&self) -> Arc<OutputCapture> {
        self.output.clone()
    }

    pub fn driver(&self) -> Arc<Mutex<ProviderDriver>> {
        self.driver.clone()
    }

    pub fn cancel_fuel(&self) -> u64 {
        self.limits.cancel_fuel
    }

    fn update_counters<R: GuestRuntime>(&mut self, rt: &mut R) {
        if let Ok(used) = rt.fuel_used_get() {
            self.cached_fuel_used = self.base_fuel_used.saturating_add(used.max(0) as u64);
        }
        if let Ok(heap) = rt.heap_used() {
            self.cached_heap_used = heap.max(0) as u64;
        }
    }

    pub fn snapshot_fuel_used<R: GuestRuntime>(&mut self, rt: &mut R) {
        if let Ok(used) = rt.fuel_used_get() {
            if used > 0 {
                self.base_fuel_used = self.base_fuel_used.saturating_add(used as u64);
            }
        }
    }

    pub fn clear_fuel_counters(&mut self) {
        self.base_fuel_used = 0;
        self.cached_fuel_used = 0;
        self.cached_heap_used = 0;
    }

    pub fn reset_fuel_default(&mut self) {
        self.persisted_fuel = self.limits.fuel;
    }

    pub fn fuel_used_cached(&self) -> u64 {
        self.cached_fuel_used
    }

    pub fn heap_used_cached(&self) -> u64 {
        self.cached_heap_used
    }

    pub fn take_output_lines(&mut self) -> Vec<String> {
        self.output.take_lines()
    }

    pub fn clock_mode(&mut self, mode: ClockMode) {
        self.clock_mode = mode;
    }

    pub fn set_now(&mut self, now_ms: u64) {
        self.now_ms = now_ms;
    }

    pub fn now_ms(&self) -> u64 {
        self.now_ms
    }

    pub fn set_fuel<R: GuestRuntime>(&mut self, rt: &mut R, fuel: u64) -> Result<(), FuelError> {
        if self.wasm_active {
            return Err(FuelError(
                "set_fuel refused while a wasm call is active".into(),
            ));
        }
        self.persisted_fuel = fuel;
        rt.fuel_set(map_fuel(fuel))
            .map_err(|t| FuelError(format!("set_fuel failed: {}", t.message)))
    }

    fn flush_drops(&self) -> Result<(), Trap> {
        let mut d = self.driver.lock().unwrap();
        d.flush_opaque_drops()
    }

    fn check_host_opaque(v: &HostValue) -> Result<(), Trap> {
        match v {
            HostValue::Opaque(o) => o.assert_current(),
            HostValue::Array(items) => {
                for item in items.iter() {
                    Self::check_host_opaque(&item)?;
                }
                Ok(())
            }
            HostValue::Tuple(items) => {
                for item in items {
                    Self::check_host_opaque(item)?;
                }
                Ok(())
            }
            HostValue::Map(entries) => {
                for (key, value) in entries.iter() {
                    Self::check_host_opaque(&key)?;
                    Self::check_host_opaque(&value)?;
                }
                Ok(())
            }
            HostValue::Option(Some(inner)) => Self::check_host_opaque(inner),
            _ => Ok(()),
        }
    }

    fn encode_offer_args(
        &self,
        offer: &EngineOffer,
        args: &[HostValue],
    ) -> Result<Vec<u8>, HostError> {
        for a in args {
            Self::check_host_opaque(a).map_err(HostError::nonterminal)?;
        }
        let pvals = host_values_to_pvals(&offer.params, args).map_err(HostError::nonterminal)?;
        let driver = self.driver.lock().unwrap();
        let mut mapper = |h: u32| -> Result<u32, Trap> { Ok(driver.retain_for_packet(h)) };
        match encode_normalized_payload(&offer.params, &pvals, &mut mapper) {
            Ok((payload, r)) => Ok(build_packet(RutPacketStatus::Ok, &r, &payload)),
            Err(e) => Err(HostError::nonterminal(e)),
        }
    }

    fn call_offer_inner<R: GuestRuntime>(
        &mut self,
        rt: &mut R,
        offer_name: &str,
        args: &[HostValue],
    ) -> Result<HostValue, HostError> {
        let offer = self
            .offers
            .iter()
            .find(|o| o.name == offer_name)
            .cloned()
            .ok_or_else(|| {
                HostError::nonterminal(Trap::new(
                    TrapKind::Invalid,
                    format!("unknown offer {offer_name}"),
                ))
            })?;
        let packet = self.encode_offer_args(&offer, args)?;
        let len = packet.len() as i32;
        let args_ptr = rt.temp_alloc(len).map_err(HostError::terminal)?;
        if args_ptr <= 0 {
            return Err(HostError::terminal(Trap::new(
                TrapKind::OutOfMemory,
                "offer args temp_alloc failed",
            )));
        }
        rt.write(args_ptr as u32, &packet)
            .map_err(HostError::terminal)?;
        let result_ptr = match rt.call_offer_export(&offer.export_symbol, args_ptr, len) {
            Ok(p) => p,
            Err(e) => return Err(HostError::terminal(e)),
        };
        let free_rc = rt.temp_free(args_ptr).map_err(HostError::terminal)?;
        if free_rc != 0 {
            return Err(HostError::terminal(Trap::new(
                TrapKind::Invalid,
                "rut_runtime_temp_free rejected args buffer",
            )));
        }
        if result_ptr <= 0 {
            return Err(HostError::terminal(Trap::new(
                if result_ptr == 0 {
                    TrapKind::OutOfMemory
                } else {
                    TrapKind::InvalidPacket
                },
                "offer adapter returned invalid packet pointer",
            )));
        }
        let ptr = result_ptr as u32;
        if ptr > rut_abi::layout::MAX_POINTER {
            return Err(HostError::terminal(Trap::new(
                TrapKind::InvalidPacket,
                "offer packet pointer exceeds 2 GiB",
            )));
        }
        let mut hdr_buf = [0u8; PACKET_HEADER_BYTES];
        if let Err(e) = rt.read(ptr, &mut hdr_buf) {
            return Err(HostError::terminal(e));
        }
        let hdr = rut_abi::packet::PacketHeader::decode(&hdr_buf).ok_or_else(|| {
            HostError::terminal(Trap::new(
                TrapKind::InvalidPacket,
                "invalid offer packet header",
            ))
        })?;
        let total = hdr.total_len().ok_or_else(|| {
            HostError::terminal(Trap::new(TrapKind::InvalidPacket, "packet length overflow"))
        })?;
        if total as u64 > rt.size() as u64
            || total > rut_abi::packet::MAX_PROVIDER_RESULT_BYTES + PACKET_HEADER_BYTES
        {
            return Err(HostError::terminal(Trap::new(
                TrapKind::InvalidPacket,
                "offer packet length exceeds guest memory/cap",
            )));
        }
        let mut bytes = vec![0u8; total];
        if let Err(e) = rt.read(ptr, &mut bytes) {
            return Err(HostError::terminal(e));
        }
        let free_pkt = rt.packet_free(result_ptr).map_err(HostError::terminal)?;
        if free_pkt != 0 {
            return Err(HostError::terminal(Trap::new(
                TrapKind::InvalidPacket,
                "rut_runtime_packet_free rejected offer packet",
            )));
        }
        let (hdr, refs, payload) = parse_owned_packet(bytes).map_err(HostError::terminal)?;
        let status = RutPacketStatus::from_u32(hdr.status).ok_or_else(|| {
            HostError::terminal(Trap::new(TrapKind::InvalidPacket, "bad packet status"))
        })?;
        match status {
            RutPacketStatus::Ok => {
                let decoded = {
                    let driver = self.driver.lock().unwrap();
                    driver.decode_and_translate_for_engine(&[offer.ret], payload, &refs)
                };
                match decoded {
                    Ok(mut vals) if vals.len() == 1 => Ok(vals.remove(0)),
                    Ok(_) => Err(HostError::terminal(Trap::new(
                        TrapKind::InvalidPacket,
                        "offer result arity mismatch",
                    ))),
                    Err(_) => {
                        let driver = self.driver.lock().unwrap();
                        driver.drop_packet_refs(&refs);
                        Err(HostError::terminal(Trap::new(
                            TrapKind::InvalidPacket,
                            "offer result packet decode failed",
                        )))
                    }
                }
            }
            RutPacketStatus::Failed => {
                {
                    let driver = self.driver.lock().unwrap();
                    driver.drop_packet_refs(&refs);
                }
                match trap_from_packet_bytes(payload.as_slice()) {
                    Ok(trap) => Err(HostError::nonterminal(trap)),
                    Err(_) => Err(HostError::terminal(Trap::new(
                        TrapKind::InvalidPacket,
                        "invalid FAILED trap packet",
                    ))),
                }
            }
            RutPacketStatus::Cancelled => {
                {
                    let driver = self.driver.lock().unwrap();
                    driver.drop_packet_refs(&refs);
                }
                if !payload.is_empty() {
                    return Err(HostError::terminal(Trap::new(
                        TrapKind::InvalidPacket,
                        "CANCELLED packet has payload",
                    )));
                }
                Err(HostError::nonterminal(Trap::new(
                    TrapKind::Cancelled,
                    "offer cancelled",
                )))
            }
        }
    }

    pub fn call_offer_value<R: GuestRuntime>(
        &mut self,
        rt: &mut R,
        offer_name: &str,
        args: &[HostValue],
    ) -> Result<HostValue, HostError> {
        let pending = rt.pending().map_err(HostError::terminal)?;
        if pending != 0 {
            return Err(HostError::nonterminal(Trap::new(
                TrapKind::Busy,
                "call_offer requires idle (pending tasks exist)",
            )));
        }
        rt.fuel_set(map_fuel(self.persisted_fuel))
            .map_err(HostError::terminal)?;
        self.wasm_active = true;
        let res = self.call_offer_inner(rt, offer_name, args);
        // Every non-terminal offer boundary drains queued guest disposal and
        // cleanup before returning (terminal traps skip drain; reset drops the
        // whole guest memory).
        let res = match res {
            Ok(v) => match rt.drain() {
                Ok(()) => Ok(v),
                Err(e) => Err(HostError::terminal(e)),
            },
            Err(e) if !e.terminal => match rt.drain() {
                Ok(()) => Err(e),
                Err(de) => Err(HostError::terminal(de)),
            },
            Err(e) => Err(e),
        };
        self.wasm_active = false;
        let res = match res {
            Ok(v) => match self.flush_drops() {
                Ok(()) => Ok(v),
                Err(e) => Err(HostError::terminal(e)),
            },
            Err(e) if !e.terminal => match self.flush_drops() {
                Ok(()) => Err(e),
                Err(fe) => Err(HostError::terminal(fe)),
            },
            Err(e) => Err(e),
        };
        match &res {
            Ok(_) => self.update_counters(rt),
            Err(e) if !e.terminal => self.update_counters(rt),
            Err(_) => {}
        }
        res
    }

    fn drive_turns<R: GuestRuntime>(
        &mut self,
        rt: &mut R,
        wait: Wait,
    ) -> Result<DriveOutcome, HostError> {
        let _ = rt
            .advance(self.now_ms as i64)
            .map_err(HostError::terminal)?;
        loop {
            let task = rt.ready().map_err(HostError::terminal)?;
            if task > 0 {
                let poll_fn = rt.task_poll_fn(task).map_err(HostError::terminal)?;
                let fut = rt.task_fut(task).map_err(HostError::terminal)?;
                let state = rt.task_state_ptr(task).map_err(HostError::terminal)?;
                if poll_fn <= 0 || fut <= 0 {
                    return Err(HostError::terminal(Trap::new(
                        TrapKind::Invalid,
                        "invalid task accessors",
                    )));
                }
                let status = rt
                    .poll_selector(poll_fn, fut, state)
                    .map_err(HostError::terminal)?;
                if !(0..=3).contains(&status) {
                    return Err(HostError::terminal(Trap::new(
                        TrapKind::Invalid,
                        "guest rut_poll returned invalid status",
                    )));
                }
                rt.complete_poll(task, status)
                    .map_err(HostError::terminal)?;
                rt.drain().map_err(HostError::terminal)?;
                self.flush_drops().map_err(HostError::terminal)?;
                continue;
            }
            let settles = {
                let mut d = self.driver.lock().unwrap();
                d.poll_host_futures().map_err(HostError::terminal)?
            };
            if !settles.is_empty() {
                for (handle, bytes) in settles {
                    let len = bytes.len() as i32;
                    let ptr = rt.host_buffer(len).map_err(HostError::terminal)?;
                    if ptr <= 0 {
                        return Err(HostError::terminal(Trap::new(
                            TrapKind::OutOfMemory,
                            "rut_runtime_host_buffer returned 0 (OOM)",
                        )));
                    }
                    rt.write(ptr as u32, &bytes).map_err(HostError::terminal)?;
                    let rc = rt
                        .host_future_settle(handle, ptr, len)
                        .map_err(HostError::terminal)?;
                    match rc {
                        0 => {}
                        -1 => {
                            return Err(HostError::terminal(Trap::new(
                                TrapKind::OutOfMemory,
                                "host future settle cleanup OOM",
                            )))
                        }
                        -2 => {
                            return Err(HostError::terminal(Trap::new(
                                TrapKind::InvalidPacket,
                                "host future settle malformed packet",
                            )))
                        }
                        _ => {
                            return Err(HostError::terminal(Trap::new(
                                TrapKind::InvalidPacket,
                                "host future settle invalid result",
                            )))
                        }
                    }
                    rt.drain().map_err(HostError::terminal)?;
                    self.flush_drops().map_err(HostError::terminal)?;
                }
                continue;
            }
            let pending = rt.pending().map_err(HostError::terminal)?;
            if pending <= 0 {
                rt.drain().map_err(HostError::terminal)?;
                self.flush_drops().map_err(HostError::terminal)?;
                return Ok(DriveOutcome::Idle);
            }
            let deadline = rt.next_deadline().map_err(HostError::terminal)?;
            if deadline >= 0 {
                let dl = deadline as u64;
                if self.now_ms >= dl {
                    let woke = rt
                        .advance(self.now_ms as i64)
                        .map_err(HostError::terminal)?;
                    if woke == 0 {
                        // A stale timer entry with no wake would otherwise spin;
                        // treat as no progress only if next_deadline repeats.
                        let next = rt.next_deadline().map_err(HostError::terminal)?;
                        if next == deadline {
                            self.flush_drops().map_err(HostError::terminal)?;
                            return Ok(DriveOutcome::Unwakeable);
                        }
                    }
                    continue;
                }
                if wait == Wait::Block && self.clock_mode == ClockMode::Real {
                    let ms = dl.saturating_sub(self.now_ms).min(60_000);
                    std::thread::sleep(Duration::from_millis(ms));
                    self.now_ms = dl;
                    let _ = rt
                        .advance(self.now_ms as i64)
                        .map_err(HostError::terminal)?;
                    continue;
                }
                self.flush_drops().map_err(HostError::terminal)?;
                return Ok(DriveOutcome::Blocked {
                    next_deadline: Some(dl),
                });
            }
            let (running, wakeable, unwakeable) = {
                let d = self.driver.lock().unwrap();
                (
                    d.has_running_host_futures(),
                    d.has_wakeable_running(),
                    d.has_unwakeable_running(),
                )
            };
            if running {
                if unwakeable {
                    self.flush_drops().map_err(HostError::terminal)?;
                    return Ok(DriveOutcome::Unwakeable);
                }
                if wakeable {
                    if wait == Wait::Block && self.clock_mode == ClockMode::Real {
                        std::thread::sleep(Duration::from_millis(1));
                        continue;
                    }
                    self.flush_drops().map_err(HostError::terminal)?;
                    return Ok(DriveOutcome::Blocked {
                        next_deadline: None,
                    });
                }
            }
            self.flush_drops().map_err(HostError::terminal)?;
            return Ok(DriveOutcome::Unwakeable);
        }
    }

    pub fn drive<R: GuestRuntime>(
        &mut self,
        rt: &mut R,
        wait: Wait,
    ) -> Result<DriveOutcome, HostError> {
        self.wasm_active = true;
        let res = self.drive_turns(rt, wait);
        self.wasm_active = false;
        match res {
            Ok(o) => {
                self.update_counters(rt);
                Ok(o)
            }
            Err(e) => {
                if !e.terminal {
                    self.update_counters(rt);
                }
                Err(e)
            }
        }
    }

    pub fn cancel_all<R: GuestRuntime>(&mut self, rt: &mut R) -> Result<(), HostError> {
        self.wasm_active = true;
        let saved_fuel = rt.fuel_get().map_err(HostError::terminal)?;
        let saved_used = rt.fuel_used_get().map_err(HostError::terminal)?;
        rt.fuel_set(map_fuel(self.limits.cancel_fuel))
            .map_err(HostError::terminal)?;
        let res = (|| -> Result<(), HostError> {
            let _ = rt.cancel_all().map_err(HostError::terminal)?;
            {
                let mut d = self.driver.lock().unwrap();
                d.cancel_all_host_futures().map_err(HostError::terminal)?;
            }
            match self.drive_turns(rt, Wait::NonBlock)? {
                DriveOutcome::Idle => {}
                _ => {
                    let pending = rt.pending().map_err(HostError::terminal)?;
                    if pending != 0 {
                        return Err(HostError::terminal(Trap::new(
                            TrapKind::UnwakeablePending,
                            "cancel_all did not reach idle",
                        )));
                    }
                }
            }
            Ok(())
        })();
        // Restore session counters; cancel fuel is not charged to the session.
        let _ = rt.fuel_set(saved_fuel);
        let _ = rt.fuel_used_set(saved_used);
        self.wasm_active = false;
        if res.is_ok() {
            self.cached_fuel_used = self.base_fuel_used.saturating_add(saved_used.max(0) as u64);
            self.update_counters(rt);
        } else {
            self.cached_fuel_used = self.base_fuel_used.saturating_add(saved_used.max(0) as u64);
        }
        res
    }

    pub fn ordered_provider_reset(&self) -> Result<(), Trap> {
        let mut d = self.driver.lock().unwrap();
        d.ordered_reset()
    }

    pub fn running_host_futures(&self) -> bool {
        self.driver.lock().unwrap().has_running_host_futures()
    }

    /// Read the runtime's current pending tasks (used by `HostEngine::pending`
    /// at operation boundaries is cached by the engine adapter).
    pub fn cached_host_future_status(&self) -> bool {
        self.running_host_futures()
    }

    pub fn host_future_status_const() -> i32 {
        HostFutureStatus::Running as i32
    }
}
