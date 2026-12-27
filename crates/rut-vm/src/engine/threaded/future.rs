//! Threaded future bodies: the four future ops — the body mints
//! (`MakeFuture` / `MakeFutureI`, the MakeClosure law's retain
//! discipline), the host mint (`HostFuture`), and the await (the one
//! op that parks the running task's call stack). A crossing may
//! relocate the stack — the await answers `Done(Parked)` (the step
//! ends) or `Redispatch` (the body was entered inline).

use super::*;
use crate::engine::task::{Park, Waiting};
use crate::heap::Listener;

impl Vm {
    /// `MakeFuture` — mint a cold future over the body `func`: the
    /// thunk is a closure cell over the pooled argument registers (the
    /// MakeClosure law: each ref-typed capture retained), `dst`'s
    /// declared type is the `Future<T>` row.
    pub(crate) unsafe fn t_make_future(
        &mut self,
        op: &Op,
        regs: *mut Slot,
        pc: u32,
    ) -> Result<Flow<Step>, Trap> {
        let Op::MakeFuture {
            dst,
            func,
            argv_off,
            argc,
        } = op
        else {
            unreachable_op!("op_makefuture: unexpected op")
        };
        let prog = self.code().program_rc();
        let captures = self.cur_argv(&prog, *argv_off, *argc);
        let caps: Vec<Slot> = captures
            .iter()
            .map(|&c| unsafe { *regs.add(c as usize) })
            .collect();
        let nparams = self.code().program().funcs[*func as usize].params.len();
        let cap_tys: Vec<TypeId> = (nparams.saturating_sub(caps.len())..nparams)
            .map(|i| self.param_ty(*func, i))
            .collect();
        for (&c, &t) in caps.iter().zip(cap_tys.iter()) {
            if self.is_ref(t) {
                self.heap().retain(c);
            }
        }
        let thunk = self.heap().alloc_closure(*func, caps)?;
        // the thunk's MINT reference is the future's body reference —
        // no release here (the future cell owns it from now on)
        let fut = self.heap().alloc_future(self.regs_ty(*dst), thunk, None)?;
        self.store_result_raw(regs, *dst, fut);
        Ok(Flow::Next(pc + 1))
    }

    /// `MakeFutureI` — the interface twin: `func` is read from
    /// `vtables[recv_ty][slot]` by `CallI`'s receiver law.
    pub(crate) unsafe fn t_make_future_i(
        &mut self,
        op: &Op,
        regs: *mut Slot,
        pc: u32,
    ) -> Result<Flow<Step>, Trap> {
        let Op::MakeFutureI {
            dst,
            slot,
            argv_off,
            argc,
        } = op
        else {
            unreachable_op!("op_makefuturei: unexpected op")
        };
        let prog = self.code().program_rc();
        let captures = self.cur_argv(&prog, *argv_off, *argc);
        let recv = captures[0];
        let ty = self
            .scalar_recv_ty(recv)
            .unwrap_or_else(|| self.effective_ty(self.reg(recv)));
        // the declared-fill law: every declared (type × interface) pair
        // answers EVERY slot of that interface — the walk's finish
        // (the Linker's `Program::finish`)
        let Some(func) = self.code().program().vtables[ty.as_bits() as usize][*slot as usize]
        else {
            unreachable!("declared-fill law, the Linker (Program::finish)")
        };
        let caps: Vec<Slot> = captures
            .iter()
            .map(|&c| unsafe { *regs.add(c as usize) })
            .collect();
        let nparams = self.code().program().funcs[func as usize].params.len();
        let cap_tys: Vec<TypeId> = (nparams.saturating_sub(caps.len())..nparams)
            .map(|i| self.param_ty(func, i))
            .collect();
        for (&c, &t) in caps.iter().zip(cap_tys.iter()) {
            if self.is_ref(t) {
                self.heap().retain(c);
            }
        }
        let thunk = self.heap().alloc_closure(func, caps)?;
        // the thunk's MINT reference is the future's body reference
        let fut = self.heap().alloc_future(self.regs_ty(*dst), thunk, None)?;
        self.store_result_raw(regs, *dst, fut);
        Ok(Flow::Next(pc + 1))
    }

    /// `HostFuture` — mint a RUNNING future over a host async fn's
    /// state cell (the `opaque` the `<name>__start` row answered) and
    /// its three rows.
    pub(crate) unsafe fn t_host_future(
        &mut self,
        op: &Op,
        regs: *mut Slot,
        pc: u32,
    ) -> Result<Flow<Step>, Trap> {
        let Op::HostFuture {
            dst,
            cell,
            poll,
            take,
            cancel,
        } = op
        else {
            unreachable_op!("op_hostfuture: unexpected op")
        };
        let state = unsafe { *regs.add(*cell as usize) };
        self.heap().retain(state);
        let fut = self.heap().alloc_future(
            self.regs_ty(*dst),
            Slot::null(),
            Some(Source::Host {
                cell: state,
                poll: *poll,
                take: *take,
                cancel: *cancel,
            }),
        )?;
        {
            let c = cell_of(fut);
            let CellData::Future(fc) = &c.data else {
                unreachable!("the mint is a future cell")
            };
            fc.borrow_mut().state = FutureState::Running(Driver::Source);
        }
        self.store_result_raw(regs, *dst, fut);
        Ok(Flow::Next(pc + 1))
    }

    /// `Await` — the one park. Resolves the future's state against the
    /// running task: settled answers at once, a cold body drives INLINE
    /// on this stack (its frame's `Ret` settles the future and lands
    /// the answer in `dst`), a cold race starts and re-resolves, a
    /// running future parks this task as its listener.
    pub(crate) unsafe fn t_await(
        &mut self,
        op: &Op,
        regs: *mut Slot,
        pc: u32,
    ) -> Result<Flow<Step>, Trap> {
        let Op::Await { fut, dst } = op else {
            unreachable_op!("op_await: unexpected op")
        };
        let Some(id) = self.sched().active else {
            return Err(Trap::new(TrapKind::Invalid, "await outside an async body"));
        };
        let f = unsafe { *regs.add(*fut as usize) };
        loop {
            enum Verdict {
                Done(Slot),
                Failed(Trap),
                Cancelled,
                StartRace,
                InlineBody {
                    func: u32,
                    caps: Vec<Slot>,
                    thunk: Slot,
                },
                Park,
            }
            let verdict = {
                let c = cell_of(f);
                let CellData::Future(fc) = &c.data else {
                    unreachable!("await on a non-future register (compiler-guaranteed)")
                };
                // the state read borrows; every mutation re-borrows
                // fresh so no Ref guard crosses a call
                let state_kind = {
                    let fc = fc.borrow();
                    match &fc.state {
                        FutureState::Settled(Settled::Done) => Some(0),
                        FutureState::Settled(Settled::Failed(_)) => Some(1),
                        FutureState::Settled(Settled::Cancelled) => Some(2),
                        FutureState::Running(_) => Some(3),
                        FutureState::Cold => None,
                    }
                };
                match state_kind {
                    Some(0) => Verdict::Done(fc.borrow().answer),
                    Some(1) => match &fc.borrow().state {
                        FutureState::Settled(Settled::Failed(t)) => Verdict::Failed(t.clone()),
                        _ => unreachable!("the state read was a failure"),
                    },
                    Some(2) => Verdict::Cancelled,
                    Some(3) => Verdict::Park,
                    None => {
                        let (is_race, has_body) = {
                            let fc = fc.borrow();
                            (matches!(fc.source, Some(Source::Race { .. })), !unsafe {
                                fc.body.r.is_null()
                            })
                        };
                        if is_race {
                            Verdict::StartRace
                        } else if has_body {
                            // take the thunk out: the future's reference moves here
                            let thunk = {
                                let mut fc = fc.borrow_mut();
                                std::mem::replace(&mut fc.body, Slot::null())
                            };
                            let (func, caps) = match &cell_of(thunk).data {
                                CellData::Closure { func, captures } => (*func, captures.clone()),
                                _ => unreachable!(
                                    "the future's body is a closure cell (MakeFuture's mint)"
                                ),
                            };
                            Verdict::InlineBody { func, caps, thunk }
                        } else {
                            unreachable!(
                                "a cold future carries a body or an unstarted race (the mints guarantee)"
                            )
                        }
                    }
                    _ => unreachable!("the state read named a verdict"),
                }
            };
            match verdict {
                Verdict::Done(ans) => {
                    // write dst (retain iff answer-ref; release the displaced value)
                    if self.future_answer_ref(cell_of(f).ty) {
                        self.heap().retain(ans);
                    }
                    let old = unsafe { *regs.add(*dst as usize) };
                    unsafe { *regs.add(*dst as usize) = ans };
                    if self.is_ref(self.regs_ty(*dst)) {
                        self.heap().release(old);
                    }
                    return Ok(Flow::Next(pc + 1));
                }
                Verdict::Failed(t) => return Err(t),
                Verdict::Cancelled => {
                    self.cancel_task(id);
                    // the stack is gone — Done ends the step, no reg access
                    return Ok(Flow::Done(Step::Cancelled));
                }
                Verdict::StartRace => {
                    self.start_race(f)?;
                    continue; // re-resolve: the race may have decided at once
                }
                Verdict::InlineBody { func, caps, thunk } => {
                    // the awaiter drives the body INLINE on its own
                    // stack: the future turns Running(Task(id)) — this
                    // task is its driver — and the body's frame lands
                    // above the awaiter with `dst` as its ret. The pc
                    // advances BEFORE the enter (the body-owns-the-pc
                    // law: the frame pops back here and must resume
                    // AFTER the await)
                    {
                        let c = cell_of(f);
                        let CellData::Future(fc) = &c.data else {
                            unreachable!("re-read of the future cell")
                        };
                        fc.borrow_mut().state = FutureState::Running(Driver::Task(id));
                    }
                    self.top_rut_mut().pc = pc + 1;
                    {
                        let d = self.domains();
                        d.heap.retain(f);
                        d.stack
                            .enter_slots(d.code, d.heap, func, &caps, Some(*dst), f);
                    }
                    self.heap().release(thunk); // the stack's registers hold the captures now
                    return Ok(Flow::Redispatch);
                }
                Verdict::Park => {
                    // the cancel flag fires at the park (law 7: the
                    // flagged running task dies at its next park)
                    if self
                        .domains()
                        .sched
                        .tasks
                        .get(id)
                        .is_some_and(|t| t.cancel_requested)
                    {
                        self.cancel_task(id);
                        return Ok(Flow::Done(Step::Cancelled));
                    }
                    let is_host = {
                        let c = cell_of(f);
                        let CellData::Future(fc) = &c.data else {
                            unreachable!("re-read of the future cell")
                        };
                        let mut fc = fc.borrow_mut();
                        fc.listeners.push(Listener::Task {
                            task: id,
                            dst: *dst,
                        });
                        matches!(fc.source, Some(Source::Host { .. }))
                    };
                    {
                        let d = self.domains();
                        let task = d.sched.tasks.get_mut(id).expect("live task");
                        task.park = Park::Waiting;
                        task.waiting = Some(Waiting { fut: f });
                    }
                    if is_host {
                        // A1: the park is a watcher — the future joins the poll set
                        self.note_host_pending(f);
                    }
                    // resume continues AFTER the await
                    self.top_rut_mut().pc = pc + 1;
                    return Ok(Flow::Done(Step::Parked));
                }
            }
        }
    }
}
