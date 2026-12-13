//! The drive tests' machine: one `probe: () -> i64` host async row, its
//! minted `#hframe@probe` frame, and the mini sleep fixture's timer lane —
//! the compiler's `ensure_host_async` mint spelled by hand, so a REAL
//! parked host future exists without a compiled program.
use crate::engine::Vm;
use crate::heap::{OpaqueRef, Slot, Trap, TrapKind};
use crate::host::completer::Completer;
use crate::host::convert::value_in;
use crate::host::registry::HostRegistry;
use crate::testing::boot;
use crate::Value;
use rut_ir::async_frame as af;
use rut_ir::ops::{Op, NOREG};
use rut_ir::program::{FuncCode, IfaceDesc, IfaceMethod, Program};
use rut_ir::types::{
    FieldInfo, FieldVis, PrimTy, Repr, RutType, TyKind, TypeId, TY_BOOL, TY_I32, TY_I64, TY_NIL,
    TY_OPAQUE,
};
use std::sync::mpsc;

pub(super) struct HostMachine {
    pub(super) vm: Vm,
    pub(super) cell: Completer<i64>,
    pub(super) frame: Slot,
    /// the mini sleep fixture's type ids (the timer lane)
    ckpt_ty: TypeId,
    sleep_ty: TypeId,
}

impl HostMachine {
    /// Mint the machine and ONE cold host frame: the state
    /// cell armed (the `__start` row's answer in the state
    /// field), nothing launched yet.
    pub(super) fn new() -> HostMachine {
        // ---- the program: the compiler's `ensure_host_async`
        // mint (rut-compiler), spelled by hand. The `#hframe@probe`
        // record, the `Future<i64>` iface slot, the RunContext
        // cx, the four sugar rows, and the sealing wrapper —
        // the same ops the compiler emits (the cancel probe,
        // the resumption probe, the take marshal). ----
        let mut interner = rut_ir::Interner::default();
        let s_future = interner.intern("Future<i64>");
        let s_yield = interner.intern("yield");
        let s_cx = interner.intern(af::RUN_CONTEXT_TYPE);
        let s_frame_field = interner.intern("frame");
        let s_state = interner.intern("state");
        let s_cancelled = interner.intern("cancelled");
        let s_awaiter = interner.intern("awaiter");
        let s_pending = interner.intern("pending");
        let s_answer = interner.intern("answer");
        let s_ms = interner.intern("ms");
        let s_frame = interner.intern(&format!("{}probe", af::HOST_FRAME_PREFIX));
        let s_sleep = interner.intern("#frame@mini");
        let s_ckpt = interner.intern("#ckpt@mini");
        let row = |interner: &mut rut_ir::Interner, suffix: &str| {
            interner.intern(&format!("probe{suffix}"))
        };
        let s_start = row(&mut interner, "__start");
        let s_yield_row = row(&mut interner, "__yield");
        let s_take = row(&mut interner, "__take");
        let s_cancel = row(&mut interner, "__cancel");
        let s_wrap = interner.intern("probe__yield.wrap");
        let s_mini_yield = interner.intern("mini__yield");
        let s_mini_wrap = interner.intern("mini__yield.wrap");

        // the own block is scope 1 (the id law: a hand-built unit
        // interns into ITS block, never into the boot block)
        let mut types = rut_ir::types::TypeTable::new_module(1);
        let cx_ty = types.intern(RutType {
            name: s_cx,
            kind: TyKind::Struct {
                fields: vec![FieldInfo {
                    name: s_frame_field,
                    ty: TY_OPAQUE,
                    vis: FieldVis::Pub,
                    is_const: false,
                }],
            },
        });
        // the HOST frame: `host: true` — the poll lane reads the kind,
        // not the name
        let frame_ty = types.intern(RutType {
            name: s_frame,
            kind: TyKind::AsyncFrame {
                host: true,
                fields: vec![
                    FieldInfo {
                        name: s_state,
                        ty: TY_OPAQUE,
                        vis: FieldVis::Pub,
                        is_const: false,
                    },
                    FieldInfo {
                        name: s_cancelled,
                        ty: TY_BOOL,
                        vis: FieldVis::Pub,
                        is_const: false,
                    },
                    FieldInfo {
                        name: s_awaiter,
                        ty: TY_OPAQUE,
                        vis: FieldVis::Pub,
                        is_const: false,
                    },
                    FieldInfo {
                        name: s_pending,
                        ty: TY_OPAQUE,
                        vis: FieldVis::Pub,
                        is_const: false,
                    },
                    FieldInfo {
                        name: s_answer,
                        ty: TY_I64,
                        vis: FieldVis::Pub,
                        is_const: false,
                    },
                ],
            },
        });
        let ckpt_ty = types.intern(RutType {
            name: s_ckpt,
            kind: TyKind::Enum {
                members: vec![(s_state, 0), (s_pending, 1)],
            },
        });
        let sleep_ty = types.intern(RutType {
            name: s_sleep,
            kind: TyKind::AsyncFrame {
                host: false,
                fields: vec![
                    FieldInfo {
                        name: s_state,
                        ty: ckpt_ty,
                        vis: FieldVis::Pub,
                        is_const: false,
                    },
                    FieldInfo {
                        name: s_cancelled,
                        ty: TY_BOOL,
                        vis: FieldVis::Pub,
                        is_const: false,
                    },
                    FieldInfo {
                        name: s_awaiter,
                        ty: TY_OPAQUE,
                        vis: FieldVis::Pub,
                        is_const: false,
                    },
                    FieldInfo {
                        name: s_pending,
                        ty: TY_OPAQUE,
                        vis: FieldVis::Pub,
                        is_const: false,
                    },
                    FieldInfo {
                        name: s_answer,
                        ty: TY_NIL,
                        vis: FieldVis::Pub,
                        is_const: false,
                    },
                    FieldInfo {
                        name: s_ms,
                        ty: TY_I64,
                        vis: FieldVis::Pub,
                        is_const: false,
                    },
                ],
            },
        });
        let n_types = types.blocks.len();

        // the funcs: the four sugar rows (bodyless host thunks
        // — the boot join resolves `host_id` against the
        // registry), the sealing wrapper (compiled ops), and
        // the mini sleep's engine-backed pair (the
        // `__sleep_yield` precedent: a compiled wrapper seals
        // the raw pair into boxes and calls the bodyless
        // thunk). Fid order here IS the wiring below;
        // `__start` dispatches by name through `call_host_row`.
        const YIELD_FID: u32 = 1;
        const TAKE_FID: u32 = 2;
        const CANCEL_FID: u32 = 3;
        const WRAP_FID: u32 = 4;
        const MINI_YIELD_FID: u32 = 5;
        const MINI_WRAP_FID: u32 = 6;
        let thunk = |name, params: Vec<TypeId>, ret: TypeId| -> FuncCode {
            FuncCode {
                name,
                regs: params.clone(),
                params,
                ret,
                n_captures: 0,
                argv: vec![],
                labels: vec![],
                code: vec![],
                spans: vec![],
                pos: vec![],
                host_id: Some(name),
            }
        };
        let funcs = vec![
            thunk(s_start, vec![], TY_OPAQUE),
            thunk(s_yield_row, vec![TY_OPAQUE, TY_OPAQUE], TY_I32),
            thunk(s_take, vec![TY_OPAQUE], TY_I64),
            thunk(s_cancel, vec![TY_OPAQUE], TY_NIL),
            // the sealing wrapper: r0 frame, r1 cx, r2 state,
            // r3 sealed cx, r4 probe, r5 null, r6 answer, r7
            // cancelled flag
            FuncCode {
                name: s_wrap,
                regs: vec![
                    frame_ty, cx_ty, TY_OPAQUE, TY_OPAQUE, TY_I32, TY_OPAQUE, TY_I64, TY_BOOL,
                ],
                params: vec![frame_ty, cx_ty],
                ret: TY_NIL,
                n_captures: 0,
                // the argv pool: [state] for the cancel row ·
                // [state, sealed cx] for the yield probe ·
                // [state] for the take marshal
                argv: vec![2, 3, 2],
                labels: vec![],
                code: vec![
                    // a re-drive of a retired frame answers here
                    Op::GetF {
                        dst: 2,
                        obj: 0,
                        field: af::STATE_FIELD,
                        repr: Repr::Ref,
                    },
                    Op::Br {
                        cond: 2,
                        then_t: 3,
                        else_t: 2,
                    },
                    Op::Ret { val: None },
                    // the cancel probe (the cx `cancelled()` data path)
                    Op::GetF {
                        dst: 7,
                        obj: 0,
                        field: af::CANCELLED_FIELD,
                        repr: Repr::Prim(PrimTy::Bool),
                    },
                    Op::Br {
                        cond: 7,
                        then_t: 5,
                        else_t: 9,
                    },
                    // the cancel arm: the abort row, then retire
                    Op::Call {
                        func: CANCEL_FID,
                        argv_off: 2,
                        argc: 1,
                        dst: NOREG,
                    },
                    Op::ConstRaw { dst: 5, bits: 0 },
                    Op::SetF {
                        obj: 0,
                        field: af::STATE_FIELD,
                        val: 5,
                        repr: Repr::Ref,
                    },
                    Op::Ret { val: None },
                    // the resumption probe: seal the cx, call `__yield`
                    Op::Box {
                        dst: 3,
                        val: 1,
                        ty: cx_ty,
                    },
                    Op::Call {
                        func: YIELD_FID,
                        argv_off: 0,
                        argc: 2,
                        dst: 4,
                    },
                    Op::Br {
                        cond: 4,
                        then_t: 12,
                        else_t: 16,
                    },
                    // settle (ready/failed): marshal the answer
                    // FIRST, then retire — a failed completer
                    // traps HERE, through `__take` (the state
                    // stays armed behind the propagated trap)
                    Op::Call {
                        func: TAKE_FID,
                        argv_off: 2,
                        argc: 1,
                        dst: 6,
                    },
                    Op::SetF {
                        obj: 0,
                        field: af::HOST_ANSWER_FIELD,
                        val: 6,
                        repr: Repr::Prim(PrimTy::I64),
                    },
                    Op::ConstRaw { dst: 5, bits: 0 },
                    Op::SetF {
                        obj: 0,
                        field: af::STATE_FIELD,
                        val: 5,
                        repr: Repr::Ref,
                    },
                    Op::Ret { val: None },
                ],
                spans: vec![],
                pos: vec![],
                host_id: None,
            },
            thunk(
                s_mini_yield,
                vec![TY_OPAQUE, TY_OPAQUE], // the row: sealed boxes
                TY_NIL,
            ),
            // the mini sleep's sealing wrapper (the
            // `__sleep_yield.wrap` shape): the driving loop's
            // raw (frame, cx) pair seals into boxes and the
            // host thunk crosses them
            FuncCode {
                name: s_mini_wrap,
                regs: vec![sleep_ty, cx_ty, TY_OPAQUE, TY_OPAQUE],
                params: vec![sleep_ty, cx_ty],
                ret: TY_NIL,
                n_captures: 0,
                argv: vec![2, 3],
                labels: vec![],
                code: vec![
                    Op::Box {
                        dst: 2,
                        val: 0,
                        ty: sleep_ty,
                    },
                    Op::Box {
                        dst: 3,
                        val: 1,
                        ty: cx_ty,
                    },
                    Op::Call {
                        func: MINI_YIELD_FID,
                        argv_off: 0,
                        argc: 2,
                        dst: NOREG,
                    },
                    // well-formedness: the fn ends in Ret
                    Op::Ret { val: None },
                ],
                spans: vec![],
                pos: vec![],
                host_id: None,
            },
        ];

        let prog = Program {
            name: "idle_fixture".into(),
            scope: 0,
            interner,
            exports: Default::default(),
            types,
            ifaces: vec![IfaceDesc {
                name: s_future,
                methods: vec![IfaceMethod {
                    name: s_yield,
                    params: vec![frame_ty, cx_ty],
                    ret: TY_NIL,
                    is_async: false,
                }],
            }],
            iface_slots: vec![(0, 0)],
            type_impls: Vec::new(),
            // the vtables, per scope (the id law): scope 1's rows spell
            // the `Future::yield` slot for the two frames' types; scope 0
            // (the boot block) carries none
            vtables: {
                let mut v: Vec<Vec<Vec<Option<u32>>>> = vec![Vec::new(); n_types];
                let rows = &mut v[1];
                for (ty, fid) in [(frame_ty, WRAP_FID), (sleep_ty, MINI_WRAP_FID)] {
                    let l = ty.local_id() as usize;
                    if rows.len() <= l {
                        rows.resize(l + 1, Vec::new());
                    }
                    rows[l] = vec![Some(fid)];
                }
                v
            },
            disposal_impls: Vec::new(),
            consts: vec![],
            funcs,
            entry_points: vec![],
            inst_types: vec![],
            inst_fns: vec![],
            templates: vec![],
            template_stubs: vec![],
            template_first_fid: 0,
            template_end_fid: 0,
        };

        // ---- the registry: the probe row family through the
        // ONE-closure sugar, and the mini sleep's yield row ----
        let mut hosts = HostRegistry::new();
        let (tx, rx) = mpsc::channel::<Completer<i64>>();
        crate::register_async!(hosts, "probe", () -> i64, move |c: Completer<i64>| {
            // the fixture's one mint — the test takes the
            // settle handle through the channel
            let _ = tx.send(c);
        });
        crate::register!(
            hosts,
            "mini__yield",
            (OpaqueRef, OpaqueRef) -> (),
            move |vm: &mut Vm, f: OpaqueRef, _cx: OpaqueRef| {
                // the `__sleep_yield` dance, mini: the fresh arm
                // arms the timer and parks at s1; the resumed arm
                // (or a cancelled/retired frame) retires
                let frame = vm
                    .opaque_rut_value(Slot { r: f.ptr() })
                    .map(|(s, _)| s)
                    .ok_or_else(|| {
                        Trap::new(
                            TrapKind::Invalid,
                            "mini sleep: the box holds no rut value",
                        )
                    })?;
                let cancelled = vm
                    .record_field(frame, af::CANCELLED_FIELD as usize)
                    .map(|s| s.as_bool())
                    .unwrap_or(false);
                let state = vm
                    .record_field(frame, af::STATE_FIELD as usize)
                    .unwrap_or(Slot::null());
                let fresh = !unsafe { state.r.is_null() }
                    && vm
                        .enum_member_slot(ckpt_ty, 0)
                        .ok()
                        .map(|s0| Slot::same_ref(state, s0))
                        .unwrap_or(false);
                if fresh && !cancelled {
                    let ms = vm
                        .record_field(frame, af::LOCALS_BASE as usize)
                        .map(|s| unsafe { s.i } as u64)
                        .unwrap_or(0);
                    let s1 = vm.enum_member_slot(ckpt_ty, 1)?;
                    vm.arm_timer(vm.now_ms() + ms, frame);
                    vm.set_record_field(frame, af::STATE_FIELD as usize, s1);
                } else {
                    vm.set_record_field(frame, af::STATE_FIELD as usize, Slot::null());
                }
                Ok(())
            }
        );

        let mut vm = boot(prog, hosts);

        // ---- the frame mint (the call site's shape): `__start`
        // answers the state cell; the cold frame arms it ----
        let out = vm
            .call_host_row("probe__start", &[])
            .expect("the start row");
        let Value::Opaque(_) = &out else {
            panic!("__start answers an opaque, got {out:?}");
        };
        let cell = rx.try_recv().expect("the fixture's completer");
        let state = value_in(&mut vm, &out, TY_OPAQUE).expect("the state cell in");
        let nfields = match vm.prog.types.kind(frame_ty) {
            TyKind::AsyncFrame { fields, .. } => fields.len(),
            _ => unreachable!("the host frame type is a frame record"),
        };
        let frame = vm
            .alloc_zeroed_record(frame_ty, nfields)
            .expect("the frame record");
        vm.set_record_field(frame, af::STATE_FIELD as usize, state);
        vm.release(state); // the register's ref — the field owns the cell
        drop(out); // the handle's ref — only the field's remains
        HostMachine {
            vm,
            cell,
            frame,
            ckpt_ty,
            sleep_ty,
        }
    }

    /// Launch the frame — the machine's only work. It parks on
    /// the protocol's first poll.
    pub(super) fn launched() -> HostMachine {
        let mut m = HostMachine::new();
        m.vm.launch(m.frame);
        m
    }

    /// Mint + launch one mini sleep frame (`ms`): the timer
    /// lane's fixture. Returns the frame (the test's own
    /// reference) so the retirement is readable.
    pub(super) fn launch_mini_sleep(&mut self, ms: i64) -> Slot {
        let nfields = match self.vm.prog.types.kind(self.sleep_ty) {
            TyKind::AsyncFrame { fields, .. } => fields.len(),
            _ => unreachable!("the sleep frame type is a frame record"),
        };
        let frame = self
            .vm
            .alloc_zeroed_record(self.sleep_ty, nfields)
            .expect("the sleep frame");
        let s0 = self.vm.enum_member_slot(self.ckpt_ty, 0).expect("s0");
        self.vm
            .set_record_field(frame, af::STATE_FIELD as usize, s0);
        self.vm
            .set_record_field(frame, af::LOCALS_BASE as usize, Slot::int(ms));
        self.vm.launch(frame);
        frame
    }
}
