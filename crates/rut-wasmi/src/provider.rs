//! Web-wasm provider instance adapter for wasmi: one provider core module in
//! its own wasmi Store/Memory, fixed ABI v1 exports and declared browser
//! capability imports.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use rut_abi::capabilities::{
    self, RutFetchTakeStatus, BROWSER_CONSOLE_IMPORT_MODULE, BROWSER_FETCH_IMPORT_MODULE,
    CONSOLE_ERROR, CONSOLE_LOG, FETCH_CANCEL, FETCH_RESULT_LEN, FETCH_START, FETCH_STATUS,
    FETCH_TAKE,
};
use rut_abi::layout::MAX_POINTER;
use rut_abi::packet::{
    encode_trap_packet, ProviderResultStatus, ResultBlockHeader, MAX_ENCODED_TRAP_PACKET_BYTES,
    MAX_PROVIDER_RESULT_BYTES, RESULT_BLOCK_HEADER_BYTES,
};
use rut_abi::provider::{MEMORY_EXPORT, PROVIDER_API_MODULE, WAKE_IMPORT};
use rut_host::{
    CapabilityHost, OutputCapture, ProviderAsyncPoll, ProviderAsyncStart, ProviderFactory,
    ProviderInstance, ProviderLoadInfo, ProviderOutcome, Trap, TrapKind, WakeSource,
};
use wasmi::{Caller, Engine, Instance, Linker, Memory, Module, Store};

#[derive(Default)]
struct ProviderWakeState {
    current_fut: u32,
    fetch_by_fut: BTreeMap<u32, Vec<i32>>,
    registered: Vec<u32>,
}

pub(crate) struct WasmiProviderFactory {
    engine: Engine,
    cap_host: Arc<dyn CapabilityHost>,
    output: Arc<OutputCapture>,
}

impl WasmiProviderFactory {
    pub(crate) fn new(
        engine: Engine,
        cap_host: Arc<dyn CapabilityHost>,
        output: Arc<OutputCapture>,
    ) -> WasmiProviderFactory {
        WasmiProviderFactory {
            engine,
            cap_host,
            output,
        }
    }
}

type ProviderResult = Result<Box<dyn ProviderInstance>, Trap>;

fn proto(msg: impl Into<String>) -> Trap {
    Trap::new(TrapKind::ProviderProtocol, msg)
}

fn reset_err(msg: impl Into<String>) -> Trap {
    Trap::new(TrapKind::ProviderResetRequired, msg)
}

fn failed_outcome(msg: &str) -> ProviderOutcome {
    let mut buf = vec![0u8; MAX_ENCODED_TRAP_PACKET_BYTES];
    let (n, _) = encode_trap_packet(
        TrapKind::ProviderProtocol.as_u32(),
        None,
        msg.as_bytes(),
        &[],
        false,
        &mut buf,
    )
    .unwrap_or((0, false));
    buf.truncate(n);
    ProviderOutcome {
        status: ProviderResultStatus::Failed as u32,
        refs: Vec::new(),
        payload: buf,
    }
}

enum BlockRead {
    Missing,
    Malformed,
    Value {
        ptr: i32,
        status: u32,
        payload: Vec<u8>,
    },
}

impl ProviderFactory for WasmiProviderFactory {
    fn create(&self, info: &ProviderLoadInfo) -> ProviderResult {
        if info.record.kind != rut_abi::provider::ProviderKind::WebWasm {
            return Err(proto(format!(
                "rut-wasmi can only load web-wasm providers, got {}",
                info.record.kind.name()
            )));
        }
        rut_wasmcheck::validate_provider_wasm(
            &info.record.artifact_bytes,
            &rut_wasmcheck::ProviderExpectations::new(&info.allowed_capabilities),
        )
        .map_err(|e| {
            proto(format!(
                "provider {} kind {} target {} validation failed: {e}",
                info.record.package_name,
                info.record.kind.name(),
                info.record.target
            ))
        })?;
        let module = Module::new(&self.engine, &info.record.artifact_bytes)
            .map_err(|e| proto(format!("provider module compile failed: {e}")))?;
        let mut store = Store::new(&self.engine, ());
        let wakes = Arc::new(Mutex::new(Vec::<u32>::new()));
        let wake_state = Arc::new(Mutex::new(ProviderWakeState::default()));
        let mut linker: Linker<()> = Linker::new(&self.engine);
        let wakes_wake = wakes.clone();
        let state_wake = wake_state.clone();
        linker
            .func_wrap(
                PROVIDER_API_MODULE,
                WAKE_IMPORT,
                move |fut_id: i32| -> i32 {
                    if fut_id <= 0 {
                        return -1;
                    }
                    wakes_wake.lock().unwrap().push(fut_id as u32);
                    let mut st = state_wake.lock().unwrap();
                    if !st.registered.contains(&(fut_id as u32)) {
                        st.registered.push(fut_id as u32);
                    }
                    0
                },
            )
            .map_err(|e| proto(format!("provider linker wake: {e}")))?;
        define_console(&mut linker, self.cap_host.clone(), self.output.clone())?;
        define_fetch(&mut linker, self.cap_host.clone(), wake_state.clone())?;

        let instance = linker
            .instantiate_and_start(&mut store, &module)
            .map_err(|e| proto(format!("provider instantiation failed: {e}")))?;
        let memory = instance
            .get_memory(&store, MEMORY_EXPORT)
            .ok_or_else(|| proto("provider missing exported memory"))?;
        // abi/init export checks
        let abi = instance
            .get_typed_func::<(), i32>(&store, rut_abi::provider::EXPORT_ABI_V1)
            .map_err(|e| proto(format!("provider missing abi export: {e}")))?;
        let abi_v = abi
            .call(&mut store, ())
            .map_err(|e| proto(format!("provider abi export trapped: {e}")))?;
        if abi_v != 1 {
            return Err(proto(format!(
                "provider {} abi version {abi_v} (want 1)",
                info.record.package_name
            )));
        }
        let init = instance
            .get_typed_func::<(), i32>(&store, rut_abi::provider::EXPORT_INIT_V1)
            .map_err(|e| proto(format!("provider missing init export: {e}")))?;
        let init_v = init
            .call(&mut store, ())
            .map_err(|e| proto(format!("provider init trapped: {e}")))?;
        if init_v != 0 {
            return Err(proto(format!(
                "provider {} init failed with {init_v}",
                info.record.package_name
            )));
        }
        Ok(Box::new(WasmiProviderInstance {
            store,
            instance,
            memory,
            wakes,
            wake_state,
            cap_host: self.cap_host.clone(),
        }))
    }
}

fn define_console(
    linker: &mut Linker<()>,
    cap: Arc<dyn CapabilityHost>,
    output: Arc<OutputCapture>,
) -> Result<(), Trap> {
    let cap_log = cap.clone();
    let out_log = output.clone();
    linker
        .func_wrap(
            BROWSER_CONSOLE_IMPORT_MODULE,
            CONSOLE_LOG,
            move |caller: Caller<'_, ()>, ptr: i32, len: i32| -> Result<(), wasmi::Error> {
                let bytes = read_provider_memory(&caller, ptr, len)?;
                let line = std::str::from_utf8(&bytes)
                    .map_err(|_| wasmi::Error::new("console log invalid utf-8"))?
                    .to_owned();
                out_log.push_line(line.clone());
                cap_log.console_log(&line);
                Ok(())
            },
        )
        .map_err(|e| proto(format!("console link log: {e}")))?;
    let cap_err = cap;
    let out_err = output;
    linker
        .func_wrap(
            BROWSER_CONSOLE_IMPORT_MODULE,
            CONSOLE_ERROR,
            move |caller: Caller<'_, ()>, ptr: i32, len: i32| -> Result<(), wasmi::Error> {
                let bytes = read_provider_memory(&caller, ptr, len)?;
                let line = std::str::from_utf8(&bytes)
                    .map_err(|_| wasmi::Error::new("console error invalid utf-8"))?
                    .to_owned();
                out_err.push_line(line.clone());
                cap_err.console_error(&line);
                Ok(())
            },
        )
        .map_err(|e| proto(format!("console link error: {e}")))?;
    Ok(())
}

fn define_fetch(
    linker: &mut Linker<()>,
    cap: Arc<dyn CapabilityHost>,
    wake_state: Arc<Mutex<ProviderWakeState>>,
) -> Result<(), Trap> {
    let c = cap.clone();
    let state_start = wake_state.clone();
    linker
        .func_wrap(
            BROWSER_FETCH_IMPORT_MODULE,
            FETCH_START,
            move |caller: Caller<'_, ()>,
                  method_ptr: i32,
                  method_len: i32,
                  url_ptr: i32,
                  url_len: i32,
                  headers_ptr: i32,
                  headers_len: i32,
                  body_ptr: i32,
                  body_len: i32|
                  -> Result<i32, wasmi::Error> {
                let method = read_utf8(&caller, method_ptr, method_len)?;
                let url = read_utf8(&caller, url_ptr, url_len)?;
                let headers_bytes = read_provider_memory(&caller, headers_ptr, headers_len)?;
                let (headers_len_used, count) = capabilities::headers_packet_len(&headers_bytes)
                    .ok_or_else(|| wasmi::Error::new("fetch headers packet malformed"))?;
                if headers_len_used != headers_bytes.len() {
                    return Err(wasmi::Error::new("fetch headers packet trailing bytes"));
                }
                let mut headers = Vec::with_capacity(count as usize);
                let mut at = 4usize;
                for _ in 0..count {
                    let nlen = u32::from_le_bytes([
                        headers_bytes[at],
                        headers_bytes[at + 1],
                        headers_bytes[at + 2],
                        headers_bytes[at + 3],
                    ]) as usize;
                    at += 4;
                    let name = std::str::from_utf8(&headers_bytes[at..at + nlen])
                        .map_err(|_| wasmi::Error::new("fetch header name invalid utf-8"))?
                        .to_owned();
                    at += nlen;
                    let vlen = u32::from_le_bytes([
                        headers_bytes[at],
                        headers_bytes[at + 1],
                        headers_bytes[at + 2],
                        headers_bytes[at + 3],
                    ]) as usize;
                    at += 4;
                    let value = std::str::from_utf8(&headers_bytes[at..at + vlen])
                        .map_err(|_| wasmi::Error::new("fetch header value invalid utf-8"))?
                        .to_owned();
                    at += vlen;
                    headers.push((name, value));
                }
                let body = read_provider_memory(&caller, body_ptr, body_len)?;
                let id = c.fetch_start(&method, &url, &headers, &body);
                if id > 0 {
                    let mut st = state_start.lock().unwrap();
                    let current_fut = st.current_fut;
                    if current_fut != 0 {
                        st.fetch_by_fut.entry(current_fut).or_default().push(id);
                    }
                }
                Ok(id)
            },
        )
        .map_err(|e| proto(format!("fetch link start: {e}")))?;
    let c = cap.clone();
    linker
        .func_wrap(
            BROWSER_FETCH_IMPORT_MODULE,
            FETCH_STATUS,
            move |id: i32| -> i32 { c.fetch_status(id) },
        )
        .map_err(|e| proto(format!("fetch link status: {e}")))?;
    let c = cap.clone();
    linker
        .func_wrap(
            BROWSER_FETCH_IMPORT_MODULE,
            FETCH_RESULT_LEN,
            move |id: i32| -> i64 { c.fetch_result_len(id) },
        )
        .map_err(|e| proto(format!("fetch link result_len: {e}")))?;
    let c = cap.clone();
    let state_take = wake_state.clone();
    linker
        .func_wrap(
            BROWSER_FETCH_IMPORT_MODULE,
            FETCH_TAKE,
            move |mut caller: Caller<'_, ()>,
                  id: i32,
                  out_ptr: i32,
                  out_cap: i32|
                  -> Result<i32, wasmi::Error> {
                if !(0..=16 * 1024 * 1024).contains(&out_cap) {
                    return Ok(RutFetchTakeStatus::Invalid.as_i32());
                }
                let mut buf = vec![0u8; out_cap as usize];
                let (status, required) = c.fetch_take(id, &mut buf);
                if status == RutFetchTakeStatus::Ok.as_i32()
                    || status == RutFetchTakeStatus::Failed.as_i32()
                {
                    forget_fetch(&state_take, id);
                }
                if status == RutFetchTakeStatus::NeedMore.as_i32() {
                    return Ok(status);
                }
                if status == RutFetchTakeStatus::Ok.as_i32()
                    || status == RutFetchTakeStatus::Failed.as_i32()
                {
                    if required < 0 || required > out_cap as i64 {
                        return Ok(RutFetchTakeStatus::NeedMore.as_i32());
                    }
                    if required > 0 {
                        let mem = caller
                            .get_export(MEMORY_EXPORT)
                            .and_then(|e| e.into_memory())
                            .ok_or_else(|| wasmi::Error::new("provider missing memory"))?;
                        mem.write(&mut caller, out_ptr as usize, &buf[..required as usize])
                            .map_err(|e| {
                                wasmi::Error::new(format!("fetch take memory write: {e}"))
                            })?;
                    }
                    return Ok(status);
                }
                Ok(status)
            },
        )
        .map_err(|e| proto(format!("fetch link take: {e}")))?;
    let state_cancel = wake_state;
    linker
        .func_wrap(BROWSER_FETCH_IMPORT_MODULE, FETCH_CANCEL, move |id: i32| {
            forget_fetch(&state_cancel, id);
            cap.fetch_cancel(id);
        })
        .map_err(|e| proto(format!("fetch link cancel: {e}")))?;
    Ok(())
}

fn forget_fetch(wake_state: &Mutex<ProviderWakeState>, id: i32) {
    let mut st = wake_state.lock().unwrap();
    for ids in st.fetch_by_fut.values_mut() {
        ids.retain(|&x| x != id);
    }
    st.fetch_by_fut.retain(|_, ids| !ids.is_empty());
}

fn read_provider_memory(
    caller: &Caller<'_, ()>,
    ptr: i32,
    len: i32,
) -> Result<Vec<u8>, wasmi::Error> {
    if len < 0 {
        return Err(wasmi::Error::new("provider memory length invalid"));
    }
    if len == 0 {
        return Ok(Vec::new());
    }
    if ptr <= 0 || ptr as u32 > MAX_POINTER {
        return Err(wasmi::Error::new("provider memory pointer invalid"));
    }
    let mem = caller
        .get_export(MEMORY_EXPORT)
        .and_then(|e| e.into_memory())
        .ok_or_else(|| wasmi::Error::new("provider missing memory"))?;
    let start = ptr as usize;
    let end = start
        .checked_add(len as usize)
        .ok_or_else(|| wasmi::Error::new("provider memory range overflow"))?;
    if end > mem.data_size(caller) {
        return Err(wasmi::Error::new("provider memory range out of bounds"));
    }
    let mut buf = vec![0u8; len as usize];
    mem.read(caller, start, &mut buf)
        .map_err(|e| wasmi::Error::new(format!("provider memory read: {e}")))?;
    Ok(buf)
}

fn read_utf8(caller: &Caller<'_, ()>, ptr: i32, len: i32) -> Result<String, wasmi::Error> {
    let bytes = read_provider_memory(caller, ptr, len)?;
    String::from_utf8(bytes).map_err(|_| wasmi::Error::new("capability string invalid utf-8"))
}

struct WasmiProviderInstance {
    store: Store<()>,
    instance: Instance,
    memory: Memory,
    wakes: Arc<Mutex<Vec<u32>>>,
    wake_state: Arc<Mutex<ProviderWakeState>>,
    cap_host: Arc<dyn CapabilityHost>,
}

impl WasmiProviderInstance {
    fn invoke_i32_0(&mut self, name: &str) -> Result<i32, wasmi::Error> {
        let f = self
            .instance
            .get_typed_func::<(), i32>(&self.store, name)
            .map_err(|e| wasmi::Error::new(format!("provider export {name}: {e}")))?;
        f.call(&mut self.store, ())
    }

    fn invoke_i32_1(&mut self, name: &str, a: i32) -> Result<i32, wasmi::Error> {
        let f = self
            .instance
            .get_typed_func::<(i32,), i32>(&self.store, name)
            .map_err(|e| wasmi::Error::new(format!("provider export {name}: {e}")))?;
        f.call(&mut self.store, (a,))
    }

    fn invoke_alloc(&mut self, len: i32) -> Result<i32, wasmi::Error> {
        self.invoke_i32_1(rut_abi::provider::EXPORT_ALLOC_V1, len)
    }

    fn invoke_free(&mut self, ptr: i32, len: i32) -> Result<i32, wasmi::Error> {
        let f = self
            .instance
            .get_typed_func::<(i32, i32), i32>(&self.store, rut_abi::provider::EXPORT_FREE_V1)
            .map_err(|e| wasmi::Error::new(format!("provider free export: {e}")))?;
        f.call(&mut self.store, (ptr, len))
    }

    fn write_args(&mut self, ptr: i32, args: &[u8]) -> Result<(), wasmi::Error> {
        if args.is_empty() {
            return Ok(());
        }
        if ptr <= 0 || ptr as u32 > MAX_POINTER {
            return Err(wasmi::Error::new("provider args pointer invalid"));
        }
        self.memory
            .write(&mut self.store, ptr as usize, args)
            .map_err(|e| wasmi::Error::new(format!("provider args write: {e}")))
    }

    fn prepare_args(&mut self, args: &[u8]) -> Result<PreparedArgs, String> {
        let len = args.len() as i32;
        let ptr = if len > 0 {
            self.invoke_alloc(len)
                .map_err(|e| format!("provider alloc trapped: {e}"))?
        } else {
            0
        };
        if len > 0 {
            if ptr <= 0 {
                return Err("provider alloc returned 0/failure (OOM)".to_owned());
            }
            if let Err(e) = self.write_args(ptr, args) {
                return Err(format!("provider args write failed: {e}"));
            }
        }
        Ok(PreparedArgs { ptr, len })
    }

    fn free_args(&mut self, prepared: &PreparedArgs) -> Result<(), Trap> {
        if prepared.len > 0 && prepared.ptr > 0 {
            match self.invoke_free(prepared.ptr, prepared.len) {
                Ok(0) => {}
                Ok(rc) => {
                    return Err(reset_err(format!(
                        "provider free returned negative/nonzero status {rc}"
                    )))
                }
                Err(e) => return Err(reset_err(format!("provider free trapped: {e}"))),
            }
        }
        Ok(())
    }

    fn validate_ptr(&self, ptr: i32) -> bool {
        ptr >= 16 && (ptr as u32) <= MAX_POINTER && (ptr as u32).is_multiple_of(8)
    }

    fn read_block(&mut self, ptr: i32) -> Result<BlockRead, Trap> {
        if !self.validate_ptr(ptr) {
            return Ok(BlockRead::Missing);
        }
        let mem_size = self.memory.data_size(&self.store);
        let p = ptr as usize;
        let Some(header_end) = p.checked_add(RESULT_BLOCK_HEADER_BYTES) else {
            return Ok(BlockRead::Missing);
        };
        if header_end > mem_size {
            return Ok(BlockRead::Missing);
        }
        let mut hdr_bytes = [0u8; RESULT_BLOCK_HEADER_BYTES];
        if self.memory.read(&self.store, p, &mut hdr_bytes).is_err() {
            return Ok(BlockRead::Missing);
        }
        let Some(hdr) = ResultBlockHeader::decode(&hdr_bytes) else {
            return Ok(BlockRead::Malformed);
        };
        let plen = hdr.payload_len as usize;
        if plen > MAX_PROVIDER_RESULT_BYTES {
            return Ok(BlockRead::Missing);
        }
        let Some(end) = p
            .checked_add(RESULT_BLOCK_HEADER_BYTES)
            .and_then(|x| x.checked_add(plen))
        else {
            return Ok(BlockRead::Missing);
        };
        if end > mem_size {
            return Ok(BlockRead::Missing);
        }
        let mut payload = vec![0u8; plen];
        if let Err(e) = self
            .memory
            .read(&self.store, p + RESULT_BLOCK_HEADER_BYTES, &mut payload)
        {
            return Err(proto(format!("provider block payload read failed: {e}")));
        }
        Ok(BlockRead::Value {
            ptr,
            status: hdr.status,
            payload,
        })
    }

    fn outcome_from_block(&mut self, block: BlockRead) -> Result<ProviderOutcome, Trap> {
        match block {
            BlockRead::Missing => Ok(failed_outcome("provider returned missing result block")),
            BlockRead::Malformed => Ok(failed_outcome("malformed provider result block header")),
            BlockRead::Value {
                ptr,
                status,
                payload,
            } => {
                self.result_free(ptr as u64)?;
                Ok(ProviderOutcome {
                    status,
                    refs: Vec::new(),
                    payload,
                })
            }
        }
    }

    fn result_free(&mut self, ptr: u64) -> Result<(), Trap> {
        if ptr == 0 || ptr > i32::MAX as u64 {
            return Err(reset_err("provider result_free invalid pointer"));
        }
        match self.invoke_i32_1(rut_abi::provider::EXPORT_RESULT_FREE_V1, ptr as i32) {
            Ok(0) => Ok(()),
            Ok(rc) => Err(reset_err(format!("provider result_free returned {rc}"))),
            Err(e) => Err(reset_err(format!("provider result_free trapped: {e}"))),
        }
    }
}

struct PreparedArgs {
    ptr: i32,
    len: i32,
}

impl ProviderInstance for WasmiProviderInstance {
    fn call(&mut self, row_hash: u64, args: &[u8]) -> Result<ProviderOutcome, Trap> {
        let prepared = match self.prepare_args(args) {
            Ok(p) => p,
            Err(msg) => return Ok(failed_outcome(&msg)),
        };
        let call_res = {
            let f = self
                .instance
                .get_typed_func::<(i64, i32, i32), i32>(
                    &self.store,
                    rut_abi::provider::EXPORT_CALL_V1,
                )
                .map_err(|e| proto(format!("provider call export: {e}")))?;
            f.call(
                &mut self.store,
                (row_hash as i64, prepared.ptr, prepared.len),
            )
        };
        let free_res = self.free_args(&prepared);
        free_res?;
        match call_res {
            Err(e) => Ok(failed_outcome(&format!("provider call trapped: {e}"))),
            Ok(ptr) => {
                let block = self.read_block(ptr)?;
                self.outcome_from_block(block)
            }
        }
    }

    fn call_async(
        &mut self,
        row_hash: u64,
        args: &[u8],
        fut_id: u32,
    ) -> Result<ProviderAsyncStart, Trap> {
        let prepared = match self.prepare_args(args) {
            Ok(p) => p,
            Err(msg) => return Ok(ProviderAsyncStart::StartupFailed(msg)),
        };
        self.wake_state.lock().unwrap().current_fut = fut_id;
        let call_res = {
            let f = self
                .instance
                .get_typed_func::<(i64, i32, i32, i32), i32>(
                    &self.store,
                    rut_abi::provider::EXPORT_CALL_ASYNC_V1,
                )
                .map_err(|e| proto(format!("provider call_async export: {e}")))?;
            f.call(
                &mut self.store,
                (row_hash as i64, prepared.ptr, prepared.len, fut_id as i32),
            )
        };
        self.wake_state.lock().unwrap().current_fut = 0;
        self.free_args(&prepared)?;
        match call_res {
            Err(e) => Ok(ProviderAsyncStart::StartupFailed(format!(
                "provider call_async trapped: {e}"
            ))),
            Ok(0) => Ok(ProviderAsyncStart::Registered),
            Ok(rc) => Ok(ProviderAsyncStart::StartupFailed(format!(
                "provider call_async returned invalid status {rc}"
            ))),
        }
    }

    fn poll_async(&mut self, fut_id: u32) -> Result<ProviderAsyncPoll, Trap> {
        self.wake_state.lock().unwrap().current_fut = fut_id;
        let res = self.invoke_i32_1(rut_abi::provider::EXPORT_POLL_ASYNC_V1, fut_id as i32);
        self.wake_state.lock().unwrap().current_fut = 0;
        match res {
            Err(e) => Ok(ProviderAsyncPoll::Ready(failed_outcome(&format!(
                "provider poll_async trapped: {e}"
            )))),
            Ok(0) => Ok(ProviderAsyncPoll::Pending),
            Ok(ptr) if ptr < 0 => Ok(ProviderAsyncPoll::Ready(failed_outcome(&format!(
                "provider poll_async returned {ptr}"
            )))),
            Ok(ptr) => {
                let block = self.read_block(ptr)?;
                Ok(ProviderAsyncPoll::Ready(self.outcome_from_block(block)?))
            }
        }
    }

    fn cancel_async(&mut self, fut_id: u32) -> Result<(), Trap> {
        let fetch_ids = self
            .wake_state
            .lock()
            .unwrap()
            .fetch_by_fut
            .remove(&fut_id)
            .unwrap_or_default();
        let res = match self.invoke_i32_1(rut_abi::provider::EXPORT_CANCEL_ASYNC_V1, fut_id as i32)
        {
            Ok(0) => Ok(()),
            Ok(rc) => Err(reset_err(format!("provider cancel_async returned {rc}"))),
            Err(e) => Err(reset_err(format!("provider cancel_async trapped: {e}"))),
        };
        for id in fetch_ids {
            self.cap_host.fetch_cancel(id);
        }
        res
    }

    fn opaque_drop(&mut self, local: u32) -> Result<(), Trap> {
        match self.invoke_i32_1(rut_abi::provider::EXPORT_OPAQUE_DROP_V1, local as i32) {
            Ok(0) => Ok(()),
            Ok(rc) => Err(reset_err(format!("provider opaque_drop returned {rc}"))),
            Err(e) => Err(reset_err(format!("provider opaque_drop trapped: {e}"))),
        }
    }

    fn describe(&mut self) -> Result<Vec<u8>, Trap> {
        let ptr = match self.invoke_i32_0(rut_abi::provider::EXPORT_DESCRIBE_V1) {
            Ok(p) => p,
            Err(e) => return Err(proto(format!("provider describe trapped: {e}"))),
        };
        if ptr <= 0 {
            return Err(proto(format!(
                "provider describe returned invalid pointer {ptr}"
            )));
        }
        let block = self.read_block(ptr)?;
        let BlockRead::Value {
            ptr,
            status,
            payload,
        } = block
        else {
            return Err(proto("provider describe returned malformed/missing block"));
        };
        if status != 0 {
            return Err(proto("provider describe block status is not OK"));
        }
        self.result_free(ptr as u64)?;
        Ok(payload)
    }

    fn reset(&mut self) -> Result<(), Trap> {
        let fetch_ids: Vec<i32> = {
            let st = self.wake_state.lock().unwrap();
            st.fetch_by_fut.values().flatten().copied().collect()
        };
        for id in fetch_ids {
            self.cap_host.fetch_cancel(id);
        }
        *self.wake_state.lock().unwrap() = ProviderWakeState::default();
        self.wakes.lock().unwrap().clear();
        match self.invoke_i32_0(rut_abi::provider::EXPORT_RESET_V1) {
            Ok(0) => Ok(()),
            Ok(rc) => Err(reset_err(format!("provider reset returned {rc}"))),
            Err(e) => Err(reset_err(format!("provider reset trapped: {e}"))),
        }
    }

    fn take_wakes(&mut self) -> Vec<u32> {
        std::mem::take(&mut *self.wakes.lock().unwrap())
    }

    fn future_wake_sources(&mut self, fut_id: u32) -> Vec<WakeSource> {
        let st = self.wake_state.lock().unwrap();
        let mut out = Vec::new();
        if st.registered.contains(&fut_id) {
            out.push(WakeSource::WebWake);
        }
        if let Some(ids) = st.fetch_by_fut.get(&fut_id) {
            for &id in ids {
                out.push(WakeSource::BrowserFetch(id));
            }
        }
        out
    }
}
