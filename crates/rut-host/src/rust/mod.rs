//! In-process Rust host providers: `RustProvider` rows supply a package's
//! `host function` / `host async function` rows directly in Rust with no
//! provider artifact and no packet wire.

mod future;
mod panic;
mod provider;

pub(crate) use panic::{confine, panic_trap};

pub use future::{cancel_future, poll_future, RustFuture, RustPoll, RustWake};
pub use provider::{RustProvider, RustProviderBuilder, RustRow};
