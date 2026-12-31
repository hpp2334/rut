#![cfg(all(target_os = "wasi", target_env = "p3"))]

//! WASI 0.3 component async lane SDK row grammar: `?T`/`Option<T>` and
//! arity 5/8. Compiled by the `wasm32-wasip3` test check.

use rut_provider::{
    async_row, provider, sync_row, RowOutcome, RutArrayHandle, RutMapHandle, RutStringHandle,
};

fn opt_str(x: Option<RutStringHandle>) -> RowOutcome<Option<RutStringHandle>> {
    RowOutcome::Ok(x)
}

async fn opt_i32(x: Option<i32>) -> RowOutcome<Option<i32>> {
    RowOutcome::Ok(x)
}

fn array_len(xs: RutArrayHandle<RutStringHandle>) -> RowOutcome<i32> {
    RowOutcome::Ok(xs.len() as i32)
}

async fn map_values(m: RutMapHandle<RutStringHandle, i32>) -> RowOutcome<RutArrayHandle<i32>> {
    RowOutcome::Ok(m.iter().map(|(_, v)| v).collect())
}

fn five_args(a: i32, b: i32, c: i32, d: i32, e: i32) -> RowOutcome<i32> {
    RowOutcome::Ok(a + b + c + d + e)
}

#[allow(clippy::too_many_arguments)] // the 8-arg row macro arity limit is under test
async fn eight_args(
    a: i32,
    b: i32,
    c: i32,
    d: i32,
    e: i32,
    f: i32,
    g: i32,
    h: i32,
) -> RowOutcome<i32> {
    RowOutcome::Ok(a + b + c + d + e + f + g + h)
}

provider!(
    package = "component_p3_test",
    rows = [
        sync_row!(module = "index.rut", opt_str: (?string) -> ?string),
        async_row!(module = "index.rut", opt_i32: (Option<int32>) -> Option<int32>),
        sync_row!(module = "index.rut", array_len: ([string]) -> int32),
        async_row!(module = "index.rut", map_values: (map<string, int32>) -> [int32]),
        sync_row!(module = "index.rut", five_args: (int32, int32, int32, int32, int32) -> int32),
        async_row!(module = "index.rut", eight_args: (int32, int32, int32, int32, int32, int32, int32, int32) -> int32),
    ]
);

#[test]
fn component_p3_row_grammar_descriptor_compiles() {
    let payload = rut_provider::describe_payload(RUT_PROVIDER_PACKAGE, RUT_PROVIDER_ROWS)
        .expect("component p3 descriptor");
    assert!(!payload.is_empty());
}
