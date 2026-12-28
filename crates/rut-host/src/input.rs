//! Neutral engine input records and the host limit/clock/drive vocabulary.
//! Engines consume only these records; compiler/driver types never cross.

use rut_abi::provider::{ProviderKind, RUST_PROVIDER_ABI};
use rut_abi::shape::Shape;

/// One callable offer exported by the guest.
#[derive(Clone, Debug)]
pub struct EngineOffer {
    pub name: String,
    pub export_symbol: String,
    pub params: Vec<Shape>,
    pub ret: Shape,
}

/// One host-row demand for an exact package `Spec`.
#[derive(Clone, Debug)]
pub struct EngineDemand {
    pub package_name: String,
    pub package_hash: u64,
    pub module_path: String,
    pub leaf: String,
    pub row_hash: u64,
    pub binding_id: u32,
    pub type_params: u32,
    pub params: Vec<Shape>,
    pub ret: Shape,
    pub is_async: bool,
}

/// One manifest provider row plus its artifact bytes.
#[derive(Clone, Debug)]
pub struct ProviderRecord {
    pub package_name: String,
    pub package_hash: u64,
    pub kind: ProviderKind,
    pub target: String,
    pub artifact_path: String,
    pub abi: u32,
    pub imports: Vec<String>,
    pub artifact_sha256: [u8; 32],
    pub artifact_bytes: Vec<u8>,
}

/// One manifest `kind: "rust"` provider declaration for an exact package
/// `Spec`: exact package identity plus the Rust provider ABI only. A rust
/// declaration is not an artifact — it carries no target, artifact path,
/// imports, bytes, or sha256; the embedding Rust supplies the rows
/// in-process.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RustProviderDecl {
    pub package_name: String,
    pub package_hash: u64,
    pub abi: u32,
}

impl RustProviderDecl {
    /// Validate the declaration's exact package identity and Rust ABI.
    pub fn validate(&self) -> Result<(), String> {
        if self.package_name.is_empty() {
            return Err("rust provider declaration has an empty package name".into());
        }
        if self.abi != RUST_PROVIDER_ABI {
            return Err(format!(
                "rust provider declaration for `{}` abi {} (want {RUST_PROVIDER_ABI})",
                self.package_name, self.abi
            ));
        }
        Ok(())
    }
}

/// Extract the neutral rust declaration from a manifest provider record:
/// refuses a non-rust kind and any artifact metadata or bytes (`target`,
/// `artifact_path`, `imports`, `artifact_bytes`, `artifact_sha256`) — a
/// rust row is `{ "kind": "rust", "abi": 1 }` only.
pub fn rust_declaration_from_record(record: &ProviderRecord) -> Result<RustProviderDecl, String> {
    if record.kind != ProviderKind::Rust {
        return Err(format!(
            "provider `{}` kind {} is not a rust declaration",
            record.package_name,
            record.kind.name()
        ));
    }
    if !record.target.is_empty()
        || !record.artifact_path.is_empty()
        || !record.imports.is_empty()
        || !record.artifact_bytes.is_empty()
        || record.artifact_sha256 != [0u8; 32]
    {
        return Err(format!(
            "rust provider declaration for `{}` must carry no target, artifact path/bytes, sha256, or imports",
            record.package_name
        ));
    }
    let decl = RustProviderDecl {
        package_name: record.package_name.clone(),
        package_hash: record.package_hash,
        abi: record.abi,
    };
    decl.validate()?;
    Ok(decl)
}

/// The complete neutral engine input.
#[derive(Clone, Debug)]
pub struct EngineInput {
    pub module: Vec<u8>,
    pub static_end: u32,
    pub table_size: u32,
    pub offers: Vec<EngineOffer>,
    pub demands: Vec<EngineDemand>,
    pub providers: Vec<ProviderRecord>,
    /// Manifest `kind: "rust"` declarations: exact package identity + abi,
    /// no artifact bytes. A mixed rust + web-wasm package carries both a
    /// rust declaration here and its web-wasm artifact record in
    /// `providers`.
    pub rust_declarations: Vec<RustProviderDecl>,
}

impl EngineInput {
    /// Validate the neutral rust-declaration lane: every declaration is a
    /// clean, unique rust declaration (exact package identity), and no
    /// artifact provider record claims `kind: "rust"`.
    pub fn validate_rust_declarations(&self) -> Result<(), String> {
        let mut seen: Vec<(&str, u64)> = Vec::new();
        for decl in &self.rust_declarations {
            decl.validate()?;
            let key = (decl.package_name.as_str(), decl.package_hash);
            if seen.contains(&key) {
                return Err(format!(
                    "duplicate rust provider declaration for `{}` spec {:016x}",
                    decl.package_name, decl.package_hash
                ));
            }
            seen.push(key);
        }
        for record in &self.providers {
            if record.kind == ProviderKind::Rust {
                return Err(format!(
                    "provider `{}` kind rust must ride rust_declarations, not artifact providers",
                    record.package_name
                ));
            }
        }
        Ok(())
    }
}

/// Host limits: fuel `0` is uncapped; `cancel_fuel` is the separate graceful
/// cancel allowance (`0` uncapped); `heap_limit_bytes: None` is uncapped and
/// `Some(0)` is refused loud.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub fuel: u64,
    pub cancel_fuel: u64,
    pub heap_limit_bytes: Option<u64>,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            fuel: 0,
            cancel_fuel: 1_000_000,
            heap_limit_bytes: None,
        }
    }
}

/// Drive wait policy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wait {
    Block,
    NonBlock,
}

/// Clock mode: native real clock blocks/advances to the next deadline;
/// virtual clock returns Blocked for the host's `set_now`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClockMode {
    Real,
    Virtual,
}

/// Result of driving pending guest/host turns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DriveOutcome {
    Idle,
    Blocked { next_deadline: Option<u64> },
    Unwakeable,
}

/// The compile-time host target triple (for native provider exact target
/// selection).
pub fn host_target_triple() -> &'static str {
    env!("RUT_HOST_TARGET")
}
