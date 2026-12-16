//! The test facade — the ONE sanctioned test-adjacent src file: fixtures,
//! re-exports over the crate's `pub(crate)` doors, and free wrappers for
//! the integration suites in `tests/`. Compiled only under the
//! `test-internal` feature (the self dev-dependency enables it for this
//! crate's own test targets), so a normal build never compiles the module
//! and no public path to a wrapped door exists. No `#[test]` fns live
//! here — every pin lives in `tests/`.

use std::rc::Rc;
use std::time::Duration;

use rut_ir::ops::{Op, Reg};
use rut_ir::program::Program;
use rut_ir::types::TypeId;

use crate::heap::{Heap, KeyKind, KeyRef, KeyVal, MapTable, Slot, Trap, TrapKind};
use crate::interp::{HostRegistry, Vm};
use crate::Value;

// ---- door kind (a): flip + re-export ----

pub use crate::engine::frame::Frame;
pub use crate::engine::RootRet;
pub use crate::heap::cell::{cell, cell_of};
pub use crate::host::builtin::{weak_new_row, weak_upgrade_row};
pub use crate::host::convert::{slot_to_value, value_in};
pub use crate::host::handler::HostParam;
pub use crate::image::verify::verify;
pub use crate::image::{Image, ImageError};

// ---- door kind (b): facade wrappers ----

/// The machine's heap, borrowed mutably.
pub fn vm_heap(vm: &mut Vm) -> &mut Heap {
    &mut vm.heap
}

/// A str slice: `from..to` byte offsets into `parent`'s own window.
pub fn str_slice(heap: &Heap, parent: Slot, from: u32, to: u32) -> Result<Slot, Trap> {
    heap.alloc_str_slice(parent, from, to)
}

/// An array slice: `from..to` element offsets into `parent`'s own window.
pub fn arr_slice(heap: &Heap, parent: Slot, from: u32, to: u32) -> Result<Slot, Trap> {
    heap.alloc_arr_slice(parent, from, to)
}

/// Set (`Some`) or clear (`None`) the machine's heap budget.
pub fn vm_heap_limit(vm: &mut Vm, bytes: Option<u64>) {
    vm.heap.set_limit(bytes);
}

/// The machine's frame stack.
pub fn vm_frames(vm: &Vm) -> &[Frame] {
    &vm.frames
}

/// Enter a rut frame on the stack (an empty-arg root entry; the window
/// is sized by the function's register table).
pub fn vm_enter(vm: &mut Vm, func: u32, ret_dst: Option<Reg>) {
    vm.enter(func, &[], ret_dst);
}

/// Execute `Ret`: the root answer when no caller frame takes the value.
pub fn vm_do_ret(vm: &mut Vm, val: Slot) -> Option<RootRet> {
    vm.do_ret(val)
}

/// Read the active frame's register `r`.
pub fn vm_reg(vm: &Vm, r: Reg) -> Slot {
    vm.reg(r)
}

/// Write the active frame's register `r`.
pub fn vm_set_reg(vm: &mut Vm, r: Reg, v: Slot) {
    vm.set_reg(r, v);
}

/// The one stack's length — the window law's observable.
pub fn vm_stack_len(vm: &Vm) -> usize {
    vm.stack.len()
}

/// The one stack's base address — the relocation law's observable.
pub fn vm_stack_base(vm: &Vm) -> *const Slot {
    vm.stack.as_ptr()
}

/// Call an offered fn with prepared argument slots through the raw lane.
pub fn vm_call_slot(vm: &mut Vm, name: &str, args: &[Slot]) -> Result<RootRet, Trap> {
    vm.call_slot(name, args)
}

/// The active rut frame's register window pointer, panicking when the
/// machine is not over a rut frame (the old direct op calls required one).
fn active_rut_regs(vm: &mut Vm) -> *mut Slot {
    let base = match vm_frames(vm).last() {
        Some(Frame::Rut(f)) => f.base as usize,
        _ => panic!("ops execute only over a rut frame"),
    };
    // SAFETY: `base` is the active frame's window start inside `stack`
    // (its end is the stack top by the one-stack invariant).
    unsafe { vm.stack.as_mut_ptr().add(base) }
}

/// `MakeOpt` — box `v` into a fresh one-slot cell.
pub fn vm_op_make_opt(vm: &mut Vm, dst: Reg, src: Reg, ty: TypeId) -> Result<(), Trap> {
    let op = Op::MakeOpt { dst, src, ty };
    let regs = active_rut_regs(vm);
    unsafe { vm.t_makeopt(&op, regs, 0) }.map(|_| ())
}

/// `MapNew` — the map cell mint: `map<K, V>::new()` / `with_capacity(cap)`
/// / the literal. The type is the operand; `cap` rides register `cap`.
pub fn vm_op_map_new(vm: &mut Vm, dst: Reg, ty: TypeId, cap: Reg) -> Result<(), Trap> {
    let op = Op::MapNew { dst, ty, cap };
    let regs = active_rut_regs(vm);
    unsafe { vm.t_mapnew(&op, regs, 0) }.map(|_| ())
}

/// `put(k)` / `put(k, v)`.
pub fn nat_table_put(
    vm: &mut Vm,
    recv: Option<Reg>,
    args: &[Reg],
    dst: Option<Reg>,
) -> Result<(), Trap> {
    vm.nat_table_put(recv, args, dst)
}

/// `get(k)`.
pub fn nat_table_get(
    vm: &mut Vm,
    recv: Option<Reg>,
    args: &[Reg],
    dst: Option<Reg>,
) -> Result<(), Trap> {
    vm.nat_table_get(recv, args, dst)
}

/// `has(k)`.
pub fn nat_table_has(
    vm: &mut Vm,
    recv: Option<Reg>,
    args: &[Reg],
    dst: Option<Reg>,
) -> Result<(), Trap> {
    vm.nat_table_has(recv, args, dst)
}

/// `remove(k)`.
pub fn nat_table_remove(
    vm: &mut Vm,
    recv: Option<Reg>,
    args: &[Reg],
    dst: Option<Reg>,
) -> Result<(), Trap> {
    vm.nat_table_remove(recv, args, dst)
}

/// `MapEntries` — the `for..of` pair snapshot: `ty` is the `(K, V)`
/// pair record, the map the `map` register.
pub fn vm_op_map_entries(vm: &mut Vm, dst: Reg, map: Reg, ty: TypeId) -> Result<(), Trap> {
    let op = Op::MapEntries { dst, map, ty };
    let regs = active_rut_regs(vm);
    unsafe { vm.t_mapentries(&op, regs, 0) }.map(|_| ())
}

/// The borrowed probe for a key register.
pub fn key_ref(key_ty: TypeId, slot: Slot) -> KeyRef<'static> {
    crate::engine::native::map::key_ref(key_ty, slot)
}

/// `MapTable::new`.
pub fn map_new(kind: KeyKind, cap: i32) -> MapTable {
    MapTable::new(kind, cap)
}

/// `MapTable::put`.
pub fn map_put(
    table: &mut MapTable,
    heap: &Heap,
    key: KeyRef<'_>,
    val: Option<Slot>,
) -> Result<bool, Trap> {
    table.put(heap, key, val)
}

/// `MapTable::get`.
pub fn map_get(table: &MapTable, key: KeyRef<'_>) -> Result<Option<Slot>, Trap> {
    table.get(key)
}

/// `MapTable::has`.
pub fn map_has(table: &MapTable, key: KeyRef<'_>) -> Result<bool, Trap> {
    table.has(key)
}

/// `MapTable::remove`.
pub fn map_remove(table: &mut MapTable, heap: &Heap, key: KeyRef<'_>) -> Result<bool, Trap> {
    table.remove(heap, key)
}

/// `MapTable::len`.
pub fn map_len(table: &MapTable) -> i32 {
    table.len()
}

/// `MapTable::iter_snapshot`.
pub fn map_iter_snapshot(table: &MapTable) -> Vec<(KeyVal, Option<Slot>)> {
    table.iter_snapshot()
}

/// `KeyRef::eq_val`.
pub fn key_ref_eq_val(key: &KeyRef<'_>, stored: &KeyVal) -> bool {
    key.eq_val(stored)
}

/// `KeyKind::of_ty`.
pub fn key_kind_of_ty(ty: TypeId) -> KeyKind {
    KeyKind::of_ty(ty)
}

/// Direct dispatch of a host row on prepared argument slots.
pub fn vm_call_host_entry(vm: &mut Vm, func: u32, args: &[Slot]) -> Result<(Slot, bool), Trap> {
    vm.call_host_entry(func, args)
}

/// Park until a host future settles (or `d` fires).
pub fn vm_wait_hosts(vm: &mut Vm, d: Option<Duration>) -> bool {
    vm.wait_hosts(d)
}

/// Live opaque-store entries — THE one leak-probe spelling.
pub fn opaque_live_of(vm: &Vm) -> usize {
    vm.heap.opaque_live()
}

// ---- fixtures ----

/// A bare machine: the boot type table, no funcs, no consts, no host
/// rows.
pub fn bare_vm() -> Vm {
    let prog = Program {
        types: rut_ir::types::TypeTable::boot(),
        ..Program::default()
    };
    boot(prog, HostRegistry::new())
}

/// Boot `prog` with `hosts` through [`Vm::builder`].
pub fn boot(prog: Program, hosts: HostRegistry) -> Vm {
    Vm::builder()
        .program(Rc::new(prog))
        .hosts(hosts)
        .build()
        .expect("test fixture boots")
}

/// Direct dispatch of a REGISTERED host row by its registration
/// name (`Vm::call_slot` is the entry-point twin; the compiler-minted
/// row thunks — the host future lane's `__start`/`__yield`/`__take`/
/// `__cancel` — are bodyless and carry no entry-table row). The args
/// convert through the row's declared params (`value_in`), the body
/// runs on the VM thread, and the answer decodes positionally
/// (`slot_to_value`). A test/tooling read, like `first_ready`.
pub fn call_row(vm: &mut Vm, row: &str, args: &[Value]) -> Result<Value, Trap> {
    let func = vm
        .prog
        .funcs
        .iter()
        .position(|f| {
            if f.host.is_none() {
                return false;
            }
            // minted thunks carry the registration name as their
            // FuncCode name; decl rows carry it as the host key (the
            // FuncCode name stays the bare decl name)
            f.name.as_ref() == row || f.host.as_ref().is_some_and(|h| h.as_ref() == row)
        })
        .ok_or_else(|| Trap::new(TrapKind::Invalid, format!("no host row `{row}`")))?
        as u32;
    let (params, ret) = {
        let f = &vm.prog.funcs[func as usize];
        (f.params.clone(), f.ret)
    };
    if args.len() != params.len() {
        return Err(Trap::new(
            TrapKind::Invalid,
            format!(
                "`{row}` takes {} params, {} given",
                params.len(),
                args.len()
            ),
        ));
    }
    let mut snapshot: Vec<Slot> = Vec::with_capacity(args.len());
    for (i, a) in args.iter().enumerate() {
        snapshot.push(
            value_in(vm, a, params[i])
                .map_err(|m| Trap::new(TrapKind::Invalid, format!("`{row}` argument {i}: {m}")))?,
        );
    }
    let (out, ret_is_ref) = vm.call_host_entry(func, &snapshot)?;
    // the answer decodes positionally; the out slot's reference is
    // ours (the crossing-ownership law) — released after the decode
    let v = slot_to_value(out, ret, &vm.prog, &vm.heap);
    if ret_is_ref {
        vm.heap.release(out);
    }
    Ok(v)
}
