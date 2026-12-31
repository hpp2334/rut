// Host-target clippy sees the wasm row table's manual dispatch helpers as unused.
#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
use rut_abi::shape::{TY_INT32, TY_INT64};
use rut_fixture_behavior::last_effect;
use rut_provider::{
    encode_outcome, opaque, provider, Cursor, Opaque, RowDef, RowOutcome, RutBytesHandle,
    RutStringHandle, Shape, Trap, TrapKind, Wire, TY_BYTES, TY_OPAQUE, TY_STRING,
};

fn qstr_pick() -> RowOutcome<Option<RutStringHandle>> {
    RowOutcome::Ok(Some(RutStringHandle::from("ada")))
}
fn qstr_pick_nil() -> RowOutcome<Option<RutStringHandle>> {
    RowOutcome::Ok(None)
}
fn qbytes_pick() -> RowOutcome<Option<RutBytesHandle>> {
    RowOutcome::Ok(Some(RutBytesHandle::from(vec![9, 8])))
}
fn qbytes_pick_nil() -> RowOutcome<Option<RutBytesHandle>> {
    RowOutcome::Ok(None)
}
fn qopaque_pick() -> RowOutcome<Option<Opaque>> {
    RowOutcome::Ok(Some(opaque()))
}
fn qopaque_pick_nil() -> RowOutcome<Option<Opaque>> {
    RowOutcome::Ok(None)
}
fn bytes_give() -> RowOutcome<RutBytesHandle> {
    RowOutcome::Ok(RutBytesHandle::from(vec![1, 2, 3]))
}
fn qi32_pick() -> RowOutcome<Option<i32>> {
    RowOutcome::Ok(Some(7))
}
fn qi32_pick_nil() -> RowOutcome<Option<i32>> {
    RowOutcome::Ok(None)
}
fn qi32_give(v: Option<i32>) -> RowOutcome<i64> {
    RowOutcome::Ok(i64::from(v.unwrap_or(-1)))
}
fn pair_give() -> RowOutcome<(i32, i64)> {
    RowOutcome::Ok((3, 9))
}
fn qpair_pick() -> RowOutcome<Option<(i32, i64)>> {
    RowOutcome::Ok(Some((7, 4)))
}
fn qpair_pick_nil() -> RowOutcome<Option<(i32, i64)>> {
    RowOutcome::Ok(None)
}
fn pair_take(p: (i32, i64)) -> RowOutcome<i64> {
    let _ = last_effect();
    RowOutcome::Ok(p.1)
}

fn sync0<T: Wire>(bytes: &[u8], f: fn() -> RowOutcome<T>) -> rut_provider::RowCallResult {
    if !bytes.is_empty() {
        return encode_outcome::<T>(RowOutcome::Failed(Trap::new(
            TrapKind::Invalid,
            "trailing row args",
        )));
    }
    encode_outcome::<T>(f())
}
fn sync1<A: Wire, T: Wire>(bytes: &[u8], f: fn(A) -> RowOutcome<T>) -> rut_provider::RowCallResult {
    let mut cur = Cursor::new(bytes);
    let Ok(a) = A::decode(&mut cur) else {
        return encode_outcome::<T>(RowOutcome::Failed(Trap::new(TrapKind::Invalid, "bad args")));
    };
    if cur.finish().is_err() {
        return encode_outcome::<T>(RowOutcome::Failed(Trap::new(
            TrapKind::Invalid,
            "trailing row args",
        )));
    }
    encode_outcome::<T>(f(a))
}
fn async_only(_f: u32, _b: &[u8]) -> Result<(), Trap> {
    Err(Trap::new(TrapKind::Invalid, "sync row called async"))
}
fn call_opt_str(bytes: &[u8]) -> rut_provider::RowCallResult {
    sync0::<Option<RutStringHandle>>(bytes, qstr_pick)
}
fn call_opt_str_nil(bytes: &[u8]) -> rut_provider::RowCallResult {
    sync0::<Option<RutStringHandle>>(bytes, qstr_pick_nil)
}
fn call_opt_bytes(bytes: &[u8]) -> rut_provider::RowCallResult {
    sync0::<Option<RutBytesHandle>>(bytes, qbytes_pick)
}
fn call_opt_bytes_nil(bytes: &[u8]) -> rut_provider::RowCallResult {
    sync0::<Option<RutBytesHandle>>(bytes, qbytes_pick_nil)
}
fn call_opt_opaque(bytes: &[u8]) -> rut_provider::RowCallResult {
    sync0::<Option<Opaque>>(bytes, qopaque_pick)
}
fn call_opt_opaque_nil(bytes: &[u8]) -> rut_provider::RowCallResult {
    sync0::<Option<Opaque>>(bytes, qopaque_pick_nil)
}
fn call_bytes(bytes: &[u8]) -> rut_provider::RowCallResult {
    sync0::<RutBytesHandle>(bytes, bytes_give)
}
fn call_opt_i32(bytes: &[u8]) -> rut_provider::RowCallResult {
    sync0::<Option<i32>>(bytes, qi32_pick)
}
fn call_opt_i32_nil(bytes: &[u8]) -> rut_provider::RowCallResult {
    sync0::<Option<i32>>(bytes, qi32_pick_nil)
}
fn call_opt_i32_i64(bytes: &[u8]) -> rut_provider::RowCallResult {
    sync1::<Option<i32>, i64>(bytes, qi32_give)
}
fn call_pair(bytes: &[u8]) -> rut_provider::RowCallResult {
    sync0::<(i32, i64)>(bytes, pair_give)
}
fn call_opt_pair(bytes: &[u8]) -> rut_provider::RowCallResult {
    sync0::<Option<(i32, i64)>>(bytes, qpair_pick)
}
fn call_opt_pair_nil(bytes: &[u8]) -> rut_provider::RowCallResult {
    sync0::<Option<(i32, i64)>>(bytes, qpair_pick_nil)
}
fn call_take_pair(bytes: &[u8]) -> rut_provider::RowCallResult {
    sync1::<(i32, i64), i64>(bytes, pair_take)
}

provider!(
    package = "rets",
    rows = [
        RowDef {
            module: "index.rut",
            leaf: "qstr_pick",
            type_params: 0,
            is_async: false,
            params_shape: || Vec::new(),
            ret_shape: || Shape::opt(Shape::elem(TY_STRING)),
            call_sync: call_opt_str,
            call_async: async_only,
            #[cfg(all(target_os = "wasi", target_env = "p3"))]
            call_async_p3: rut_provider::component::not_async_row,
        },
        RowDef {
            module: "index.rut",
            leaf: "qstr_pick_nil",
            type_params: 0,
            is_async: false,
            params_shape: || Vec::new(),
            ret_shape: || Shape::opt(Shape::elem(TY_STRING)),
            call_sync: call_opt_str_nil,
            call_async: async_only,
            #[cfg(all(target_os = "wasi", target_env = "p3"))]
            call_async_p3: rut_provider::component::not_async_row,
        },
        RowDef {
            module: "index.rut",
            leaf: "qbytes_pick",
            type_params: 0,
            is_async: false,
            params_shape: || Vec::new(),
            ret_shape: || Shape::opt(Shape::elem(TY_BYTES)),
            call_sync: call_opt_bytes,
            call_async: async_only,
            #[cfg(all(target_os = "wasi", target_env = "p3"))]
            call_async_p3: rut_provider::component::not_async_row,
        },
        RowDef {
            module: "index.rut",
            leaf: "qbytes_pick_nil",
            type_params: 0,
            is_async: false,
            params_shape: || Vec::new(),
            ret_shape: || Shape::opt(Shape::elem(TY_BYTES)),
            call_sync: call_opt_bytes_nil,
            call_async: async_only,
            #[cfg(all(target_os = "wasi", target_env = "p3"))]
            call_async_p3: rut_provider::component::not_async_row,
        },
        RowDef {
            module: "index.rut",
            leaf: "qopaque_pick",
            type_params: 0,
            is_async: false,
            params_shape: || Vec::new(),
            ret_shape: || Shape::opt(Shape::elem(TY_OPAQUE)),
            call_sync: call_opt_opaque,
            call_async: async_only,
            #[cfg(all(target_os = "wasi", target_env = "p3"))]
            call_async_p3: rut_provider::component::not_async_row,
        },
        RowDef {
            module: "index.rut",
            leaf: "qopaque_pick_nil",
            type_params: 0,
            is_async: false,
            params_shape: || Vec::new(),
            ret_shape: || Shape::opt(Shape::elem(TY_OPAQUE)),
            call_sync: call_opt_opaque_nil,
            call_async: async_only,
            #[cfg(all(target_os = "wasi", target_env = "p3"))]
            call_async_p3: rut_provider::component::not_async_row,
        },
        RowDef {
            module: "index.rut",
            leaf: "bytes_give",
            type_params: 0,
            is_async: false,
            params_shape: || Vec::new(),
            ret_shape: || Shape::elem(TY_BYTES),
            call_sync: call_bytes,
            call_async: async_only,
            #[cfg(all(target_os = "wasi", target_env = "p3"))]
            call_async_p3: rut_provider::component::not_async_row,
        },
        RowDef {
            module: "index.rut",
            leaf: "qi32_pick",
            type_params: 0,
            is_async: false,
            params_shape: || Vec::new(),
            ret_shape: || Shape::opt(Shape::elem(TY_INT32)),
            call_sync: call_opt_i32,
            call_async: async_only,
            #[cfg(all(target_os = "wasi", target_env = "p3"))]
            call_async_p3: rut_provider::component::not_async_row,
        },
        RowDef {
            module: "index.rut",
            leaf: "qi32_pick_nil",
            type_params: 0,
            is_async: false,
            params_shape: || Vec::new(),
            ret_shape: || Shape::opt(Shape::elem(TY_INT32)),
            call_sync: call_opt_i32_nil,
            call_async: async_only,
            #[cfg(all(target_os = "wasi", target_env = "p3"))]
            call_async_p3: rut_provider::component::not_async_row,
        },
        RowDef {
            module: "index.rut",
            leaf: "qi32_give",
            type_params: 0,
            is_async: false,
            params_shape: || vec![Shape::opt(Shape::elem(TY_INT32))],
            ret_shape: || Shape::elem(TY_INT64),
            call_sync: call_opt_i32_i64,
            call_async: async_only,
            #[cfg(all(target_os = "wasi", target_env = "p3"))]
            call_async_p3: rut_provider::component::not_async_row,
        },
        RowDef {
            module: "index.rut",
            leaf: "pair_give",
            type_params: 0,
            is_async: false,
            params_shape: || Vec::new(),
            ret_shape: || Shape::tuple(&[Shape::elem(TY_INT32), Shape::elem(TY_INT64)]),
            call_sync: call_pair,
            call_async: async_only,
            #[cfg(all(target_os = "wasi", target_env = "p3"))]
            call_async_p3: rut_provider::component::not_async_row,
        },
        RowDef {
            module: "index.rut",
            leaf: "qpair_pick",
            type_params: 0,
            is_async: false,
            params_shape: || Vec::new(),
            ret_shape: || Shape::opt(Shape::tuple(&[
                Shape::elem(TY_INT32),
                Shape::elem(TY_INT64)
            ])),
            call_sync: call_opt_pair,
            call_async: async_only,
            #[cfg(all(target_os = "wasi", target_env = "p3"))]
            call_async_p3: rut_provider::component::not_async_row,
        },
        RowDef {
            module: "index.rut",
            leaf: "qpair_pick_nil",
            type_params: 0,
            is_async: false,
            params_shape: || Vec::new(),
            ret_shape: || Shape::opt(Shape::tuple(&[
                Shape::elem(TY_INT32),
                Shape::elem(TY_INT64)
            ])),
            call_sync: call_opt_pair_nil,
            call_async: async_only,
            #[cfg(all(target_os = "wasi", target_env = "p3"))]
            call_async_p3: rut_provider::component::not_async_row,
        },
        RowDef {
            module: "index.rut",
            leaf: "pair_take",
            type_params: 0,
            is_async: false,
            params_shape: || vec![Shape::tuple(&[
                Shape::elem(TY_INT32),
                Shape::elem(TY_INT64)
            ])],
            ret_shape: || Shape::elem(TY_INT64),
            call_sync: call_take_pair,
            call_async: async_only,
            #[cfg(all(target_os = "wasi", target_env = "p3"))]
            call_async_p3: rut_provider::component::not_async_row,
        },
    ]
);
