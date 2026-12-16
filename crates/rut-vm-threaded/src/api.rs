//! The backend-neutral contract between the dispatch engine and the VM.
//!
//! `rut-vm` implements [`Machine`]; `native/` (threaded) and `wasm/` (loop)
//! drive it. The trait is generic over the VM's result / error / word types
//! via associated types, so this crate never names `Value`, `Trap`, or
//! `Slot`.
//!
//! **State is threaded as arguments.** A handler receives the code base, the
//! tag base, the register base, the pc, and the fuel counters, so the hot
//! loop touches no `self` memory and reads the current op directly. This is
//! the shape the reference tail-call interpreters use (and what the
//! `dispatch_bench` here measures as ~25% faster than a match loop).
//!
//! Every real `Op` has one row in [`crate::op_table!`]; the tag constants,
//! [`tag_of`], and the [`Machine`] op methods below are all generated from
//! that single list. There is no slow/bail tag: a handler answers
//! `Result<Flow<_>, _>` directly and both backends return
//! `Result<M::Out, M::Err>`.

use rut_ir::ops::Op;

// ---- op tags ----

macro_rules! op_tags {
    ($(($tag:ident, $num:literal, $op:ident, $t:ident, $pat:pat)),* $(,)?) => {
        $(
            pub const $tag: u8 = $num;
        )*
    };
}
crate::op_table!(op_tags);

/// The number of op tag slots (including withdrawn gaps).
pub const NTAGS: usize = 89;

macro_rules! op_tag_of {
    ($(($tag:ident, $num:literal, $op:ident, $t:ident, $pat:pat)),* $(,)?) => {
        /// The tag for a real op. Exhaustive over every `Op` variant; the
        /// layout pin is never constructed and panics loudly if it is.
        pub fn tag_of(op: &Op) -> u8 {
            match op {
                $($pat => $tag,)*
                Op::Pad { .. } => {
                    unreachable!("Op::Pad is the layout pin and is never constructed")
                }
            }
        }
    };
}
crate::op_table!(op_tag_of);

/// The next step of a threaded op in the current frame.
pub enum Flow<O> {
    Next(u32),
    Done(O),
    /// the frame changed (call/ret) or the register storage may have moved:
    /// re-read through `frame_ptrs` and continue
    Redispatch,
}

/// A snapshot of the hot frame state, handed to the threaded handlers.
pub struct ThreadState<W> {
    pub code: *const Op,
    pub tags: *const u8,
    pub regs: *mut W,
    pub pc: u32,
    /// `-1` = unlimited; otherwise remaining ops
    pub fuel: i64,
    pub fuel_used: u64,
}

macro_rules! machine_ops {
    ($(($tag:ident, $num:literal, $op:ident, $t:ident, $pat:pat)),* $(,)?) => {
        $(
            /// # Safety
            ///
            /// See the [`Machine`] trait docs: `op` must be this handler's op (the
            /// engine's tag table guarantees the match) and `regs`/`pc` follow the
            /// register-file contract.
            unsafe fn $op(
                &mut self,
                op: &Op,
                regs: *mut Self::Word,
                pc: u32,
            ) -> Result<Flow<Self::Out>, Self::Err> {
                let _ = (op, regs, pc);
                unimplemented!(concat!(stringify!($op), ": not threaded by this Machine"))
            }
        )*
    };
}

/// A machine the threaded dispatch engine can run.
///
/// # Safety (op handlers)
///
/// Every `unsafe fn op_*` method is called by the dispatch engine with the
/// contract below; implementations must uphold it, callers (the two
/// dispatch backends) must guarantee it:
///
/// - `op` is the op the handler was selected for — the engine picks the
///   handler through the tag→handler table, so the `Op` variant always
///   matches the method (implementations keep the runtime `unreachable_op!`
///   check as the clean-panic backstop).
/// - `regs` points to the current frame's register file, long enough for
///   every register index embedded in `op` (the verifier guarantees
///   register indices stay in range).
/// - `regs` points into the machine's own storage and is valid only across
///   code that cannot move it. A body that runs anything able to grow that
///   storage (a host crossing — the host may re-enter the machine) must
///   answer `Flow::Redispatch` with the pc already advanced: both dispatchers
///   re-derive the base through `frame_ptrs` on `Redispatch` and carry the
///   argument pointer unchanged on `Next`.
/// - `pc` is the index of `op` in the current frame's code.
///
/// The method may read `*op` freely and must not do anything through
/// `regs` beyond reading/writing the registers `op` names.
pub trait Machine {
    type Out;
    type Err;
    type Word;

    /// Read the current frame's hot state.
    fn thread_state(&mut self) -> ThreadState<Self::Word>;
    /// Park on fuel exhaustion and return the trap.
    fn park(&mut self, pc: u32, fuel_used: u64) -> Self::Err;
    /// Write the fuel counters back (used by `Redispatch`); the pc is
    /// already in the VM (set by the call/ret body).
    fn sync_fuel(&mut self, fuel: i64, fuel_used: u64) {
        let _ = (fuel, fuel_used);
        unimplemented!("sync_fuel: not threaded by this Machine")
    }
    /// Fast path for `Flow::Redispatch`: the frame pointers + pc only, with
    /// no fuel reads/writes (the engine keeps fuel in its arguments).
    fn frame_ptrs(&mut self) -> (*const Op, *const u8, *mut Self::Word, u32) {
        let _ = self;
        unimplemented!("frame_ptrs: not threaded by this Machine")
    }

    crate::op_table!(machine_ops);
}

/// A threaded handler: same ABI, arguments, and return type for every op (a
/// `become` requirement).
#[cfg(rut_threaded)]
pub type Handler<M> =
    extern "rust-preserve-none" fn(
        *mut M,                    // machine
        *const (),                 // handler table (type-erased)
        *const Op,                 // code base
        *const u8,                 // tag base
        *mut <M as Machine>::Word, // register base
        u32,                       // pc
        i64,                       // fuel (-1 = unlimited)
        u64,                       // fuel_used
    ) -> Result<<M as Machine>::Out, <M as Machine>::Err>;

/// The op handler table, built once per `Machine` instantiation. On
/// non-threaded targets it carries no data.
/// Owned by value: `NTAGS` fn pointers (`Copy`), one memcpy per `Vm` — no
/// `Rc`, no statics, no lazy init anywhere. `Copy` is manual (a derive
/// would demand `M: Copy`, which no `Machine` is).
#[cfg(rut_threaded)]
pub struct Table<M: Machine> {
    pub(crate) entries: [Handler<M>; NTAGS],
}

#[cfg(rut_threaded)]
impl<M: Machine> Clone for Table<M> {
    fn clone(&self) -> Self {
        *self
    }
}
#[cfg(rut_threaded)]
impl<M: Machine> Copy for Table<M> {}

#[cfg(not(rut_threaded))]
pub struct Table<M: Machine>(pub(crate) core::marker::PhantomData<fn() -> M>);

#[cfg(not(rut_threaded))]
impl<M: Machine> Clone for Table<M> {
    fn clone(&self) -> Self {
        *self
    }
}
#[cfg(not(rut_threaded))]
impl<M: Machine> Copy for Table<M> {}
