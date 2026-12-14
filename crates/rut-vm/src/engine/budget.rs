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
    /// One op of fuel for the match path: parks at `pc` on
    /// exhaustion so `resume()` re-executes it.
    pub(in crate::engine) fn tick(&mut self, pc: u32) -> Result<(), Trap> {
        self.budget.fuel_used += 1;
        if let Some(fuel) = self.budget.fuel {
            if fuel == 0 {
                self.top_rut_mut().pc = pc;
                return Err(Trap::new(
                    TrapKind::OutOfFuel,
                    "fuel exhausted — the frame is parked; add fuel and resume()",
                ));
            }
            self.budget.fuel = Some(fuel - 1);
        }
        Ok(())
    }

    pub fn add_fuel(&mut self, n: u64) {
        self.budget.fuel = self.budget.fuel.map(|f| f.saturating_add(n));
    }

    /// Ops executed so far, across resumes — the embedder's telemetry read.
    pub fn fuel_used(&self) -> u64 {
        self.budget.fuel_used
    }
}
