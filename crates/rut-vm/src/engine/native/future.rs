//! The future natives — the seven named vocabulary crossings the
//! launcher rows lower to (`launch`, `abort`, `sleep`, `race2`,
//! `race_all`, `completer`, `resolve`). recv = the `CallNat.recv`
//! register, args = the pooled span; each write goes through
//! `store_result`'s ref discipline. Dispatched from `call_nat` like the
//! map and float families.
use super::super::future::fut_cell;
use super::*;

impl Vm {
    pub(super) fn call_future_nat(
        &mut self,
        nat: Nat,
        recv: Option<Reg>,
        args: &[Reg],
        dst: Option<Reg>,
    ) -> Result<(), Trap> {
        match nat {
            Nat::FutureLaunch => self.nat_future_launch(recv, dst),
            Nat::FutureAbort => self.nat_future_abort(recv, dst),
            Nat::Sleep => self.nat_sleep(recv, dst),
            Nat::Race2 => self.nat_race2(recv, args, dst),
            Nat::RaceAll => self.nat_race_all(recv, dst),
            Nat::CompleterNew => self.nat_completer_new(dst),
            Nat::CompleterResolve => self.nat_completer_resolve(recv, args, dst),
            _ => unreachable!("call_future_nat on a non-future native"),
        }
    }

    /// The future register's state verdict, read borrow-free.
    fn future_verdict(&self, f: Slot) -> (FutureState, Option<Source>) {
        let c = cell_of(f);
        let CellData::Future(fc) = &c.data else {
            unreachable!("a future native on a non-future register (compiler-guaranteed)")
        };
        let fc = fc.borrow();
        (fc.state.clone(), fc.source.clone())
    }

    /// `launch(f)` — a cold body gets its own task; a cold race starts;
    /// a source-driven future is a no-op (its source already runs);
    /// anything settled or task-driven traps (one driver, any waiters).
    fn nat_future_launch(&mut self, recv: Option<Reg>, dst: Option<Reg>) -> Result<(), Trap> {
        let f = self.reg(recv.expect("launch's receiver"));
        let (state, source) = self.future_verdict(f);
        match (&state, &source) {
            (FutureState::Settled(_), _) | (FutureState::Running(Driver::Task(_)), _) => {
                return Err(Trap::new(
                    TrapKind::Invalid,
                    "the future is already driven or settled",
                ));
            }
            // A1: a running HOST source is polled while watched
            (FutureState::Running(Driver::Source), Some(Source::Host { .. })) => {
                self.note_host_pending(f);
            }
            (FutureState::Running(Driver::Source), _) => {}
            (FutureState::Cold, Some(Source::Race { .. })) => self.start_race(f)?,
            (FutureState::Cold, _) => self.launch_body(f)?,
        }
        if let Some(d) = dst {
            // `launch<T>(f) -> nil`
            self.set_reg(d, Slot::int(0));
        }
        Ok(())
    }

    /// `abort(f)` — cancel; `dst` answers `true` iff it was unsettled.
    /// A future whose driver is the task EXECUTING this abort (the
    /// active one, mid-step) is only flagged — law 7: the running task
    /// dies at its next park; tearing the active stack down here would
    /// strand the dispatch loop's register window.
    fn nat_future_abort(&mut self, recv: Option<Reg>, dst: Option<Reg>) -> Result<(), Trap> {
        let f = self.reg(recv.expect("abort's receiver"));
        let aborted = {
            let driver = match &fut_cell(f).borrow().state {
                FutureState::Running(Driver::Task(id)) => Some(*id),
                _ => None,
            };
            match driver {
                Some(id) if self.sched().active == Some(id) && self.is_parked() => {
                    if let Some(t) = self.domains().sched.tasks.get_mut(id) {
                        t.cancel_requested = true;
                    }
                    true
                }
                _ => self.cancel_future(f)?,
            }
        };
        if let Some(d) = dst {
            let old = self.swap_reg(d, Slot::bool(aborted));
            if self.is_ref(self.regs_ty(d)) {
                self.heap().release(old);
            }
        }
        Ok(())
    }

    /// `sleep(ms)` — a `Future<nil>` timer future armed at
    /// `now_ms + max(ms, 1)` (`sleep(0)` is `sleep(1)` — a real
    /// yield). The timer map holds one reference.
    fn nat_sleep(&mut self, recv: Option<Reg>, dst: Option<Reg>) -> Result<(), Trap> {
        let ms = unsafe { self.reg(recv.expect("sleep's receiver")).i } as u64;
        let deadline = self.sched().now_ms + ms.max(1);
        let fut_ty = dst
            .map(|d| self.regs_ty(d))
            .unwrap_or(rut_ir::types::TY_NIL);
        let f = self
            .heap()
            .alloc_future(fut_ty, Slot::null(), Some(Source::Timer { deadline }))?;
        {
            let c = cell_of(f);
            let CellData::Future(fc) = &c.data else {
                unreachable!("the mint is a future cell")
            };
            fc.borrow_mut().state = FutureState::Running(Driver::Source);
        }
        self.heap().retain(f);
        self.domains()
            .sched
            .future_timers
            .entry(deadline)
            .or_default()
            .push(f);
        self.store_result(dst, f)
    }

    /// `race2(a, b)` — a cold `Future<u32>` race over the two futures.
    fn nat_race2(&mut self, recv: Option<Reg>, args: &[Reg], dst: Option<Reg>) -> Result<(), Trap> {
        let a = self.reg(recv.expect("race2's receiver"));
        let b = self.reg(*args.first().expect("race2's second future"));
        self.mint_race([a, b], dst)
    }

    /// `race_all(futs)` — a cold race over the `[Future<T>]` cohort;
    /// an empty cohort traps.
    fn nat_race_all(&mut self, recv: Option<Reg>, dst: Option<Reg>) -> Result<(), Trap> {
        let cohort = self.reg(recv.expect("race_all's receiver"));
        let children = cell_of(cohort).seq_items_copy();
        for c in &children {
            self.heap().retain(*c);
        }
        if children.is_empty() {
            return Err(Trap::new(
                TrapKind::Invalid,
                "a race with no member has no winner",
            ));
        }
        let fut_ty = dst
            .map(|d| self.regs_ty(d))
            .unwrap_or(rut_ir::types::TY_NIL);
        let f = self.heap().alloc_future(
            fut_ty,
            Slot::null(),
            Some(Source::Race {
                children,
                started: false,
            }),
        )?;
        self.store_result(dst, f)
    }

    /// The race mint's shared tail (`race2`): the cohort is retained,
    /// the future cold.
    fn mint_race(
        &mut self,
        children: impl IntoIterator<Item = Slot>,
        dst: Option<Reg>,
    ) -> Result<(), Trap> {
        let children: Vec<Slot> = children.into_iter().collect();
        for c in &children {
            self.heap().retain(*c);
        }
        let fut_ty = dst
            .map(|d| self.regs_ty(d))
            .unwrap_or(rut_ir::types::TY_NIL);
        let f = self.heap().alloc_future(
            fut_ty,
            Slot::null(),
            Some(Source::Race {
                children,
                started: false,
            }),
        )?;
        self.store_result(dst, f)
    }

    /// `completer<T>()` — a RUNNING manual `Future<T>` (the mint half
    /// of the resolver pair).
    fn nat_completer_new(&mut self, dst: Option<Reg>) -> Result<(), Trap> {
        let fut_ty = dst
            .map(|d| self.regs_ty(d))
            .unwrap_or(rut_ir::types::TY_NIL);
        let f = self
            .heap()
            .alloc_future(fut_ty, Slot::null(), Some(Source::Manual))?;
        {
            let c = cell_of(f);
            let CellData::Future(fc) = &c.data else {
                unreachable!("the mint is a future cell")
            };
            fc.borrow_mut().state = FutureState::Running(Driver::Source);
        }
        self.store_result(dst, f)
    }

    /// `resolve(f, v)` — settle a pending manual future; `dst` answers
    /// `true` iff it was one (one resolve).
    fn nat_completer_resolve(
        &mut self,
        recv: Option<Reg>,
        args: &[Reg],
        dst: Option<Reg>,
    ) -> Result<(), Trap> {
        let f = self.reg(recv.expect("resolve's receiver"));
        let v = self.reg(*args.first().expect("resolve's answer"));
        let (state, source) = self.future_verdict(f);
        let pending_manual = matches!(
            (&state, &source),
            (FutureState::Running(Driver::Source), Some(Source::Manual))
        );
        let resolved = if pending_manual {
            self.settle(f, Settled::Done, v);
            true
        } else {
            false
        };
        if let Some(d) = dst {
            let old = self.swap_reg(d, Slot::bool(resolved));
            if self.is_ref(self.regs_ty(d)) {
                self.heap().release(old);
            }
        }
        Ok(())
    }
}
