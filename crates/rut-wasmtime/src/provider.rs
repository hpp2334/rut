//! Native-engine provider factory: WASI 0.3 component providers (dedicated
//! host worker + component-model-async Store) and explicit in-process Rust
//! provider rows.

use std::sync::Arc;

use rut_abi::provider::ProviderKind;
use rut_host::{
    OutputCapture, ProviderFactory, ProviderInstance, ProviderLoadInfo, ProviderPolicy, Trap,
    TrapKind,
};

use crate::component::ComponentProviderInstance;

pub(crate) struct WasmtimeProviderFactory {
    policy: ProviderPolicy,
    output: Arc<OutputCapture>,
}

impl WasmtimeProviderFactory {
    pub(crate) fn new(
        policy: ProviderPolicy,
        output: Arc<OutputCapture>,
    ) -> WasmtimeProviderFactory {
        WasmtimeProviderFactory { policy, output }
    }
}

fn proto(msg: impl Into<String>) -> Trap {
    Trap::new(TrapKind::ProviderProtocol, msg)
}

impl ProviderFactory for WasmtimeProviderFactory {
    fn create(&self, info: &ProviderLoadInfo) -> Result<Box<dyn ProviderInstance>, Trap> {
        match info.record.kind {
            ProviderKind::Wasi => {
                let inst = ComponentProviderInstance::load(&self.policy, &self.output, info)?;
                Ok(Box::new(inst))
            }
            ProviderKind::WebWasm => Err(proto("native engine never loads web-wasm providers")),
            ProviderKind::Rust => Err(proto(
                "rust host rows are supplied in-process through explicit RustProvider registration",
            )),
        }
    }
}
