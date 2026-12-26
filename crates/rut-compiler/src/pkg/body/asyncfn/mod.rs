//! The async surface — the parked-stack law's compiler half: an async
//! body is an ordinary function body, `await` is ONE op, a call that
//! targets an async declaration mints a cold future. The four homes:
//! `await` the op, `block` the `async { }` block (the lambda-lane body
//! and its cold mint), `call` the async call shape, `host` the host
//! thunks and the host future call site.
use super::*;

pub(crate) mod r#await;
pub(crate) mod block;
pub(crate) mod call;
pub(crate) mod host;
