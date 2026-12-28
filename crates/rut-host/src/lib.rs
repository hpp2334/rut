//! `rut-host` — the engine-agnostic rut host contract.
//!
//! Owns the neutral `EngineInput`/offer/demand/provider-record types, the
//! concrete `HostValue`/`HostOpaque`/`HostArgs`/`HostRet` boundary, `Trap`,
//! `ProviderPolicy`, the `GuestMemory`/`GuestRuntime` adapter traits,
//! `ProviderDriver` (selection/policy/descriptor binding, result-block
//! normalization, async host futures, tokens, opaque table, ordered reset),
//! `HostCore` turn driver, `HostEngine` trait, output capture and
//! `CapabilityHost`. Wasm32-clean: no fs/dlopen/js_sys.

mod capability;
mod codec;
mod engine;
mod input;
mod opaque;
mod policy;
mod provider;
mod sha256;
mod value;

pub use capability::{CapabilityHost, DenyAllCapabilityHost, OutputCapture};
pub use engine::{GuestMemory, GuestRuntime, HostCore, HostEngine, HostError, TrapSignals};
pub use input::{
    host_target_triple, ClockMode, DriveOutcome, EngineDemand, EngineInput, EngineOffer, Limits,
    ProviderRecord, Wait,
};
pub use policy::ProviderPolicy;
pub use provider::{
    ProviderDriver, ProviderFactory, ProviderInstance, ProviderLoadInfo, RawAsyncStart, RawBlock,
    RawOutcome, RawPollOutcome, WakeSource,
};
pub use rut_abi::packet::TrapKind;
pub use rut_abi::shape::Shape;
pub use value::{FuelError, HostArgs, HostOpaque, HostRet, HostValue, PolicyError, Trap};

pub fn sha256(bytes: &[u8]) -> [u8; 32] {
    sha256::sha256(bytes)
}
