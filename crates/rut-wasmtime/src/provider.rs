//! Native-engine provider factory: WASI 0.3 component providers (dedicated
//! host worker + component-model-async Store) and allowlisted native
//! providers (in-memory extraction + dlopen + wake vtable).

use std::sync::Arc;

use rut_abi::provider::ProviderKind;
use rut_host::{
    OutputCapture, ProviderFactory, ProviderInstance, ProviderLoadInfo, ProviderPolicy, Trap,
    TrapKind,
};

use crate::component::ComponentProviderInstance;
use crate::native::NativeProviderInstance;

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
            ProviderKind::Rust => Err(proto(
                "rust host rows are supplied in-process through explicit RustProvider registration",
            )),
        }
    }
}
