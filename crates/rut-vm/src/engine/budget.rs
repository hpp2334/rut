//! The machine's budgets: the fuel countdown and the ops-spent counter.
//! One plain record — the threaded loop carries both out in its
//! `ThreadState` and syncs both back, so they move together.

use super::*;

/// The per-op budget. `fuel: None` is uncapped (the mechanism law);
/// `fuel_used` counts every op the machine has executed, across resumes.
pub(in crate::engine) struct Budget {
    pub(in crate::engine) fuel: Option<u64>,
    pub(in crate::engine) fuel_used: u64,
}

impl Vm {
    pub fn add_fuel(&mut self, n: u64) {
        self.budget.fuel = self.budget.fuel.map(|f| f.saturating_add(n));
    }

    /// Ops executed so far, across resumes — the embedder's telemetry read.
    pub fn fuel_used(&self) -> u64 {
        self.budget.fuel_used
    }
}
