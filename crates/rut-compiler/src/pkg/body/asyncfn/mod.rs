//! The async surface — the parked-stack law's compiler half: an async
//! body is an ordinary function body, `await` is ONE op, and `async` is
//! sugar over `Future<T>`. The two homes: `await` the op and `block` the
//! async body (the spelled block and the desugared declaration body). A
//! host async row is an ordinary host row whose signature answers
//! `Future<T>`.
use super::*;

pub(crate) mod r#await;
pub(crate) mod block;
