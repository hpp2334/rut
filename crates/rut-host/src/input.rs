//! Neutral engine input records and the host limit/clock/drive vocabulary.
//! Engines consume only these records; compiler/driver types never cross.

use rut_abi::provider::ProviderKind;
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

/// The complete neutral engine input.
#[derive(Clone, Debug)]
pub struct EngineInput {
    pub module: Vec<u8>,
    pub static_end: u32,
    pub table_size: u32,
    pub offers: Vec<EngineOffer>,
    pub demands: Vec<EngineDemand>,
    pub providers: Vec<ProviderRecord>,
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
