//! Native-engine provider loaders: synchronous wasi preview1 providers (own
//! wasmtime Store with the preview1 linker) and allowlisted native providers
//! (in-memory extraction + dlopen + wake vtable).

use std::sync::Arc;

use rut_abi::layout::MAX_POINTER;
use rut_abi::packet::{ResultBlockHeader, MAX_PROVIDER_RESULT_BYTES, RESULT_BLOCK_HEADER_BYTES};
use rut_abi::provider::{
    ProviderKind, EXPORT_ABI_V1, EXPORT_ALLOC_V1, EXPORT_CALL_V1, EXPORT_DESCRIBE_V1,
    EXPORT_FREE_V1, EXPORT_INIT_V1, EXPORT_OPAQUE_DROP_V1, EXPORT_RESET_V1, EXPORT_RESULT_FREE_V1,
    MEMORY_EXPORT,
};
use rut_host::{
    ProviderFactory, ProviderInstance, ProviderLoadInfo, ProviderPolicy, RawAsyncStart, RawBlock,
    RawOutcome, RawPollOutcome, Trap, TrapKind,
};
use wasmtime::{Instance, Linker, Memory, Module, Store};
use wasmtime_wasi::p1::WasiP1Ctx;
use wasmtime_wasi::p2::pipe::MemoryOutputPipe;
use wasmtime_wasi::{FsPerms, WasiCtxBuilder};

use crate::native::NativeProviderInstance;

struct WasiStoreData {
    wasi: WasiP1Ctx,
}

pub(crate) struct WasmtimeProviderFactory {
    engine: wasmtime::Engine,
    policy: ProviderPolicy,
    output: Arc<rut_host::OutputCapture>,
}

impl WasmtimeProviderFactory {
    pub(crate) fn new(
        engine: wasmtime::Engine,
        policy: ProviderPolicy,
        output: Arc<rut_host::OutputCapture>,
    ) -> WasmtimeProviderFactory {
        WasmtimeProviderFactory {
            engine,
            policy,
            output,
        }
    }
}

fn proto(msg: impl Into<String>) -> Trap {
    Trap::new(TrapKind::ProviderProtocol, msg)
}

fn reset_err(msg: impl Into<String>) -> Trap {
    Trap::new(TrapKind::ProviderResetRequired, msg)
}

impl ProviderFactory for WasmtimeProviderFactory {
    fn create(&self, info: &ProviderLoadInfo) -> Result<Box<dyn ProviderInstance>, Trap> {
        match info.record.kind {
            ProviderKind::Wasi => {
                let inst =
                    WasmtimeProviderInstance::load(&self.engine, &self.policy, &self.output, info)?;
                Ok(Box::new(inst))
            }
            ProviderKind::Native => {
                let r = &info.record;
                if !self
                    .policy
                    .native_allowed(&r.package_name, r.package_hash, r.artifact_sha256)
                {
                    return Err(proto(format!(
                        "native provider {} spec {:016x} is not allowlisted",
                        r.package_name, r.package_hash
                    )));
                }
                let tag = format!("{}-{:016x}", r.package_name, r.package_hash);
                let inst = NativeProviderInstance::load(&r.artifact_bytes, &tag)?;
                Ok(Box::new(inst))
            }
            ProviderKind::WebWasm => Err(proto("native engine never loads web-wasm providers")),
        }
    }
}

struct WasmtimeProviderInstance {
    store: Store<WasiStoreData>,
    instance: Instance,
    memory: Memory,
    stdout: MemoryOutputPipe,
    stderr: MemoryOutputPipe,
    stdout_seen: usize,
    stderr_seen: usize,
    stdout_pending: Vec<u8>,
    stderr_pending: Vec<u8>,
    output: Arc<rut_host::OutputCapture>,
}

fn feed_lines(data: &[u8], pending: &mut Vec<u8>, output: &Arc<rut_host::OutputCapture>) {
    pending.extend_from_slice(data);
    while let Some(pos) = pending.iter().position(|&b| b == b'\n') {
        let line: Vec<u8> = pending.drain(..=pos).collect();
        let mut slice = &line[..line.len() - 1];
        if slice.ends_with(b"\r") {
            slice = &slice[..slice.len() - 1];
        }
        output.push_line(String::from_utf8_lossy(slice).into_owned());
    }
}

impl WasmtimeProviderInstance {
    fn load(
        engine: &wasmtime::Engine,
        policy: &ProviderPolicy,
        output: &Arc<rut_host::OutputCapture>,
        info: &ProviderLoadInfo,
    ) -> Result<WasmtimeProviderInstance, Trap> {
        let r = &info.record;
        rut_wasmcheck::validate_provider_wasm(
            &r.artifact_bytes,
            &rut_wasmcheck::ProviderExpectations::new(&info.allowed_capabilities),
        )
        .map_err(|e| {
            proto(format!(
                "provider {} kind {} target {} validation failed: {e}",
                r.package_name,
                r.kind.name(),
                r.target
            ))
        })?;
        let module = Module::new(engine, &r.artifact_bytes)
            .map_err(|e| proto(format!("wasi provider module compile failed: {e}")))?;
        let stdout = MemoryOutputPipe::new(16 * 1024 * 1024);
        let stderr = MemoryOutputPipe::new(16 * 1024 * 1024);
        let mut builder = WasiCtxBuilder::new();
        builder.args(&["rut-provider"]);
        builder.stdout(stdout.clone());
        builder.stderr(stderr.clone());
        for (host_path, guest_path) in policy.preopens_for(&r.package_name, r.package_hash) {
            builder
                .preopened_dir(&host_path, &guest_path, FsPerms::ReadWrite)
                .map_err(|e| proto(format!("wasi preopen {}: {e}", host_path.display())))?;
        }
        let wasi = builder.build_p1();
        let mut store = Store::new(engine, WasiStoreData { wasi });
        let mut linker: Linker<WasiStoreData> = Linker::new(engine);
        wasmtime_wasi::p1::add_to_linker_sync(&mut linker, |s: &mut WasiStoreData| &mut s.wasi)
            .map_err(|e| proto(format!("wasi preview1 linker: {e}")))?;
        linker
            .func_wrap(
                rut_abi::provider::PROVIDER_API_MODULE,
                rut_abi::provider::WAKE_IMPORT,
                |fut_id: i32| -> i32 {
                    if fut_id <= 0 {
                        -1
                    } else {
                        0
                    }
                },
            )
            .map_err(|e| proto(format!("provider_api wake stub: {e}")))?;
        let instance = linker
            .instantiate(&mut store, &module)
            .map_err(|e| proto(format!("wasi provider instantiation failed: {e}")))?;
        let memory = instance
            .get_memory(&mut store, MEMORY_EXPORT)
            .ok_or_else(|| proto("wasi provider missing exported memory"))?;
        let abi = instance
            .get_typed_func::<(), i32>(&mut store, EXPORT_ABI_V1)
            .map_err(|e| proto(format!("wasi provider missing abi export: {e}")))?;
        let abi_v = abi
            .call(&mut store, ())
            .map_err(|e| proto(format!("wasi provider abi trapped: {e}")))?;
        if abi_v != 1 {
            return Err(proto(format!(
                "wasi provider {} abi version {abi_v}",
                r.package_name
            )));
        }
        let init = instance
            .get_typed_func::<(), i32>(&mut store, EXPORT_INIT_V1)
            .map_err(|e| proto(format!("wasi provider missing init export: {e}")))?;
        let init_v = init
            .call(&mut store, ())
            .map_err(|e| proto(format!("wasi provider init trapped: {e}")))?;
        if init_v != 0 {
            return Err(proto(format!(
                "wasi provider {} init failed with {init_v}",
                r.package_name
            )));
        }
        let mut inst = WasmtimeProviderInstance {
            store,
            instance,
            memory,
            stdout,
            stderr,
            stdout_seen: 0,
            stderr_seen: 0,
            stdout_pending: Vec::new(),
            stderr_pending: Vec::new(),
            output: output.clone(),
        };
        inst.drain_output();
        Ok(inst)
    }

    fn drain_output(&mut self) {
        let out = self.stdout.contents();
        if out.len() > self.stdout_seen {
            feed_lines(
                &out[self.stdout_seen..],
                &mut self.stdout_pending,
                &self.output,
            );
            self.stdout_seen = out.len();
        }
        let err = self.stderr.contents();
        if err.len() > self.stderr_seen {
            feed_lines(
                &err[self.stderr_seen..],
                &mut self.stderr_pending,
                &self.output,
            );
            self.stderr_seen = err.len();
        }
    }

    fn invoke_i32_0(&mut self, name: &str) -> Result<i32, wasmtime::Error> {
        let f = self
            .instance
            .get_typed_func::<(), i32>(&mut self.store, name)?;
        f.call(&mut self.store, ())
    }

    fn invoke_i32_1(&mut self, name: &str, a: i32) -> Result<i32, wasmtime::Error> {
        let f = self
            .instance
            .get_typed_func::<(i32,), i32>(&mut self.store, name)?;
        f.call(&mut self.store, (a,))
    }

    fn prepare_args(&mut self, args: &[u8]) -> Result<PreparedArgs, String> {
        let len = args.len() as i32;
        if len == 0 {
            return Ok(PreparedArgs { ptr: 0, len: 0 });
        }
        let ptr = self
            .invoke_i32_1(EXPORT_ALLOC_V1, len)
            .map_err(|e| format!("wasi provider alloc trapped: {e}"))?;
        if ptr <= 0 {
            return Err("wasi provider alloc returned 0/failure (OOM)".into());
        }
        if ptr as u32 > MAX_POINTER {
            return Err("wasi provider alloc pointer out of range".into());
        }
        self.memory
            .write(&mut self.store, ptr as usize, args)
            .map_err(|e| format!("wasi provider args write: {e}"))?;
        Ok(PreparedArgs { ptr, len })
    }

    fn free_args(&mut self, prepared: &PreparedArgs) -> Result<(), Trap> {
        if prepared.len > 0 && prepared.ptr > 0 {
            let f = self
                .instance
                .get_typed_func::<(i32, i32), i32>(&mut self.store, EXPORT_FREE_V1)
                .map_err(|e| reset_err(format!("wasi provider free export: {e}")))?;
            match f.call(&mut self.store, (prepared.ptr, prepared.len)) {
                Ok(0) => {}
                Ok(rc) => return Err(reset_err(format!("wasi provider free returned {rc}"))),
                Err(e) => return Err(reset_err(format!("wasi provider free trapped: {e}"))),
            }
        }
        Ok(())
    }

    fn read_block(&mut self, ptr: i32) -> Result<RawBlock, Trap> {
        if ptr < 16 || (ptr as u32) > MAX_POINTER || !(ptr as u32).is_multiple_of(8) {
            return Ok(RawBlock {
                ptr: 0,
                status: 0,
                payload: Vec::new(),
                malformed: false,
            });
        }
        let mem_size = self.memory.data_size(&self.store);
        let p = ptr as usize;
        let Some(header_end) = p.checked_add(RESULT_BLOCK_HEADER_BYTES) else {
            return Ok(RawBlock {
                ptr: 0,
                status: 0,
                payload: Vec::new(),
                malformed: false,
            });
        };
        if header_end > mem_size {
            return Ok(RawBlock {
                ptr: 0,
                status: 0,
                payload: Vec::new(),
                malformed: false,
            });
        }
        let mut hdr_bytes = [0u8; RESULT_BLOCK_HEADER_BYTES];
        if self.memory.read(&self.store, p, &mut hdr_bytes).is_err() {
            return Ok(RawBlock {
                ptr: 0,
                status: 0,
                payload: Vec::new(),
                malformed: false,
            });
        }
        let Some(hdr) = ResultBlockHeader::decode(&hdr_bytes) else {
            return Ok(RawBlock {
                ptr: ptr as u64,
                status: 0,
                payload: Vec::new(),
                malformed: true,
            });
        };
        let plen = hdr.payload_len as usize;
        if plen > MAX_PROVIDER_RESULT_BYTES {
            return Ok(RawBlock {
                ptr: 0,
                status: 0,
                payload: Vec::new(),
                malformed: false,
            });
        }
        let Some(end) = p
            .checked_add(RESULT_BLOCK_HEADER_BYTES)
            .and_then(|x| x.checked_add(plen))
        else {
            return Ok(RawBlock {
                ptr: 0,
                status: 0,
                payload: Vec::new(),
                malformed: false,
            });
        };
        if end > mem_size {
            return Ok(RawBlock {
                ptr: 0,
                status: 0,
                payload: Vec::new(),
                malformed: false,
            });
        }
        let mut payload = vec![0u8; plen];
        if let Err(e) = self
            .memory
            .read(&self.store, p + RESULT_BLOCK_HEADER_BYTES, &mut payload)
        {
            return Err(proto(format!("wasi provider block payload read: {e}")));
        }
        Ok(RawBlock {
            ptr: ptr as u64,
            status: hdr.status,
            payload,
            malformed: false,
        })
    }
}

struct PreparedArgs {
    ptr: i32,
    len: i32,
}

impl ProviderInstance for WasmtimeProviderInstance {
    fn call(&mut self, row_hash: u64, args: &[u8]) -> Result<RawOutcome, Trap> {
        let prepared = match self.prepare_args(args) {
            Ok(p) => p,
            Err(msg) => return Ok(RawOutcome::ExportTrap(msg)),
        };
        let res = {
            let f = self
                .instance
                .get_typed_func::<(i64, i32, i32), i32>(&mut self.store, EXPORT_CALL_V1)
                .map_err(|e| proto(format!("wasi call export: {e}")))?;
            f.call(
                &mut self.store,
                (row_hash as i64, prepared.ptr, prepared.len),
            )
        };
        self.free_args(&prepared)?;
        self.drain_output();
        match res {
            Err(e) => Ok(RawOutcome::ExportTrap(format!("wasi call trapped: {e}"))),
            Ok(ptr) => {
                if ptr <= 0 {
                    return Ok(RawOutcome::Missing);
                }
                let block = self.read_block(ptr)?;
                if block.ptr == 0 {
                    Ok(RawOutcome::Missing)
                } else {
                    Ok(RawOutcome::Block(block))
                }
            }
        }
    }

    fn call_async(
        &mut self,
        _row_hash: u64,
        _args: &[u8],
        _fut_id: u32,
    ) -> Result<RawAsyncStart, Trap> {
        // async wasi rows are rejected at boot by selection; defensive fail.
        Ok(RawAsyncStart::StartupFailed(
            "async wasi rows are not supported in v1".into(),
        ))
    }

    fn poll_async(&mut self, _fut_id: u32) -> Result<RawPollOutcome, Trap> {
        Ok(RawPollOutcome::ExportTrap(
            "async wasi rows are not supported in v1".into(),
        ))
    }

    fn cancel_async(&mut self, _fut_id: u32) -> Result<(), Trap> {
        Ok(())
    }

    fn opaque_drop(&mut self, local: u32) -> Result<(), Trap> {
        match self.invoke_i32_1(EXPORT_OPAQUE_DROP_V1, local as i32) {
            Ok(0) => Ok(()),
            Ok(rc) => Err(reset_err(format!("wasi opaque_drop returned {rc}"))),
            Err(e) => Err(reset_err(format!("wasi opaque_drop trapped: {e}"))),
        }
    }

    fn describe(&mut self) -> Result<Vec<u8>, Trap> {
        let ptr = match self.invoke_i32_0(EXPORT_DESCRIBE_V1) {
            Ok(p) => p,
            Err(e) => return Err(proto(format!("wasi describe trapped: {e}"))),
        };
        if ptr <= 0 {
            return Err(proto(format!("wasi describe invalid ptr {ptr}")));
        }
        let block = self.read_block(ptr)?;
        if block.ptr == 0 || block.malformed {
            return Err(proto("wasi describe malformed/missing block"));
        }
        if block.status != 0 {
            return Err(proto("wasi describe block status not OK"));
        }
        self.result_free(block.ptr)?;
        self.drain_output();
        Ok(block.payload)
    }

    fn reset(&mut self) -> Result<(), Trap> {
        match self.invoke_i32_0(EXPORT_RESET_V1) {
            Ok(0) => {
                self.drain_output();
                Ok(())
            }
            Ok(rc) => Err(reset_err(format!("wasi reset returned {rc}"))),
            Err(e) => Err(reset_err(format!("wasi reset trapped: {e}"))),
        }
    }

    fn result_free(&mut self, ptr: u64) -> Result<(), Trap> {
        if ptr == 0 || ptr > i32::MAX as u64 {
            return Err(reset_err("wasi result_free invalid pointer"));
        }
        match self.invoke_i32_1(EXPORT_RESULT_FREE_V1, ptr as i32) {
            Ok(0) => Ok(()),
            Ok(rc) => Err(reset_err(format!("wasi result_free returned {rc}"))),
            Err(e) => Err(reset_err(format!("wasi result_free trapped: {e}"))),
        }
    }
}
