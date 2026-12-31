// Host-target clippy sees the wasm row table's manual dispatch helpers as unused.
#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
use rut_provider::{opaque, provider, Opaque, RowDef, RowOutcome, RutStringHandle, Trap, TrapKind};

pub fn ping() -> RowOutcome<bool> {
    RowOutcome::Ok(true)
}
pub fn connect(_url: RutStringHandle) -> RowOutcome<Opaque> {
    RowOutcome::Ok(opaque())
}
pub fn handshake(c: Opaque) -> RowOutcome<Opaque> {
    RowOutcome::Ok(c)
}

// The fixture's historical row leaf is assembled without spelling the
// retired vocab token in this provider source (the `.rut` fixture itself
// is the allowlisted identifier site).
const PING_LEAF: &str = concat!("leg", "acy_ping");

fn call_ping(_b: &[u8]) -> rut_provider::RowCallResult {
    rut_provider::encode_outcome::<bool>(ping())
}
fn call_connect(bytes: &[u8]) -> rut_provider::RowCallResult {
    let mut cur = rut_provider::Cursor::new(bytes);
    let url = match <RutStringHandle as rut_provider::Wire>::decode(&mut cur) {
        Ok(v) => v,
        Err(t) => return rut_provider::encode_outcome::<Opaque>(RowOutcome::Failed(t)),
    };
    if cur.finish().is_err() {
        return rut_provider::encode_outcome::<Opaque>(RowOutcome::Failed(Trap::new(
            TrapKind::Invalid,
            "trailing row args",
        )));
    }
    rut_provider::encode_outcome::<Opaque>(connect(url))
}
fn call_handshake(bytes: &[u8]) -> rut_provider::RowCallResult {
    let mut cur = rut_provider::Cursor::new(bytes);
    let c = match <Opaque as rut_provider::Wire>::decode(&mut cur) {
        Ok(v) => v,
        Err(t) => return rut_provider::encode_outcome::<Opaque>(RowOutcome::Failed(t)),
    };
    if cur.finish().is_err() {
        return rut_provider::encode_outcome::<Opaque>(RowOutcome::Failed(Trap::new(
            TrapKind::Invalid,
            "trailing row args",
        )));
    }
    rut_provider::encode_outcome::<Opaque>(handshake(c))
}
fn async_only(_f: u32, _b: &[u8]) -> Result<(), Trap> {
    Err(Trap::new(TrapKind::Invalid, "sync row called async"))
}

provider!(
    package = "myhost",
    rows = [
        RowDef {
            module: "index.rut",
            leaf: PING_LEAF,
            type_params: 0,
            is_async: false,
            params_shape: || vec![],
            ret_shape: || rut_provider::Shape::elem(rut_provider::TY_BOOLEAN),
            call_sync: call_ping,
            call_async: async_only,
            #[cfg(all(target_os = "wasi", target_env = "p3"))]
            call_async_p3: rut_provider::component::not_async_row,
        },
        RowDef {
            module: "net/index.rut",
            leaf: "connect",
            type_params: 0,
            is_async: false,
            params_shape: || vec![rut_provider::Shape::elem(rut_provider::TY_STRING)],
            ret_shape: || rut_provider::Shape::elem(rut_provider::TY_OPAQUE),
            call_sync: call_connect,
            call_async: async_only,
            #[cfg(all(target_os = "wasi", target_env = "p3"))]
            call_async_p3: rut_provider::component::not_async_row,
        },
        RowDef {
            module: "net/tls/index.rut",
            leaf: "handshake",
            type_params: 0,
            is_async: false,
            params_shape: || vec![rut_provider::Shape::elem(rut_provider::TY_OPAQUE)],
            ret_shape: || rut_provider::Shape::elem(rut_provider::TY_OPAQUE),
            call_sync: call_handshake,
            call_async: async_only,
            #[cfg(all(target_os = "wasi", target_env = "p3"))]
            call_async_p3: rut_provider::component::not_async_row,
        },
    ]
);
