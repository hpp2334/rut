//! The machine's budgets: the fuel countdown and the ops-spent counter.
//! Private to this module; the threaded loop carries both out in its
//! `ThreadState` and syncs both back through these doors, so they move
//! together.

use super::*;

/// The per-op budget. `fuel: None` is uncapped (the mechanism law);
/// `fuel_used` counts every op the machine has executed, across resumes.
pub(in crate::engine) struct Budget {
    fuel: Option<u64>,
    fuel_used: u64,
}

impl Budget {
    pub(in crate::engine) fn new(limit: Option<u64>) -> Budget {
        Budget {
            fuel: limit,
            fuel_used: 0,
        }
    }

    pub(in crate::engine) fn add(&mut self, n: u64) {
        self.fuel = self.fuel.map(|f| f.saturating_add(n));
    }

    pub(in crate::engine) fn used(&self) -> u64 {
        self.fuel_used
    }

    /// The threaded loop's fuel encoding: `-1` is uncapped.
    pub(in crate::engine) fn fuel_arg(&self) -> i64 {
        self.fuel
            .map(|f| f.min(i64::MAX as u64) as i64)
            .unwrap_or(-1)
    }

    /// Park on exhausted fuel: the countdown reads zero.
    pub(in crate::engine) fn park(&mut self, fuel_used: u64) {
        self.fuel_used = fuel_used;
        self.fuel = Some(0);
    }

    /// Sync the threaded loop's carried pair back into the budget.
    pub(in crate::engine) fn sync(&mut self, fuel: i64, fuel_used: u64) {
        self.fuel_used = fuel_used;
        self.fuel = if fuel < 0 { None } else { Some(fuel as u64) };
    }
}

impl Vm {
    pub fn add_fuel(&mut self, n: u64) {
        self.domains().budget.add(n);
    }

    /// Ops executed so far, across resumes — the embedder's telemetry read.
    pub fn fuel_used(&self) -> u64 {
        self.budget().used()
    }
}
