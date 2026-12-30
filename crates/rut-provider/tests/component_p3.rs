#![cfg(all(target_os = "wasi", target_env = "p3"))]

//! WASI 0.3 component async lane SDK row grammar: `?T`/`Option<T>` and
//! arity 5/8. Compiled by the `wasm32-wasip3` test check.

use rut_provider::{async_row, provider, sync_row, RowOutcome};

fn opt_str(x: Option<String>) -> RowOutcome<Option<String>> {
    RowOutcome::Ok(x)
}

async fn opt_i32(x: Option<i32>) -> RowOutcome<Option<i32>> {
    RowOutcome::Ok(x)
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
        sync_row!(module = "index.rut", opt_str: (?str) -> ?str),
        async_row!(module = "index.rut", opt_i32: (Option<i32>) -> Option<i32>),
        sync_row!(module = "index.rut", five_args: (i32, i32, i32, i32, i32) -> i32),
        async_row!(module = "index.rut", eight_args: (i32, i32, i32, i32, i32, i32, i32, i32) -> i32),
    ]
);

#[test]
fn component_p3_row_grammar_descriptor_compiles() {
    let payload = rut_provider::describe_payload(RUT_PROVIDER_PACKAGE, RUT_PROVIDER_ROWS)
        .expect("component p3 descriptor");
    assert!(!payload.is_empty());
}
