//! The race lane (the parked-stack law, ring 1): the race mint's
//! decision pass. A race cell OWNS its children until it dies (A6) —
//! every slot these doors read is backed by that owned reference — and
//! `settle` on a race removes only its own `Listener::Race` entries
//! from the children; `collect_ref_children` releases the cohort at
//! the race cell's death.

use super::future::fut_cell;
use super::*;
use crate::heap::Listener;

impl Vm {
    /// A race future's children, copied (the cell keeps its own refs).
    pub(in crate::engine) fn race_children(&self, r: Slot) -> Option<Vec<Slot>> {
        match &fut_cell(r).borrow().source {
            Some(Source::Race { children, .. }) => Some(children.clone()),
            _ => None,
        }
    }

    /// Remove `child`'s race listener entry for `race`, releasing the ref.
    pub(in crate::engine) fn take_race_listener(&mut self, child: Slot, race: Slot) {
        let hit = {
            let mut fc = fut_cell(child).borrow_mut();
            let hit = fc
                .listeners
                .iter()
                .position(|l| matches!(l, Listener::Race(r) if Slot::same_ref(*r, race)));
            if let Some(i) = hit {
                fc.listeners.remove(i);
            }
            hit.is_some()
        };
        if hit {
            self.heap().release(race); // the borrow is closed — the release may cascade
        }
    }

    /// Start a cold race: launch every cold body child, join every
    /// live child's listener list (a host child also joins the poll
    /// set — A1), then decide at once if settled.
    pub(in crate::engine) fn start_race(&mut self, r: Slot) -> Result<(), Trap> {
        let children = self.race_children(r).unwrap_or_default();
        for child in children {
            let (cold_body, cold_race, settled, host) = {
                let fc = fut_cell(child).borrow();
                (
                    matches!(fc.state, FutureState::Cold) && !unsafe { fc.body.r.is_null() },
                    matches!(fc.state, FutureState::Cold)
                        && matches!(fc.source, Some(Source::Race { .. })),
                    matches!(fc.state, FutureState::Settled(_)),
                    matches!(fc.source, Some(Source::Host { .. })),
                )
            };
            if cold_body {
                self.launch_body(child)?;
            }
            if cold_race {
                // A8: an unstarted race child STARTS — a race over an
                // unstarted race must not hang waiting on it
                self.start_race(child)?;
            }
            if !settled {
                if host {
                    // A1: a host child is polled while the race watches it
                    self.note_host_pending(child);
                }
                // the race's reference into the child's listener list
                self.heap().retain(r);
                fut_cell(child)
                    .borrow_mut()
                    .listeners
                    .push(Listener::Race(r));
            }
        }
        {
            let mut fc = fut_cell(r).borrow_mut();
            if let Some(Source::Race { started, .. }) = &mut fc.source {
                *started = true;
            }
            fc.state = FutureState::Running(Driver::Source);
        }
        self.race_step(r);
        Ok(())
    }

    /// The race's decision pass: first-ready wins — the first `Done`
    /// child by index gives the answer, a `Failed` child fails the
    /// race, all-`Cancelled` cancels; live children neither decide the
    /// race nor PREVENT a later settle from deciding. The race SETTLES
    /// BEFORE the losers cancel (the settle removes its listener
    /// entries, so a child's cascade cannot re-enter and settle it
    /// twice). The children stay owned by the race cell (A6).
    pub(in crate::engine) fn race_step(&mut self, r: Slot) {
        let children = self.race_children(r).unwrap_or_default();
        let mut winner: Option<usize> = None;
        let mut failed: Option<Trap> = None;
        let mut all_settled = true;
        for (i, child) in children.iter().enumerate() {
            let fc = fut_cell(*child).borrow();
            match &fc.state {
                FutureState::Settled(Settled::Done) => {
                    winner = Some(i);
                    break;
                }
                FutureState::Settled(Settled::Failed(t)) => {
                    failed = Some(t.clone());
                    break;
                }
                FutureState::Settled(Settled::Cancelled) => {}
                _ => all_settled = false, // a live child: keep scanning
            }
        }
        match (winner, failed) {
            (Some(i), _) => self.settle(r, Settled::Done, Slot::int(i as i64)),
            (None, Some(t)) => self.settle(r, Settled::Failed(t), Slot::int(0)),
            (None, None) if all_settled => self.settle(r, Settled::Cancelled, Slot::int(0)),
            _ => return, // live children: nothing is decided yet
        }
        // the losers cancel after the settle (it removed the race's
        // listener entries; the race cell keeps the children alive)
        for (j, child) in children.iter().enumerate() {
            if Some(j) == winner {
                continue;
            }
            let unsettled = !matches!(fut_cell(*child).borrow().state, FutureState::Settled(_));
            if unsettled {
                let _ = self.cancel_future(*child);
            }
        }
    }
}
