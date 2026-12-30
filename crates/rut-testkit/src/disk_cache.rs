//! Test-only cross-process compiled-module cache for `rut-wasmtime`.
//!
//! This is the single place in the repository that serializes or
//! deserializes Wasmtime modules. It is compiled only behind the
//! `disk-cache` feature of `rut-testkit`, is never enabled by the wasm32
//! host lane, and production code never reads it. The default root is the
//! workspace-local gitignored `.rut-wt-cache/` (or `RUT_TEST_CACHE_DIR`
//! when set); never point this at a directory inside a package/source zip
//! or at untrusted bytes.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use rut_host::{sha256, EngineInput, Trap, TrapKind};
use rut_wasmtime::module_cache_api::{self, WasmEngine, WasmModule, WASMTIME_VERSION};
use rut_wasmtime::ModuleCache;

/// Key-schema tag: bump when the canonical key encoding changes.
const KEY_SCHEMA_TAG: &[u8] = b"rut-wt-cache-v1";

/// Module-kind byte in the header and key: runtime or guest.
const KIND_RUNTIME: u8 = 0;
const KIND_GUEST: u8 = 1;

/// Cache file format:
///
/// ```text
/// offset  size  field
///   0      8   magic b"RUTWTMD\0"
///   8      4   schema version, u32 LE (currently 1)
///  12      1   module kind: 0 = runtime, 1 = guest
///  13      3   reserved, zero
///  16     32   cache key bytes
///  48      8   payload length, u64 LE
///  56     32   payload SHA-256
///  88      4   static_end, u32 LE (0 for runtime)
///  92      4   table_size, u32 LE (0 for runtime)
///  96    ...   payload: serialized Wasmtime module
/// ```
///
/// A reader validates the exact file length (`96 + payload_len`, no
/// trailing bytes), magic, schema version, kind, reserved bytes, stored
/// key against the recomputed key, layout fields against the request, and
/// the payload SHA-256 before deserializing.
const MAGIC: &[u8; 8] = b"RUTWTMD\0";
const SCHEMA_VERSION: u32 = 1;
const HEADER_LEN: usize = 96;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn trap(msg: impl Into<String>) -> Trap {
    Trap::new(TrapKind::Invalid, msg)
}

/// Test-only compiled-module cache backed by a directory of self-written
/// `.wtmod` files. Every entry is content-addressed by the locked wasmtime
/// version, target, engine config, module bytes, and guest layout.
pub struct DiskModuleCache {
    engine: WasmEngine,
    root: PathBuf,
}

impl DiskModuleCache {
    /// Open the default test cache root: `RUT_TEST_CACHE_DIR` when set and
    /// non-empty, else `<workspace-root>/.rut-wt-cache`.
    pub fn new() -> Result<DiskModuleCache, Trap> {
        let root = match std::env::var_os("RUT_TEST_CACHE_DIR") {
            Some(dir) if !dir.is_empty() => PathBuf::from(dir),
            _ => default_root(),
        };
        DiskModuleCache::with_root(root)
    }

    /// Open a cache rooted at an explicit directory (creating it).
    pub fn with_root(path: impl Into<PathBuf>) -> Result<DiskModuleCache, Trap> {
        let root = path.into();
        let engine = module_cache_api::new_module_cache_engine()?;
        fs::create_dir_all(&root)
            .map_err(|e| trap(format!("module cache root {}: {e}", root.display())))?;
        Ok(DiskModuleCache { engine, root })
    }

    fn entry_path(&self, key: &[u8; 32]) -> PathBuf {
        let hex = key_hex(key);
        self.root.join(&hex[..2]).join(format!("{hex}.wtmod"))
    }

    fn load_entry(
        &self,
        key: &[u8; 32],
        kind: u8,
        module_bytes: &[u8],
        static_end: u32,
        table_size: u32,
    ) -> Option<WasmModule> {
        let data = fs::read(self.entry_path(key)).ok()?;
        let payload = validate_entry(&data, key, kind, module_bytes, static_end, table_size)?;
        // Trust boundary: the cache root is test-controlled and self-written,
        // and every file is strictly validated above against the exact
        // requested key before deserializing. Never point `DiskModuleCache`
        // at an untrusted directory or source artifact.
        //
        // SAFETY: the bytes were produced by `WasmModule::serialize` on this
        // machine/engine config and passed the strict header, key, layout,
        // length, and payload checksum validation.
        let module = unsafe { WasmModule::deserialize(&self.engine, payload) }.ok()?;
        Some(module)
    }

    fn store_entry(
        &self,
        key: &[u8; 32],
        kind: u8,
        module_bytes: &[u8],
        static_end: u32,
        table_size: u32,
        module: &WasmModule,
    ) {
        let Ok(payload) = module.serialize() else {
            return;
        };
        let header = encode_header(key, kind, static_end, table_size, &payload);
        let mut bytes = Vec::with_capacity(HEADER_LEN + payload.len());
        bytes.extend_from_slice(&header);
        bytes.extend_from_slice(&payload);
        let path = self.entry_path(key);
        let Some(dir) = path.parent() else {
            return;
        };
        if fs::create_dir_all(dir).is_err() {
            return;
        }
        let hex = key_hex(key);
        let existing_valid = |existing: &[u8]| {
            validate_entry(existing, key, kind, module_bytes, static_end, table_size).is_some()
        };
        let _ = write_atomic(dir, &path, &hex, &bytes, existing_valid);
    }
}

impl ModuleCache for DiskModuleCache {
    fn engine(&self) -> &WasmEngine {
        &self.engine
    }

    fn load_runtime(&self) -> Option<WasmModule> {
        let bytes = module_cache_api::runtime_wasm();
        let key = key_of(KIND_RUNTIME, bytes, 0, 0);
        self.load_entry(&key, KIND_RUNTIME, bytes, 0, 0)
    }

    fn store_runtime(&self, module: &WasmModule) {
        let bytes = module_cache_api::runtime_wasm();
        let key = key_of(KIND_RUNTIME, bytes, 0, 0);
        self.store_entry(&key, KIND_RUNTIME, bytes, 0, 0, module);
    }

    fn load_guest(&self, input: &EngineInput) -> Option<WasmModule> {
        let key = key_of(
            KIND_GUEST,
            &input.module,
            input.static_end,
            input.table_size,
        );
        self.load_entry(
            &key,
            KIND_GUEST,
            &input.module,
            input.static_end,
            input.table_size,
        )
    }

    fn store_guest(&self, input: &EngineInput, module: &WasmModule) {
        let key = key_of(
            KIND_GUEST,
            &input.module,
            input.static_end,
            input.table_size,
        );
        self.store_entry(
            &key,
            KIND_GUEST,
            &input.module,
            input.static_end,
            input.table_size,
            module,
        );
    }

    fn clear(&self) {
        remove_entries(&self.root);
    }
}

fn default_root() -> PathBuf {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let workspace = manifest.parent().and_then(Path::parent).unwrap_or(manifest);
    workspace.join(".rut-wt-cache")
}

fn key_of(kind: u8, module_bytes: &[u8], static_end: u32, table_size: u32) -> [u8; 32] {
    let mut canonical = Vec::new();
    put_field(&mut canonical, KEY_SCHEMA_TAG);
    put_field(&mut canonical, WASMTIME_VERSION.as_bytes());
    put_field(&mut canonical, std::env::consts::ARCH.as_bytes());
    put_field(&mut canonical, std::env::consts::OS.as_bytes());
    put_field(&mut canonical, std::env::consts::FAMILY.as_bytes());
    canonical.extend_from_slice(&usize::BITS.to_le_bytes());
    put_field(
        &mut canonical,
        module_cache_api::module_cache_config_fingerprint().as_bytes(),
    );
    canonical.push(kind);
    canonical.extend_from_slice(&sha256(module_bytes));
    canonical.extend_from_slice(&static_end.to_le_bytes());
    canonical.extend_from_slice(&table_size.to_le_bytes());
    sha256(&canonical)
}

fn put_field(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(bytes);
}

fn key_hex(key: &[u8; 32]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(64);
    for &byte in key {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

fn encode_header(
    key: &[u8; 32],
    kind: u8,
    static_end: u32,
    table_size: u32,
    payload: &[u8],
) -> [u8; HEADER_LEN] {
    let mut header = [0u8; HEADER_LEN];
    header[0..8].copy_from_slice(MAGIC);
    header[8..12].copy_from_slice(&SCHEMA_VERSION.to_le_bytes());
    header[12] = kind;
    header[16..48].copy_from_slice(key);
    header[48..56].copy_from_slice(&(payload.len() as u64).to_le_bytes());
    header[56..88].copy_from_slice(&sha256(payload));
    header[88..92].copy_from_slice(&static_end.to_le_bytes());
    header[92..96].copy_from_slice(&table_size.to_le_bytes());
    header
}

fn le_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    let raw: [u8; 4] = bytes.get(offset..offset + 4)?.try_into().ok()?;
    Some(u32::from_le_bytes(raw))
}

fn le_u64(bytes: &[u8], offset: usize) -> Option<u64> {
    let raw: [u8; 8] = bytes.get(offset..offset + 8)?.try_into().ok()?;
    Some(u64::from_le_bytes(raw))
}

fn validate_entry<'a>(
    data: &'a [u8],
    key: &[u8; 32],
    kind: u8,
    module_bytes: &[u8],
    static_end: u32,
    table_size: u32,
) -> Option<&'a [u8]> {
    if data.len() < HEADER_LEN {
        return None;
    }
    if &data[0..8] != MAGIC.as_slice() {
        return None;
    }
    if le_u32(data, 8)? != SCHEMA_VERSION {
        return None;
    }
    if data[12] != kind {
        return None;
    }
    if data[13..16] != [0u8; 3] {
        return None;
    }
    if &data[16..48] != key.as_slice() {
        return None;
    }
    if le_u32(data, 88)? != static_end || le_u32(data, 92)? != table_size {
        return None;
    }
    if key_of(kind, module_bytes, static_end, table_size) != *key {
        return None;
    }
    let payload_len = usize::try_from(le_u64(data, 48)?).ok()?;
    if HEADER_LEN.checked_add(payload_len)? != data.len() {
        return None;
    }
    let payload = &data[HEADER_LEN..];
    if sha256(payload).as_slice() != &data[56..88] {
        return None;
    }
    Some(payload)
}

fn write_atomic(
    dir: &Path,
    final_path: &Path,
    key_hex: &str,
    bytes: &[u8],
    existing_valid: impl Fn(&[u8]) -> bool,
) -> std::io::Result<()> {
    let n = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp_path = dir.join(format!(".{key_hex}.{}.{}.wtmod.tmp", std::process::id(), n));
    let write_result = (|| -> std::io::Result<()> {
        let mut file = fs::File::create(&tmp_path)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(())
    })();
    if let Err(err) = write_result {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    match fs::rename(&tmp_path, final_path) {
        Ok(()) => Ok(()),
        Err(err) => {
            let _ = fs::remove_file(&tmp_path);
            if let Ok(existing) = fs::read(final_path) {
                if existing_valid(&existing) {
                    return Ok(());
                }
            }
            Err(err)
        }
    }
}

fn remove_entries(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            remove_entries(&path);
        } else if kind.is_file() {
            let is_cache_file = path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.ends_with(".wtmod") || name.ends_with(".wtmod.tmp"));
            if is_cache_file {
                let _ = fs::remove_file(&path);
            }
        }
    }
}
