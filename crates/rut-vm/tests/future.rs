//! The parked-stack law's engine tests: hand-built programs over the
//! public `Vm` builder driving `Op::MakeFuture` / `Op::Await` /
//! `Op::HostFuture` and the seven future natives — the task scheduler,
//! the future cell, the clock lane, the races, the completer, fuel,
//! cancellation, the loop protocol, and cell death.

#[path = "future/fixture.rs"]
mod fixture;

#[path = "future/await_lane.rs"]
mod await_lane;
#[path = "future/cancel.rs"]
mod cancel;
#[path = "future/completer.rs"]
mod completer;
#[path = "future/death.rs"]
mod death;
#[path = "future/fuel.rs"]
mod fuel;
#[path = "future/host.rs"]
mod host;
#[path = "future/loop_lane.rs"]
mod loop_lane;
#[path = "future/race.rs"]
mod race;
#[path = "future/task.rs"]
mod task;
#[path = "future/timer.rs"]
mod timer;

pub(crate) use fixture::{bid, log_const, log_hosts, log_row, Prog};
