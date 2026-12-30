//! Native provider loader: sha-checked in-memory extraction (Linux memfd /
//! `/proc/self/fd`; private 0700 temp dir fallback on non-Linux), dlopen with
//! `RTLD_LOCAL`, fixed ABI v1 symbol table, native wake vtable and cleanup.

use std::collections::HashSet;
use std::ffi::{CStr, CString};
use std::os::raw::{c_int, c_void};
use std::sync::{Arc, Mutex};

use rut_abi::packet::{
    encode_trap_packet, ProviderResultStatus, ResultBlockHeader, MAX_ENCODED_TRAP_PACKET_BYTES,
    MAX_PROVIDER_RESULT_BYTES, RESULT_BLOCK_HEADER_BYTES,
};
use rut_abi::provider::{native_abi, ABI_VERSION};
use rut_host::{
    ProviderAsyncPoll, ProviderAsyncStart, ProviderInstance, ProviderOutcome, Trap, TrapKind,
    WakeSource,
};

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
        ptr: *mut u8,
        status: u32,
        payload: Vec<u8>,
    },
}

unsafe impl Send for LoadedLibrary {}

struct LoadedLibrary {
    handle: *mut c_void,
    #[cfg(not(target_os = "linux"))]
    _temp: Option<TempFile>,
}

impl Drop for LoadedLibrary {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            unsafe {
                libc::dlclose(self.handle);
            }
            self.handle = std::ptr::null_mut();
        }
    }
}

#[cfg(not(target_os = "linux"))]
struct TempFile {
    dir: std::path::PathBuf,
    file: std::path::PathBuf,
}

#[cfg(not(target_os = "linux"))]
impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.file);
        let _ = std::fs::remove_dir(&self.dir);
    }
}

#[cfg(not(target_os = "linux"))]
static TEMP_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

#[cfg(target_os = "linux")]
fn extract_and_open(bytes: &[u8], tag: &str) -> Result<LoadedLibrary, Trap> {
    let name = CString::new(format!("rut-provider-{tag}"))
        .unwrap_or_else(|_| CString::new("rut-provider").unwrap());
    let fd = unsafe {
        libc::syscall(
            libc::SYS_memfd_create,
            name.as_ptr(),
            libc::MFD_CLOEXEC as libc::c_uint,
        ) as c_int
    };
    if fd < 0 {
        return Err(proto("memfd_create failed"));
    }
    let mut written = 0usize;
    while written < bytes.len() {
        let chunk = &bytes[written..];
        let rc = unsafe {
            libc::write(
                fd,
                chunk.as_ptr() as *const c_void,
                chunk.len() as libc::size_t,
            )
        };
        if rc <= 0 {
            unsafe {
                libc::close(fd);
            }
            return Err(proto("memfd write failed"));
        }
        written += rc as usize;
    }
    let path = CString::new(format!("/proc/self/fd/{fd}")).unwrap();
    let handle = unsafe { libc::dlopen(path.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
    unsafe {
        libc::close(fd);
    }
    if handle.is_null() {
        return Err(proto(format!("dlopen failed: {}", dlerror_msg())));
    }
    Ok(LoadedLibrary { handle })
}

#[cfg(not(target_os = "linux"))]
fn extract_and_open(bytes: &[u8], tag: &str) -> Result<LoadedLibrary, Trap> {
    let seq = TEMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "rut-provider-{}-{}-{}",
        std::process::id(),
        tag,
        seq
    ));
    std::fs::create_dir(&dir).map_err(|e| proto(format!("provider temp dir: {e}")))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
    }
    let file = dir.join("provider.so");
    if let Err(e) = std::fs::write(&file, bytes) {
        let _ = std::fs::remove_dir(&dir);
        return Err(proto(format!("provider temp write: {e}")));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o700));
    }
    let cpath = CString::new(file.to_string_lossy().as_bytes())
        .map_err(|_| proto("provider temp path contains NUL"))?;
    let handle = unsafe { libc::dlopen(cpath.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
    if handle.is_null() {
        let _ = std::fs::remove_file(&file);
        let _ = std::fs::remove_dir(&dir);
        return Err(proto(format!("dlopen failed: {}", dlerror_msg())));
    }
    Ok(LoadedLibrary {
        handle,
        _temp: Some(TempFile { dir, file }),
    })
}

#[cfg(target_os = "linux")]
#[allow(dead_code)]
fn _unused_temp_cleanup_anchor() {}

fn dlerror_msg() -> String {
    unsafe {
        let p = libc::dlerror();
        if p.is_null() {
            "unknown dlopen error".to_owned()
        } else {
            CStr::from_ptr(p).to_string_lossy().into_owned()
        }
    }
}

unsafe fn load_sym<T: Copy>(lib: &LoadedLibrary, name: &str) -> Result<T, Trap> {
    let cname = CString::new(name).map_err(|_| proto("symbol name has NUL"))?;
    let p = libc::dlsym(lib.handle, cname.as_ptr());
    if p.is_null() {
        return Err(proto(format!("native provider missing symbol {name}")));
    }
    if std::mem::size_of::<T>() != std::mem::size_of::<*mut c_void>() {
        return Err(proto("native provider symbol type size mismatch"));
    }
    Ok(std::mem::transmute_copy::<*mut c_void, T>(&p))
}

struct WakeState {
    wakes: Arc<Mutex<Vec<u32>>>,
    registered: Arc<Mutex<HashSet<u32>>>,
}

extern "C" fn native_wake(userdata: *mut c_void, fut_id: u32) -> i32 {
    if userdata.is_null() || fut_id == 0 {
        return -1;
    }
    let state = unsafe { &*(userdata as *const WakeState) };
    state.wakes.lock().unwrap().push(fut_id);
    state.registered.lock().unwrap().insert(fut_id);
    0
}

struct NativeExports {
    abi: native_abi::AbiV1,
    init: native_abi::InitV1,
    reset: native_abi::ResetV1,
    alloc: native_abi::AllocV1,
    free: native_abi::FreeV1,
    result_free: native_abi::ResultFreeV1,
    describe: native_abi::DescribeV1,
    call: native_abi::CallV1,
    call_async: native_abi::CallAsyncV1,
    poll_async: native_abi::PollAsyncV1,
    cancel_async: native_abi::CancelAsyncV1,
    opaque_drop: native_abi::OpaqueDropV1,
}

pub(crate) struct NativeProviderInstance {
    _lib: LoadedLibrary,
    exports: NativeExports,
    _wake_state: Box<WakeState>,
    wakes: Arc<Mutex<Vec<u32>>>,
    registered: Arc<Mutex<HashSet<u32>>>,
}

impl NativeProviderInstance {
    pub(crate) fn load(bytes: &[u8], tag: &str) -> Result<NativeProviderInstance, Trap> {
        let lib = extract_and_open(bytes, tag)?;
        let exports = unsafe {
            NativeExports {
                abi: load_sym(&lib, rut_abi::provider::EXPORT_ABI_V1)?,
                init: load_sym(&lib, rut_abi::provider::EXPORT_INIT_V1)?,
                reset: load_sym(&lib, rut_abi::provider::EXPORT_RESET_V1)?,
                alloc: load_sym(&lib, rut_abi::provider::EXPORT_ALLOC_V1)?,
                free: load_sym(&lib, rut_abi::provider::EXPORT_FREE_V1)?,
                result_free: load_sym(&lib, rut_abi::provider::EXPORT_RESULT_FREE_V1)?,
                describe: load_sym(&lib, rut_abi::provider::EXPORT_DESCRIBE_V1)?,
                call: load_sym(&lib, rut_abi::provider::EXPORT_CALL_V1)?,
                call_async: load_sym(&lib, rut_abi::provider::EXPORT_CALL_ASYNC_V1)?,
                poll_async: load_sym(&lib, rut_abi::provider::EXPORT_POLL_ASYNC_V1)?,
                cancel_async: load_sym(&lib, rut_abi::provider::EXPORT_CANCEL_ASYNC_V1)?,
                opaque_drop: load_sym(&lib, rut_abi::provider::EXPORT_OPAQUE_DROP_V1)?,
            }
        };
        let abi_v = unsafe { (exports.abi)() };
        if abi_v != ABI_VERSION {
            return Err(proto(format!(
                "native provider abi version {abi_v} (want {ABI_VERSION})"
            )));
        }
        let wakes = Arc::new(Mutex::new(Vec::<u32>::new()));
        let registered = Arc::new(Mutex::new(HashSet::<u32>::new()));
        let wake_state = Box::new(WakeState {
            wakes: wakes.clone(),
            registered: registered.clone(),
        });
        let api = rut_abi::provider::RutHostApiV1 {
            version: ABI_VERSION,
            userdata: (&*wake_state as *const WakeState) as *mut c_void,
            wake: native_wake,
        };
        let init_v = unsafe { (exports.init)(&api as *const _) };
        if init_v != 0 {
            return Err(proto(format!(
                "native provider init failed with status {init_v}"
            )));
        }
        Ok(NativeProviderInstance {
            _lib: lib,
            exports,
            _wake_state: wake_state,
            wakes,
            registered,
        })
    }

    fn alloc_write(&mut self, args: &[u8]) -> Result<(*mut u8, usize), String> {
        if args.is_empty() {
            return Ok((std::ptr::null_mut(), 0));
        }
        let ptr = unsafe { (self.exports.alloc)(args.len()) };
        if ptr.is_null() {
            return Err("native provider alloc returned null (OOM)".into());
        }
        unsafe {
            std::ptr::copy_nonoverlapping(args.as_ptr(), ptr, args.len());
        }
        Ok((ptr, args.len()))
    }

    fn free_args(&mut self, ptr: *mut u8, len: usize) -> Result<(), Trap> {
        if ptr.is_null() || len == 0 {
            return Ok(());
        }
        let rc = unsafe { (self.exports.free)(ptr, len) };
        if rc != 0 {
            return Err(reset_err(format!("native provider free returned {rc}")));
        }
        Ok(())
    }

    fn read_block(&self, ptr: *mut u8) -> BlockRead {
        if ptr.is_null() || !(ptr as usize).is_multiple_of(8) {
            return BlockRead::Missing;
        }
        let hdr_bytes =
            unsafe { std::slice::from_raw_parts(ptr as *const u8, RESULT_BLOCK_HEADER_BYTES) };
        let Some(hdr) = ResultBlockHeader::decode(hdr_bytes) else {
            return BlockRead::Malformed;
        };
        if hdr.payload_len > MAX_PROVIDER_RESULT_BYTES as u64 {
            return BlockRead::Malformed;
        }
        let plen = hdr.payload_len as usize;
        let payload = if plen == 0 {
            Vec::new()
        } else {
            unsafe { std::slice::from_raw_parts(ptr.add(RESULT_BLOCK_HEADER_BYTES), plen).to_vec() }
        };
        BlockRead::Value {
            ptr,
            status: hdr.status,
            payload,
        }
    }

    fn take_outcome(&mut self, ptr: *mut u8) -> Result<ProviderOutcome, Trap> {
        match self.read_block(ptr) {
            BlockRead::Missing => Ok(failed_outcome("provider returned missing result block")),
            BlockRead::Malformed => Ok(failed_outcome("malformed provider result block header")),
            BlockRead::Value {
                ptr,
                status,
                payload,
            } => {
                self.result_free(ptr)?;
                Ok(ProviderOutcome {
                    status,
                    refs: Vec::new(),
                    payload,
                })
            }
        }
    }

    fn result_free(&mut self, ptr: *mut u8) -> Result<(), Trap> {
        if ptr.is_null() {
            return Err(reset_err("native provider result_free null pointer"));
        }
        let rc = unsafe { (self.exports.result_free)(ptr) };
        if rc == 0 {
            Ok(())
        } else {
            Err(reset_err(format!(
                "native provider result_free returned {rc}"
            )))
        }
    }
}

impl Drop for NativeProviderInstance {
    fn drop(&mut self) {
        // Final sweep before unloading: joins provider worker threads via the
        // SDK reset hook so no code can re-enter the library during dlclose.
        let _ = unsafe { (self.exports.reset)() };
    }
}

impl ProviderInstance for NativeProviderInstance {
    fn call(&mut self, row_hash: u64, args: &[u8]) -> Result<ProviderOutcome, Trap> {
        let (args_ptr, args_len) = match self.alloc_write(args) {
            Ok(v) => v,
            Err(msg) => return Ok(failed_outcome(&msg)),
        };
        let mut out_block: *mut u8 = std::ptr::null_mut();
        let rc = unsafe {
            (self.exports.call)(
                row_hash,
                if args_len == 0 {
                    std::ptr::null()
                } else {
                    args_ptr as *const u8
                },
                args_len,
                &mut out_block,
            )
        };
        self.free_args(args_ptr, args_len)?;
        if rc != 0 {
            return Ok(failed_outcome("provider returned missing result block"));
        }
        self.take_outcome(out_block)
    }

    fn call_async(
        &mut self,
        row_hash: u64,
        args: &[u8],
        fut_id: u32,
    ) -> Result<ProviderAsyncStart, Trap> {
        let (args_ptr, args_len) = match self.alloc_write(args) {
            Ok(v) => v,
            Err(msg) => return Ok(ProviderAsyncStart::StartupFailed(msg)),
        };
        let rc = unsafe {
            (self.exports.call_async)(
                row_hash,
                if args_len == 0 {
                    std::ptr::null()
                } else {
                    args_ptr as *const u8
                },
                args_len,
                fut_id,
            )
        };
        self.free_args(args_ptr, args_len)?;
        if rc == 0 {
            Ok(ProviderAsyncStart::Registered)
        } else {
            Ok(ProviderAsyncStart::StartupFailed(format!(
                "native provider call_async failed with status {rc}"
            )))
        }
    }

    fn poll_async(&mut self, fut_id: u32) -> Result<ProviderAsyncPoll, Trap> {
        let mut out_block: *mut u8 = std::ptr::null_mut();
        let rc = unsafe { (self.exports.poll_async)(fut_id, &mut out_block) };
        match rc {
            0 => Ok(ProviderAsyncPoll::Pending),
            1 => Ok(ProviderAsyncPoll::Ready(self.take_outcome(out_block)?)),
            other => Ok(ProviderAsyncPoll::Ready(failed_outcome(&format!(
                "native provider poll_async returned {other}"
            )))),
        }
    }

    fn cancel_async(&mut self, fut_id: u32) -> Result<(), Trap> {
        let rc = unsafe { (self.exports.cancel_async)(fut_id) };
        if rc == 0 {
            Ok(())
        } else {
            Err(reset_err(format!(
                "native provider cancel_async returned {rc}"
            )))
        }
    }

    fn opaque_drop(&mut self, local: u32) -> Result<(), Trap> {
        let rc = unsafe { (self.exports.opaque_drop)(local) };
        if rc == 0 {
            Ok(())
        } else {
            Err(reset_err(format!(
                "native provider opaque_drop returned {rc}"
            )))
        }
    }

    fn describe(&mut self) -> Result<Vec<u8>, Trap> {
        let mut out_block: *mut u8 = std::ptr::null_mut();
        let rc = unsafe { (self.exports.describe)(&mut out_block) };
        if rc != 0 {
            return Err(proto(format!("native provider describe returned {rc}")));
        }
        let BlockRead::Value {
            ptr,
            status,
            payload,
        } = self.read_block(out_block)
        else {
            return Err(proto(
                "native provider describe returned malformed/missing block",
            ));
        };
        if status != 0 {
            return Err(proto("native provider describe block status is not OK"));
        }
        self.result_free(ptr)?;
        Ok(payload)
    }

    fn reset(&mut self) -> Result<(), Trap> {
        self.registered.lock().unwrap().clear();
        self.wakes.lock().unwrap().clear();
        let rc = unsafe { (self.exports.reset)() };
        if rc == 0 {
            Ok(())
        } else {
            Err(reset_err(format!("native provider reset returned {rc}")))
        }
    }

    fn take_wakes(&mut self) -> Vec<u32> {
        std::mem::take(&mut *self.wakes.lock().unwrap())
    }

    fn future_wake_sources(&mut self, fut_id: u32) -> Vec<WakeSource> {
        if self.registered.lock().unwrap().contains(&fut_id) {
            vec![WakeSource::NativeWake]
        } else {
            Vec::new()
        }
    }
}
