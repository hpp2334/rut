//! The host future's embedder side (phase 4): [`Completer`] — the ONE
//! helper a `pub host async fn`'s body needs — and the
//! [`register_async!`](crate::register_async) sugar that turns one
//! closure into the row family the weave drives.
//!
//! The arrangement (the host lane): calling a host
//! async fn mints a COLD engine-woven Future frame whose state field
//! holds a HOST cell — the opaque box `<name>__start` answers, a
//! [`Completer`] sealed by [`Answer`]'s into_slot. The frame's
//! `Future::yield` vtable fill is the compiler-minted wrapper; it reads
//! the frame's cancelled flag and maps it to the `__cancel` arm and
//! drives the `__yield` resumption probe (0 pending / 1 ready / 2
//! failed), then `__take` marshals the answer onto the heap ON the VM
//! thread (a phase-1 return lane). The embedder's body is ONE closure: the
//! sugar mints the wake-wired state cell and HANDS it to the body
//! (the start closure's first parameter is the future's
//! [`Completer`]); the body spawns work, hands out a clone,
//! `complete`/`fail` from the worker.
//!
//! THREAD LAW: the VM stays single-threaded. Workers touch only the
//! Completer's atomics + Mutex slot AND the machine's wake cell — a
//! settle's `bump` (the condvar notify after the slot store) is the
//! workers' one extra touch. A clone shares the `Arc<Inner<T>>`, whose
//! `wakes` field holds the machine's own `Arc<HostWakes>` — state and
//! cell travel together; the rut cells are minted by `__take`/
//! `into_slot` on the VM thread. `std::thread` appears only in
//! embedder closures, never here (`tests/wake.rs` plays the
//! embedder's worker — those are the exception, not machinery).

use std::sync::{Arc, Mutex};

use rut_ir::types::{Shape, TypeId, TY_OPAQUE};

use crate::engine::HostWakesHandle;
use crate::engine::Vm;
use crate::heap::{Slot, Trap, TrapKind};
use crate::host::ret::{expect_kind, sealed, Answer, Ret};
use crate::host::Opaque;

/// The probe's wire values — `<name>__yield`'s answer and the
/// completer's state word.
pub const PENDING: i32 = 0;
pub const READY: i32 = 1;
pub const FAILED: i32 = 2;
/// The shared state: atomics + a Mutex slot + the machine's wake
/// cell — the ONLY thing a worker thread touches (the thread law).
struct Inner<T> {
    /// 0 pending / 1 ready / 2 failed — the release/acquire pair with
    /// the slot below makes `poll`'s answer authoritative.
    done: std::sync::atomic::AtomicU64,
    slot: Mutex<Option<Result<T, String>>>,
    /// the machine's ONE wake cell — `complete`/`fail` bump it AFTER
    /// the settle (the signal never precedes the settle)
    wakes: HostWakesHandle,
}

/// A host future's completion cell: `complete`/`fail` are callable
/// from ANY thread (worker → VM is one-directional, atomics + Mutex
/// only); `poll` is the driving loop's probe; `take_result` drains the
/// answer on the VM thread (a `fail` message becomes the trap at the
/// await). Clone = another handle on the SAME cell — the closure hands
/// one to its worker and boxes one for the frame's state field.
///
/// The whole cell is one Arc internally, so the boxed clone and the
/// worker's clone share the state with no aliasing hazards and no
/// rut-vm-side threads.
pub struct Completer<T> {
    inner: Arc<Inner<T>>,
}

impl<T> Clone for Completer<T> {
    fn clone(&self) -> Self {
        Completer {
            inner: self.inner.clone(),
        }
    }
}

impl<T> Completer<T> {
    /// Mint a state cell wired to the machine's wake cell — every
    /// settle bumps the generation and wakes the parked driving loop.
    /// The old detached `new` is gone (no compat inside the
    /// workspace): an unwired settle — a future that completes while
    /// nobody notices — is exactly the silent-exit bug struct this
    /// lane exists to kill. The sugars mint through
    /// `Vm::host_wakes`; the body never mints by hand.
    pub fn with_wake(wakes: HostWakesHandle) -> Completer<T> {
        Completer {
            inner: Arc::new(Inner {
                done: std::sync::atomic::AtomicU64::new(PENDING as u64),
                slot: Mutex::new(None),
                wakes,
            }),
        }
    }

    /// The cell's identity: the `Arc`'s address. Every clone answers the
    /// same number; two live cells never collide. IDENTITY ONLY — the
    /// value names nothing else, must never be dereferenced or
    /// persisted, and means nothing once the cell is gone (the std
    /// http lane's cancel registry keys its id → source map by it;
    /// entries die with the futures they park).
    pub fn id(&self) -> usize {
        Arc::as_ptr(&self.inner) as usize
    }
}

impl<T: Answer> Completer<T> {
    /// Settle the future with its answer — from any thread. A late
    /// answer after a cancel is the DISCLOSED best-effort law: the
    /// thread runs to its blocking completion, the result is simply
    /// never taken.
    ///
    /// The wake ORDER is the law: the slot stores and `done` flips
    /// (Release) BEFORE the bump — a waiter woken by the bump reads a
    /// settled cell, and a waiter that parks after the settle never
    /// blocks (the generation already moved).
    pub fn complete(&self, v: T) {
        *self.inner.slot.lock().expect("completer slot") = Some(Ok(v));
        self.inner
            .done
            .store(READY as u64, std::sync::atomic::Ordering::Release);
        self.inner.wakes.bump();
    }

    /// Settle the future with a failure — the message traps at the
    /// await, through `__take`. Any thread. The wake order is
    /// `complete`'s: settle first, bump after — a failure wakes the
    /// machine too (the await must trap, not hang).
    pub fn fail(&self, msg: String) {
        *self.inner.slot.lock().expect("completer slot") = Some(Err(msg));
        self.inner
            .done
            .store(FAILED as u64, std::sync::atomic::Ordering::Release);
        self.inner.wakes.bump();
    }

    /// The driving loop's probe: 0 pending / 1 ready / 2 failed.
    pub fn poll(&self) -> i32 {
        self.inner.done.load(std::sync::atomic::Ordering::Acquire) as i32
    }

    /// Drain the answer (VM thread): a failed completer's message
    /// becomes the trap — the wrapper's `__take` call is where the
    /// await fails.
    pub fn take_result(&self) -> Result<T, Trap> {
        match self.poll() {
            PENDING => Err(Trap::new(
                TrapKind::Invalid,
                "async host function: the completer is still pending — take polls first (the weave's law)",
            )),
            READY => {
                let taken = self
                    .inner
                    .slot
                    .lock()
                    .expect("completer slot")
                    .take();
                match taken {
                    Some(Ok(v)) => Ok(v),
                    _ => Err(Trap::new(
                        TrapKind::Invalid,
                        "async host function: the answer was already taken (one await, one take)",
                    )),
                }
            }
            _ => {
                let msg = self
                    .inner
                    .slot
                    .lock()
                    .expect("completer slot")
                    .take();
                let msg = match msg {
                    Some(Err(m)) => m,
                    _ => "the host future failed".to_string(),
                };
                Err(Trap::new(TrapKind::Invalid, msg))
            }
        }
    }
}

/// The state cell's crossing: a host async fn's `__start` answers a
/// `Completer` and it crosses boxed under `opaque` — the shape the
/// minted `__start` thunk's row carries, so the boot join verifies the
/// pair structurally. `into_slot` news the host box ON THE VM THREAD
/// (the mint law); the rows recover it through
/// `Opaque<Completer<T>>`'s typed read (the payload token
/// checks the answer type).
impl<T: Answer + 'static> sealed::Sealed for Completer<T> {}
impl<T: Answer + 'static> Ret for Completer<T> {
    fn rust_name() -> &'static str {
        "Completer"
    }
    fn from_slot(vm: &Vm, slot: Slot, declared: TypeId) -> Result<Self, Trap> {
        expect_kind(vm, slot, declared, "Completer")?;
        let b = Opaque::<Completer<T>>::from_handle(&vm.heap().opaque_handle(unsafe { slot.r }))?;
        // a clone of the boxed handle — the same shared cell (the Arc),
        // never a copy of the state
        b.with(|c| c.clone())
    }
}
impl<T: Answer + 'static> Answer for Completer<T> {
    const SHAPE: Shape = Shape::elem(TY_OPAQUE);
    fn into_slot(self, vm: &mut Vm, declared: TypeId) -> Result<Slot, Trap> {
        let boxed = Opaque::alloc(vm, self)?;
        boxed.handle().clone().into_slot(vm, declared)
    }
}
/// The registration sugar for the host future lane — the mirror of
/// [`register!`](crate::register) for `pub host async fn` rows. ONE
/// closure (plus an optional abort hook) becomes the row family the
/// weave drives:
///
/// ```ignore
/// rut_vm::register_async!(hosts, "mypkg::fetch", (String,) -> Vec<u8>,
///     |c: Completer<Vec<u8>>, url: String| {
///         let w = c.clone();
///         std::thread::spawn(move || { let data = fetch(url); w.complete(data); });
///     });
/// ```
///
/// The closure's FIRST parameter is the future's [`Completer`] — the
/// sugar mints it (through `Vm::host_wakes`, the machine's ONE wake
/// cell) and hands it in; the body clones it for its worker and never
/// mints. The closure takes NO vm parameter (the
/// work leaves the VM; the virtual clock and the queues need none of
/// it). `T: Answer` — the compiler enforces "async answers are
/// crossing types". The macro emits all five bindings the
/// program can join:
///
/// - `<name>` — the decl row itself; the weave never dispatches it
///   (the call site mints the frame instead), so the body is the
///   teaching trap.
/// - `<name>__start(args...) -> opaque` — mints the wake-wired
///   Completer, hands it to the closure, boxes it: the state cell.
/// - `<name>__yield(state) -> i32` — the resumption probe
///   (0 pending / 1 ready / 2 failed).
/// - `<name>__take(state) -> T` — the answer onto the heap, marshaled
///   ON the VM thread; a failed completer traps here.
/// - `<name>__cancel(state)` — always registered (the wrapper's
///   cancel branch calls it unconditionally and the boot join is
///   eager): the abort closure when one is given, else the disclosed
///   no-op (the thread runs to its blocking completion; late results
///   are discarded).
///
/// The abort closure receives a `Completer<T>` clone of the state
/// cell — an `Arc` clone, safe to move anywhere, touching only the
/// atomics + Mutex slot + the wake cell's bump (the thread law).
#[macro_export]
macro_rules! register_async {
    ($hosts:expr, $name:literal, ($($t:ty),* $(,)?) -> $ret:ty, $start:expr $(,)?) => {
        $crate::register_async!(
            $hosts, $name, ($($t,)*) -> $ret, $start,
            move |_c: $crate::Completer<$ret>| {}
        )
    };
    ($hosts:expr, $name:literal, ($($t:ty),* $(,)?) -> $ret:ty, $start:expr, $abort:expr $(,)?) => {
        $crate::__register_async_rows!(
            $hosts, $name, ($($t,)*), $ret, $start, $abort
        )
    };
}

/// The row emitter. The user's two expressions are HOISTED into
/// hygienic locals before the registered `move` closures capture them
/// — an adapter that constructed the user closure per call would be
/// `FnOnce`, and the registry demands `FnMut`.
#[doc(hidden)]
#[macro_export]
macro_rules! __register_async_rows {
    // -- the fixed-arity rows, shared by every arity --
    ($hosts:expr, $name:literal, ($($t:ty,)*), $ret:ty, $start:expr, $abort:expr) => {{
        let __abort = $abort;
        $hosts.register::<_, ($crate::Opaque<$crate::Completer<$ret>>,), (), _>(
            concat!($name, "__cancel"),
            move |_vm: &mut $crate::interp::Vm,
                  state: $crate::Opaque<$crate::Completer<$ret>>| {
                let c = state.with(|c| c.clone())?;
                __abort(c);
                Ok(())
            },
        );
        $hosts.register::<_, ($crate::Opaque<$crate::Completer<$ret>>,), ::std::primitive::i32, _>(
            concat!($name, "__yield"),
            |_vm: &mut $crate::interp::Vm,
             state: $crate::Opaque<$crate::Completer<$ret>>| {
                state.with(|c| c.poll())
            },
        );
        $hosts.register::<_, ($crate::Opaque<$crate::Completer<$ret>>,), $ret, _>(
            concat!($name, "__take"),
            |_vm: &mut $crate::interp::Vm,
             state: $crate::Opaque<$crate::Completer<$ret>>| {
                // the answer crosses through the adapter's own
                // `Answer::into_slot` — the marshal happens ON the VM
                // thread; a failed completer's message IS the trap
                state.with(|c| c.take_result())?
            },
        );
        let __start = $start;
        $crate::__register_async_start!(
            $hosts, $name, ($($t,)*), $ret, __start
        );
    }};
}

/// The start row + the decl-row trap body, per arity (0..=8 — the
/// boundary's own cap). The user closure is registered FORWARDER-ONLY:
/// the adapter decodes the row's params and calls the closure with
/// them, plain.
#[doc(hidden)]
#[macro_export]
macro_rules! __register_async_start {
    ($hosts:expr, $name:literal, (), $ret:ty, $start:expr) => {
        $hosts.register::<_, (), $crate::Completer<$ret>, _>(
            concat!($name, "__start"),
            move |__vm: &mut $crate::interp::Vm| {
                // the sugar mints the state cell wired to the
                // machine's ONE wake cell and hands it to the body —
                // the body never mints, so an unwired settle (a
                // future that completes while nobody notices) cannot
                // exist
                let __c = $crate::Completer::with_wake(__vm.host_wakes());
                $start(__c.clone());
                Ok(__c)
            },
        );
        $hosts.register::<_, (), $ret, _>(
            $name,
            move |_vm: &mut $crate::interp::Vm| -> ::std::result::Result<$ret, $crate::Trap> {
                Err($crate::Trap::new(
                    $crate::TrapKind::Invalid,
                    format!(
                        "async host function `{}` called through its decl row — the weave mints the future at the call site; `await` (or `launch_future`) drives it",
                        $name
                    ),
                ))
            },
        );
    };
    ($hosts:expr, $name:literal, ($t0:ty,), $ret:ty, $start:expr) => {
        $hosts.register::<_, ($t0,), $crate::Completer<$ret>, _>(
            concat!($name, "__start"),
            move |__vm: &mut $crate::interp::Vm, a0: $t0| {
                let __c = $crate::Completer::with_wake(__vm.host_wakes());
                $start(__c.clone(), a0);
                Ok(__c)
            },
        );
        $hosts.register::<_, ($t0,), $ret, _>(
            $name,
            move |_vm: &mut $crate::interp::Vm, _a0: $t0| -> ::std::result::Result<$ret, $crate::Trap> {
                Err($crate::Trap::new(
                    $crate::TrapKind::Invalid,
                    format!(
                        "async host function `{}` called through its decl row — the weave mints the future at the call site; `await` (or `launch_future`) drives it",
                        $name
                    ),
                ))
            },
        );
    };
    ($hosts:expr, $name:literal, ($t0:ty, $t1:ty,), $ret:ty, $start:expr) => {
        $hosts.register::<_, ($t0, $t1), $crate::Completer<$ret>, _>(
            concat!($name, "__start"),
            move |__vm: &mut $crate::interp::Vm, a0: $t0, a1: $t1| {
                let __c = $crate::Completer::with_wake(__vm.host_wakes());
                $start(__c.clone(), a0, a1);
                Ok(__c)
            },
        );
        $hosts.register::<_, ($t0, $t1), $ret, _>(
            $name,
            move |_vm: &mut $crate::interp::Vm, _a0: $t0, _a1: $t1| -> ::std::result::Result<$ret, $crate::Trap> {
                Err($crate::Trap::new(
                    $crate::TrapKind::Invalid,
                    format!(
                        "async host function `{}` called through its decl row — the weave mints the future at the call site; `await` (or `launch_future`) drives it",
                        $name
                    ),
                ))
            },
        );
    };
    ($hosts:expr, $name:literal, ($t0:ty, $t1:ty, $t2:ty,), $ret:ty, $start:expr) => {
        $hosts.register::<_, ($t0, $t1, $t2), $crate::Completer<$ret>, _>(
            concat!($name, "__start"),
            move |__vm: &mut $crate::interp::Vm, a0: $t0, a1: $t1, a2: $t2| {
                let __c = $crate::Completer::with_wake(__vm.host_wakes());
                $start(__c.clone(), a0, a1, a2);
                Ok(__c)
            },
        );
        $hosts.register::<_, ($t0, $t1, $t2), $ret, _>(
            $name,
            move |_vm: &mut $crate::interp::Vm, _a0: $t0, _a1: $t1, _a2: $t2| -> ::std::result::Result<$ret, $crate::Trap> {
                Err($crate::Trap::new(
                    $crate::TrapKind::Invalid,
                    format!(
                        "async host function `{}` called through its decl row — the weave mints the future at the call site; `await` (or `launch_future`) drives it",
                        $name
                    ),
                ))
            },
        );
    };
    ($hosts:expr, $name:literal, ($t0:ty, $t1:ty, $t2:ty, $t3:ty,), $ret:ty, $start:expr) => {
        $hosts.register::<_, ($t0, $t1, $t2, $t3), $crate::Completer<$ret>, _>(
            concat!($name, "__start"),
            move |__vm: &mut $crate::interp::Vm, a0: $t0, a1: $t1, a2: $t2, a3: $t3| {
                let __c = $crate::Completer::with_wake(__vm.host_wakes());
                $start(__c.clone(), a0, a1, a2, a3);
                Ok(__c)
            },
        );
        $hosts.register::<_, ($t0, $t1, $t2, $t3), $ret, _>(
            $name,
            move |_vm: &mut $crate::interp::Vm, _a0: $t0, _a1: $t1, _a2: $t2, _a3: $t3| -> ::std::result::Result<$ret, $crate::Trap> {
                Err($crate::Trap::new(
                    $crate::TrapKind::Invalid,
                    format!(
                        "async host function `{}` called through its decl row — the weave mints the future at the call site; `await` (or `launch_future`) drives it",
                        $name
                    ),
                ))
            },
        );
    };
    ($hosts:expr, $name:literal, ($t0:ty, $t1:ty, $t2:ty, $t3:ty, $t4:ty,), $ret:ty, $start:expr) => {
        $hosts.register::<_, ($t0, $t1, $t2, $t3, $t4), $crate::Completer<$ret>, _>(
            concat!($name, "__start"),
            move |__vm: &mut $crate::interp::Vm, a0: $t0, a1: $t1, a2: $t2, a3: $t3, a4: $t4| {
                let __c = $crate::Completer::with_wake(__vm.host_wakes());
                $start(__c.clone(), a0, a1, a2, a3, a4);
                Ok(__c)
            },
        );
        $hosts.register::<_, ($t0, $t1, $t2, $t3, $t4), $ret, _>(
            $name,
            move |_vm: &mut $crate::interp::Vm, _a0: $t0, _a1: $t1, _a2: $t2, _a3: $t3, _a4: $t4| -> ::std::result::Result<$ret, $crate::Trap> {
                Err($crate::Trap::new(
                    $crate::TrapKind::Invalid,
                    format!(
                        "async host function `{}` called through its decl row — the weave mints the future at the call site; `await` (or `launch_future`) drives it",
                        $name
                    ),
                ))
            },
        );
    };
    ($hosts:expr, $name:literal, ($t0:ty, $t1:ty, $t2:ty, $t3:ty, $t4:ty, $t5:ty,), $ret:ty, $start:expr) => {
        $hosts.register::<_, ($t0, $t1, $t2, $t3, $t4, $t5), $crate::Completer<$ret>, _>(
            concat!($name, "__start"),
            move |__vm: &mut $crate::interp::Vm,
                  a0: $t0,
                  a1: $t1,
                  a2: $t2,
                  a3: $t3,
                  a4: $t4,
                  a5: $t5| {
                let __c = $crate::Completer::with_wake(__vm.host_wakes());
                $start(__c.clone(), a0, a1, a2, a3, a4, a5);
                Ok(__c)
            },
        );
        $hosts.register::<_, ($t0, $t1, $t2, $t3, $t4, $t5), $ret, _>(
            $name,
            move |_vm: &mut $crate::interp::Vm, _a0: $t0, _a1: $t1, _a2: $t2, _a3: $t3, _a4: $t4, _a5: $t5| -> ::std::result::Result<$ret, $crate::Trap> {
                Err($crate::Trap::new(
                    $crate::TrapKind::Invalid,
                    format!(
                        "async host function `{}` called through its decl row — the weave mints the future at the call site; `await` (or `launch_future`) drives it",
                        $name
                    ),
                ))
            },
        );
    };
    ($hosts:expr, $name:literal, ($t0:ty, $t1:ty, $t2:ty, $t3:ty, $t4:ty, $t5:ty, $t6:ty,), $ret:ty, $start:expr) => {
        $hosts.register::<_, ($t0, $t1, $t2, $t3, $t4, $t5, $t6), $crate::Completer<$ret>, _>(
            concat!($name, "__start"),
            move |__vm: &mut $crate::interp::Vm,
                  a0: $t0,
                  a1: $t1,
                  a2: $t2,
                  a3: $t3,
                  a4: $t4,
                  a5: $t5,
                  a6: $t6| {
                let __c = $crate::Completer::with_wake(__vm.host_wakes());
                $start(__c.clone(), a0, a1, a2, a3, a4, a5, a6);
                Ok(__c)
            },
        );
        $hosts.register::<_, ($t0, $t1, $t2, $t3, $t4, $t5, $t6), $ret, _>(
            $name,
            move |_vm: &mut $crate::interp::Vm, _a0: $t0, _a1: $t1, _a2: $t2, _a3: $t3, _a4: $t4, _a5: $t5, _a6: $t6| -> ::std::result::Result<$ret, $crate::Trap> {
                Err($crate::Trap::new(
                    $crate::TrapKind::Invalid,
                    format!(
                        "async host function `{}` called through its decl row — the weave mints the future at the call site; `await` (or `launch_future`) drives it",
                        $name
                    ),
                ))
            },
        );
    };
    ($hosts:expr, $name:literal, ($t0:ty, $t1:ty, $t2:ty, $t3:ty, $t4:ty, $t5:ty, $t6:ty, $t7:ty,), $ret:ty, $start:expr) => {
        $hosts.register::<_, ($t0, $t1, $t2, $t3, $t4, $t5, $t6, $t7), $crate::Completer<$ret>, _>(
            concat!($name, "__start"),
            move |__vm: &mut $crate::interp::Vm,
                  a0: $t0,
                  a1: $t1,
                  a2: $t2,
                  a3: $t3,
                  a4: $t4,
                  a5: $t5,
                  a6: $t6,
                  a7: $t7| {
                let __c = $crate::Completer::with_wake(__vm.host_wakes());
                $start(__c.clone(), a0, a1, a2, a3, a4, a5, a6, a7);
                Ok(__c)
            },
        );
        $hosts.register::<_, ($t0, $t1, $t2, $t3, $t4, $t5, $t6, $t7), $ret, _>(
            $name,
            move |_vm: &mut $crate::interp::Vm, _a0: $t0, _a1: $t1, _a2: $t2, _a3: $t3, _a4: $t4, _a5: $t5, _a6: $t6, _a7: $t7| -> ::std::result::Result<$ret, $crate::Trap> {
                Err($crate::Trap::new(
                    $crate::TrapKind::Invalid,
                    format!(
                        "async host function `{}` called through its decl row — the weave mints the future at the call site; `await` (or `launch_future`) drives it",
                        $name
                    ),
                ))
            },
        );
    };
}
