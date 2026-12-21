//! The host's typed view over a store entry: [`Opaque<T>`] owns one
//! arena reference and reaches the payload through the entry's borrow
//! guard. It flows the machine only where the store lives behind it
//! (`alloc`, `with_mut`, `alloc_hosted`) — and the worker-born answer
//! ([`Hosted<T>`], the async twin of the hosted mint) lives beside it.
use std::any::Any;
use std::cell::Cell;
use std::marker::PhantomData;

use rut_ir::types::{Shape, TypeId, TY_OPAQUE};

use crate::engine::Vm;
use crate::heap::store::{OpaqueEntry, BORROW_MUT};
use crate::heap::{Heap, HostPayload, OpaqueRef, Slot, Trap, TrapKind};
use crate::host::ret::{sealed, Answer};

/// The host's typed view over a store entry: `alloc`
/// news any `'static` Rust value into the store (no finalize hook —
/// the plain-embedder mint), `alloc_hosted` news a [`HostPayload`] and
/// wires its hook, and `from_handle` re-decodes a handle with the
/// checked-borrow law (`payload.is::<T>()` — a wrong `T` is a checked
/// error naming both sides, never UB; a rut-value box answering a Host
/// decode names the recovery). `with`/`with_mut` borrow the payload for
/// the closure's duration — the guards live on the store entry (same
/// BORROW_MUT law, new home), and `with_mut` flows the VM because the
/// store lives behind it: the exclusive borrow's closure reaches the
/// heap for in-crossing rc work (P5's crossings), no stale captures.
pub struct Opaque<T: 'static> {
    handle: OpaqueRef,
    _marker: PhantomData<fn() -> T>,
}

impl<T: 'static> Opaque<T> {
    /// News the box: `val` moves into the store immediately, its shallow
    /// `size_of::<T>()` charged to the heap budget. No
    /// finalize hook — see [`Opaque::alloc_hosted`].
    pub fn alloc(vm: &mut Vm, val: T) -> Result<Opaque<T>, Trap> {
        let slot = vm.heap().alloc_host_box(val, None)?;
        let handle = vm.heap().opaque_handle_take(unsafe { slot.r });
        Ok(Opaque {
            handle,
            _marker: PhantomData,
        })
    }

    /// Same check over a bare handle. The payload's own `Any` vtable
    /// carries the type token — `is::<T>` is the check, so a wrong-type
    /// borrow is a checked error, never UB. `type_name` (kept in the
    /// entry, unrecoverable from the erased box) names what it holds.
    pub fn from_handle(h: &OpaqueRef) -> Result<Opaque<T>, Trap> {
        let cell = unsafe { &*h.entry_ptr() };
        let OpaqueEntry::Host(host) = &cell.e else {
            return Err(Trap::new(
                TrapKind::Invalid,
                "the box holds a rut value, not a host payload — recover it with `downcast<T>` on the rut side",
            ));
        };
        if !host.payload.is::<T>() {
            return Err(Trap::new(
                TrapKind::Invalid,
                format!(
                    "host box holds `{}`, not `{}`",
                    host.type_name,
                    std::any::type_name::<T>()
                ),
            ));
        }
        Ok(Opaque {
            handle: h.clone(),
            _marker: PhantomData,
        })
    }

    /// Shared borrow for the closure's duration. Nested `with`s stack;
    /// an active `with_mut` excludes them. The guard lives on the store
    /// entry (reachable through the view's own handle — the rc it holds
    /// pins the entry for the borrow's scope), so the shared borrow needs
    /// no VM; `with_mut` is the shape that flows it (P5's in-crossing rc
    /// law runs its heap work inside the exclusive borrow).
    pub fn with<R>(&self, f: impl FnOnce(&T) -> R) -> Result<R, Trap> {
        let (payload, borrows) = self.boxed();
        if borrows.get() == BORROW_MUT {
            return Err(Trap::new(
                TrapKind::Invalid,
                "host box is `&mut`-borrowed by an outer host call",
            ));
        }
        borrows.set(borrows.get() + 1);
        let out = f(payload
            .downcast_ref::<T>()
            .expect("Opaque<T> holds a T — checked at from_handle/alloc"));
        borrows.set(borrows.get() - 1);
        Ok(out)
    }

    /// Exclusive borrow for the closure's duration. A re-entrant
    /// `vm.call` reaching another host fn that borrows the same box
    /// traps `borrowed by host` instead of aliasing.
    pub fn with_mut<R>(
        &self,
        vm: &mut Vm,
        f: impl FnOnce(&mut Vm, &mut T) -> R,
    ) -> Result<R, Trap> {
        // SAFETY: `with_mut` is the only caller and checks the borrow
        // guard right below before any use — the contract `boxed_mut`
        // documents.
        let (payload, borrows) = unsafe { self.boxed_mut() };
        if borrows.get() != 0 {
            return Err(Trap::new(
                TrapKind::Invalid,
                "host box is borrowed by an outer host call",
            ));
        }
        borrows.set(BORROW_MUT);
        let out = f(
            vm,
            payload
                .downcast_mut::<T>()
                .expect("Opaque<T> holds a T — checked at from_handle/alloc"),
        );
        borrows.set(0);
        Ok(out)
    }

    /// The erased handle: the box's `Opaque` identity, for
    /// passing the box through typed `call`/host-fn boundaries.
    pub fn handle(&self) -> &OpaqueRef {
        &self.handle
    }

    /// The erased payload and its borrow guard (always a Host entry —
    /// `from_handle`/`alloc` constructed it).
    fn boxed(&self) -> (&dyn Any, &Cell<u32>) {
        let cell = unsafe { &*self.handle.entry_ptr() };
        let OpaqueEntry::Host(host) = &cell.e else {
            unreachable!("Opaque<T> is always a Host entry");
        };
        (&*host.payload, &cell.borrows)
    }

    /// The exclusive variant: reaches the payload mutably through the
    /// entry pointer.
    ///
    /// # Safety
    ///
    /// The caller must hold the guard `with_mut` enforces — no other
    /// borrow of the entry may be live, and rut-side ops never touch host
    /// payloads — the same argument the previous raw-payload design
    /// made; the view's own handle pins the rc for the borrow's scope.
    // The `&mut` alias is the point of this method: it is created through
    // the entry raw pointer and only valid under the guard documented
    // below, which the lint can't see — hence the allow.
    #[allow(clippy::mut_from_ref)]
    unsafe fn boxed_mut(&self) -> (&mut dyn Any, &Cell<u32>) {
        let cell = unsafe { &mut *self.handle.entry_ptr() };
        let OpaqueEntry::Host(host) = &mut cell.e else {
            unreachable!("Opaque<T> is always a Host entry");
        };
        (&mut *host.payload, &cell.borrows)
    }
}

impl<T: 'static> Clone for Opaque<T> {
    fn clone(&self) -> Self {
        Opaque {
            handle: self.handle.clone(),
            _marker: PhantomData,
        }
    }
}

impl<T: HostPayload> Opaque<T> {
    /// News a box whose payload opted into the release hook: `finalize`
    /// runs at entry death — rc-0 inside the release walk — before the
    /// payload's own `Drop`. One per map/logger, never
    /// per-op.
    pub fn alloc_hosted(vm: &mut Vm, val: T) -> Result<Opaque<T>, Trap> {
        fn finalize_thunk<P: HostPayload>(p: &mut dyn Any, heap: &Heap) {
            p.downcast_mut::<P>()
                .expect("finalize thunk runs on its own payload")
                .finalize(heap);
        }
        let slot = vm
            .heap()
            .alloc_host_box(val, Some(finalize_thunk::<T> as fn(&mut dyn Any, &Heap)))?;
        let handle = vm.heap().opaque_handle_take(unsafe { slot.r });
        Ok(Opaque {
            handle,
            _marker: PhantomData,
        })
    }
}

/// A host `opaque` in transit (L4c — the worker-born answer): a Rust
/// payload the HOST holds before any box exists. It crosses as
/// `opaque` and is boxed on the VM thread when the answer is taken —
/// the async twin of [`Opaque::alloc_hosted`], for a value born off
/// the VM thread (a worker's `Completer::complete`). `Send` when `T`
/// is: the payload moves to the VM thread only at the take, so no
/// arena pointer ever leaves it.
pub struct Hosted<T: HostPayload + 'static>(T);

impl<T: HostPayload + 'static> Hosted<T> {
    /// Wrap a payload born off the VM thread — the completer's answer.
    pub fn new(val: T) -> Hosted<T> {
        Hosted(val)
    }

    /// Take the payload back unwrapped (a lane that answers by hand).
    pub fn into_inner(self) -> T {
        self.0
    }
}

impl<T: HostPayload + 'static> sealed::Sealed for Hosted<T> {}
impl<T: HostPayload + 'static> Answer for Hosted<T> {
    const SHAPE: Shape = Shape::elem(TY_OPAQUE);
    fn into_slot(self, vm: &mut Vm, declared: TypeId) -> Result<Slot, Trap> {
        // THE TAKE: the box mints ON the VM thread (the mint law) —
        // the worker held only the payload, the arena pointer never
        // crossed. The finalize hook rides along (`alloc_hosted`).
        Opaque::alloc_hosted(vm, self.0)?
            .handle()
            .clone()
            .into_slot(vm, declared)
    }
}
