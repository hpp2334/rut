//! The `==` law lives with the wasm emitter (`wasm/emit.rs::emit_eq`):
//! primitives by value, `string`/`bytes` by content, every other type by
//! reference, and `?T` nil-compares then compares its payload by the same
//! law. The boot vocabulary carries no second equality table.
