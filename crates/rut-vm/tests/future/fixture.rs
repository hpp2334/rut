//! The future tests' machine: a hand-built program builder over the
//! public `Vm` builder (the shape of `drive/fixture.rs`, re-pointed at
//! `Op::MakeFuture` / `Op::Await` / `Op::CallNat`) plus a shared log
//! row — the tests' one observation channel.

use rut_ir::ops::{Op, Reg};
use rut_ir::program::{ConstVal, Func, FuncCode, HostBindingId, HostFuncCode, Program};
use rut_ir::sym::Interner;
use rut_ir::types::{RutType, TyKind, TypeId, TypeTable, TY_I64, TY_NIL, TY_U32};
use rut_ir::Name;
use rut_vm::interp::{HostRegistry, Limits, Vm};
use std::cell::RefCell;
use std::rc::Rc;

/// The fixture's deterministic binding id for a row name.
pub(crate) fn bid(name: &str) -> HostBindingId {
    let mut h = 2166136261u32;
    for b in name.bytes() {
        h ^= b as u32;
        h = h.wrapping_mul(16777619);
    }
    HostBindingId::from_bits(h)
}

/// A hand-built program under construction: boot rows first, the
/// fixture's rows appending (the id is final at its mint).
pub(super) struct Prog {
    types: TypeTable,
    funcs: Vec<Func>,
    offers: Vec<(Box<str>, u32)>,
    consts: Vec<ConstVal>,
    disposal: Vec<Option<u32>>,
    interner: Interner,
}

impl Prog {
    pub(super) fn new() -> Prog {
        Prog {
            types: TypeTable::boot(),
            funcs: Vec::new(),
            offers: Vec::new(),
            consts: Vec::new(),
            disposal: Vec::new(),
            interner: Interner::default(),
        }
    }

    fn name(&mut self, s: &str) -> Name {
        Name::new(self.interner.intern(s), s)
    }

    /// A well-known `Name` for a fixture field.
    pub(super) fn name_of(&mut self, s: &str) -> Name {
        self.name(s)
    }

    /// Rename a type row (the drain looks `DisposalContext` up by its
    /// well-known symbol).
    pub(super) fn set_row_name(
        &mut self,
        ty: rut_ir::types::TypeId,
        text: &str,
        id: rut_ir::sym::IdentId,
    ) {
        self.types.row_mut(ty).name = Name::new(id, text);
    }

    /// Intern a fixture type row (boot rows first, rows append).
    pub(super) fn ty(&mut self, text: &str, kind: TyKind) -> TypeId {
        let name = self.name(text);
        let id = self.types.intern(RutType { name, kind });
        self.disposal.push(None);
        id
    }

    /// `Future<elem>` — the engine's own kind, composed like `map`.
    pub(super) fn fut_ty(&mut self, elem: TypeId) -> TypeId {
        let text = format!(
            "Future<{}>",
            match elem {
                x if x == TY_I64 => "i64",
                x if x == TY_NIL => "nil",
                x if x == TY_U32 => "u32",
                _ => "?",
            }
        );
        self.ty(&text, TyKind::Future { elem })
    }

    /// A host row — the boot join resolves `binding` against the registry.
    pub(super) fn host_row(&mut self, host: &str, params: Vec<TypeId>, ret: TypeId) -> u32 {
        let fid = self.funcs.len() as u32;
        self.funcs.push(Func::Host(HostFuncCode {
            binding: bid(host),
            label: host.into(),
            params,
            ret,
        }));
        fid
    }

    /// A compiled body: `fid`, with the register file, the argv pool,
    /// and the op list spelled by the test.
    pub(super) fn body(
        &mut self,
        name: &str,
        params: Vec<TypeId>,
        regs: Vec<TypeId>,
        ret: TypeId,
        code: Vec<Op>,
        argv: Vec<Reg>,
    ) -> u32 {
        let fid = self.funcs.len() as u32;
        self.funcs.push(Func::Rut(FuncCode {
            name: name.into(),
            regs,
            params,
            ret,
            n_captures: 0,
            argv,
            labels: vec![],
            code,
            spans: vec![],
            pos: vec![],
        }));
        fid
    }

    pub(super) fn offer(&mut self, name: &str, fid: u32) {
        self.offers.push((name.into(), fid));
    }

    pub(super) fn str_const(&mut self, s: &str) -> u32 {
        self.consts.push(ConstVal::Str(s.into()));
        (self.consts.len() - 1) as u32
    }

    /// Install `ty`'s `[disposal]` body (the release path reads the
    /// flat table at rc-0).
    pub(super) fn disposal_of(&mut self, ty: TypeId, fid: u32) {
        let i = ty.as_bits() as usize - rut_ir::types::BOOT_LEN as usize;
        self.disposal[i] = Some(fid);
    }

    /// Finish and boot over the given registry.
    pub(super) fn boot(self, hosts: HostRegistry) -> Vm {
        self.boot_limited(hosts, None, None)
    }

    /// Finish and boot with the given limits.
    pub(super) fn boot_limited(
        self,
        hosts: HostRegistry,
        fuel: Option<u64>,
        heap_limit_bytes: Option<u64>,
    ) -> Vm {
        let Prog {
            types,
            funcs,
            offers,
            consts,
            disposal,
            ..
        } = self;
        // the flat disposal table covers the WHOLE type table (boot
        // rows first, rows append — `disposal` holds fixture rows only)
        let mut disposal_impls = vec![None; types.rows.len()];
        for (i, d) in disposal.into_iter().enumerate() {
            disposal_impls[rut_ir::types::BOOT_LEN as usize + i] = d;
        }
        let mut prog = Program {
            types,
            consts,
            funcs,
            offers,
            disposal_impls,
            ..Program::default()
        };
        prog.finish();
        Vm::builder()
            .program(Rc::new(prog))
            .hosts(hosts)
            .limits(Limits {
                fuel,
                heap_limit_bytes,
            })
            .build()
            .expect("test fixture boots")
    }
}

/// The shared log: `futlog(x)` appends — the tests' observation channel.
pub(super) fn log_hosts() -> (HostRegistry, Rc<RefCell<Vec<i64>>>) {
    let mut hosts = HostRegistry::new();
    let log: Rc<RefCell<Vec<i64>>> = Rc::default();
    let sink = log.clone();
    hosts.register::<_, (i64,), (), _>(
        bid("futlog"),
        move |_vm: &mut rut_vm::interp::Vm, x: i64| {
            sink.borrow_mut().push(x);
        },
    );
    (hosts, log)
}

/// The `futlog` row's fid on a fresh [`Prog`] (always fid 0).
pub(super) fn log_row(p: &mut Prog) -> u32 {
    p.host_row("futlog", vec![TY_I64], TY_NIL)
}

/// A compile helper: log constant `v` from register `dst`.
pub(super) fn log_const(dst: Reg, v: i64, log_fid: u32, argv_off: u32) -> Vec<Op> {
    vec![
        Op::ConstRaw {
            dst,
            bits: v as u64,
        },
        Op::Call {
            func: log_fid,
            argv_off,
            argc: 1,
            dst: rut_ir::ops::NOREG,
        },
    ]
}
