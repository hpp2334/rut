//! The host pkg builders' contract tests: structured locator binding, the
//! one-installer law, the declared/bound checks, the one-row async
//! contract, and the worker-born answer (`Hosted<T>`) marshaled on the VM
//! thread at the poll.

use rut_ir::program::{Func, FuncCode, HostBindingId, HostFuncCode, Program};
use rut_ir::types::{Shape, TypeId, TypeTable, TY_I64, TY_OPAQUE, TY_STR};
use rut_vm::interp::{Answer, BoundHostPkg, HostRegistry, Vm, Wait};
use rut_vm::{HostPayload, HostPkg, HostPkgContext, Hosted, Opaque};
use std::cell::RefCell;
use std::rc::Rc;

fn bid(name: &str) -> HostBindingId {
    let mut h = 2166136261u32;
    for b in name.bytes() {
        h ^= b as u32;
        h = h.wrapping_mul(16777619);
    }
    HostBindingId::from_bits(h)
}

fn loc_id(module: &str, leaf: &str) -> HostBindingId {
    bid(&format!("{module}:{leaf}"))
}

/// Bind a builder through a test resolver (declared locators bind, undeclared
/// rows go inert) and carry the context's declared ids as expected.
fn bind(pkg: HostPkg, ctx: &HostPkgContext) -> BoundHostPkg {
    let mut b = pkg.bind(|_, module, leaf| {
        let id = loc_id(module, leaf);
        ctx.is_declared(id).then_some(id)
    });
    b.expect_all(ctx.flatten().keys().copied());
    b
}

/// The declared shape of a pkg world: one package with two rows (every row
/// the pkg declares MUST be bound by its installer).
fn two_pkg_ctx() -> HostPkgContext {
    let mut ctx = HostPkgContext::default();
    ctx.declare(
        loc_id("index.rut", "abs"),
        vec![Shape::elem(TY_I64)],
        Shape::elem(TY_I64),
    );
    ctx.declare(
        loc_id("index.rut", "neg"),
        vec![Shape::elem(TY_I64)],
        Shape::elem(TY_I64),
    );
    ctx
}

fn mathy_pkg() -> HostPkg {
    let mut pkg = HostPkg::new("mathy");
    pkg.register::<_, (i64,), i64, _>(("index.rut", "abs"), |_vm: &mut Vm, x: i64| x.abs());
    pkg.register::<_, (i64,), i64, _>(("index.rut", "neg"), |_vm: &mut Vm, x: i64| -x);
    pkg.build()
}

#[test]
fn rows_register_under_the_pkg_scope_alone() {
    let ctx = two_pkg_ctx();
    let mut hosts = HostRegistry::new();
    hosts.install_host_pkg(&ctx, bind(mathy_pkg(), &ctx));
    hosts.verify_against(&ctx.flatten());
}

#[test]
#[should_panic(expected = "registers `abs` twice — one row per name")]
fn a_duplicate_row_in_one_pkg_panics() {
    let mut pkg = HostPkg::new("mathy");
    pkg.register::<_, (i64,), i64, _>(("index.rut", "abs"), |_vm: &mut Vm, x: i64| x);
    pkg.register::<_, (i64,), i64, _>(("index.rut", "abs"), |_vm: &mut Vm, x: i64| x + 1);
}

#[test]
#[should_panic(expected = "host pkg `mathy` is already installed — one installer per pkg")]
fn a_second_install_of_a_scope_panics() {
    let ctx = two_pkg_ctx();
    let mut hosts = HostRegistry::new();
    hosts.install_host_pkg(&ctx, bind(mathy_pkg(), &ctx));
    hosts.install_host_pkg(&ctx, bind(mathy_pkg(), &ctx));
}

#[test]
#[should_panic(expected = "declared by the mounted pkg but never bound — installer `mathy`")]
fn declared_but_unbound_panics_scoped() {
    let ctx = two_pkg_ctx();
    let mut pkg = HostPkg::new("mathy");
    pkg.register::<_, (i64,), i64, _>(("index.rut", "abs"), |_vm: &mut Vm, x: i64| x.abs());
    let mut hosts = HostRegistry::new();
    hosts.install_host_pkg(&ctx, bind(pkg.build(), &ctx));
}

#[test]
#[should_panic(expected = "signature drift")]
fn drift_panics_scoped() {
    let mut ctx = HostPkgContext::default();
    ctx.declare(
        loc_id("index.rut", "abs"),
        vec![Shape::elem(TY_STR)],
        Shape::elem(TY_I64),
    ); // the decl lies
    ctx.declare(
        loc_id("index.rut", "neg"),
        vec![Shape::elem(TY_I64)],
        Shape::elem(TY_I64),
    );
    let mut hosts = HostRegistry::new();
    hosts.install_host_pkg(&ctx, bind(mathy_pkg(), &ctx));
}

#[test]
#[should_panic(expected = "Future<str>")]
fn a_sync_binding_under_an_async_declaration_panics_at_construction() {
    let mut ctx = HostPkgContext::default();
    ctx.declare(
        loc_id("index.rut", "probe"),
        vec![],
        Shape::future(Shape::elem(TY_STR)),
    );
    let mut hosts = HostRegistry::new();
    hosts.register::<_, (), String, _>(loc_id("index.rut", "probe"), |_vm: &mut Vm| {
        "sync".to_string()
    });
    hosts.verify_against(&ctx.flatten());
}

#[test]
fn an_unmounted_scope_merges_inert() {
    let ctx = two_pkg_ctx();
    let mut hosts = HostRegistry::new();
    hosts.install_host_pkg(&ctx, bind(mathy_pkg(), &ctx));
    let mut hosts2 = HostRegistry::new();
    hosts2.install_host_pkg(&ctx, bind(mathy_pkg(), &ctx));
    hosts2.verify_against(&ctx.flatten());
}

#[test]
fn an_inert_extra_row_rides() {
    let mut ctx = HostPkgContext::default();
    ctx.declare(
        loc_id("index.rut", "abs"),
        vec![Shape::elem(TY_I64)],
        Shape::elem(TY_I64),
    );
    let mut pkg = HostPkg::new("mathy");
    pkg.register::<_, (i64,), i64, _>(("index.rut", "abs"), |_vm: &mut Vm, x: i64| x.abs());
    pkg.register::<_, (i64,), i64, _>(("index.rut", "undeclared_row"), |_vm: &mut Vm, x: i64| {
        x + 1
    });
    let mut hosts = HostRegistry::new();
    hosts.install_host_pkg(&ctx, bind(pkg.build(), &ctx));
}

#[test]
fn the_async_row_is_one_row_answering_future() {
    let mut ctx = HostPkgContext::default();
    ctx.declare(
        loc_id("index.rut", "probe"),
        vec![Shape::elem(TY_I64)],
        Shape::future(Shape::elem(TY_I64)),
    );
    let mut pkg = HostPkg::new("demo_host");
    rut_vm::pkg_async_fn!(pkg, ("index.rut", "probe"), (i64,) -> i64, |x: i64| async move {
        Ok::<i64, rut_vm::Trap>(x)
    });
    let mut hosts = HostRegistry::new();
    hosts.install_host_pkg(&ctx, bind(pkg.build(), &ctx));
    hosts.verify_against(&ctx.flatten());
    let flat = ctx.flatten();
    assert_eq!(
        flat.keys().copied().collect::<Vec<_>>(),
        vec![loc_id("index.rut", "probe")],
        "one row, no family suffix"
    );
}

#[test]
fn path_qualified_rows_register_under_the_pkg_scope() {
    let mut ctx = HostPkgContext::default();
    ctx.declare(
        loc_id("net/index.rut", "connect"),
        vec![Shape::elem(TY_STR)],
        Shape::elem(TY_I64),
    );
    ctx.declare(
        loc_id("net/tls/index.rut", "handshake"),
        vec![Shape::elem(TY_I64)],
        Shape::elem(TY_I64),
    );
    let mut pkg = HostPkg::new("myhost");
    pkg.register::<_, (&str,), i64, _>(("net/index.rut", "connect"), |_vm: &mut Vm, _url: &str| 1);
    rut_vm::pkg_fn!(
        pkg,
        ("net/tls/index.rut", "handshake"),
        (i64,) -> i64,
        |_vm: &mut Vm, c: i64| c
    );
    let mut hosts = HostRegistry::new();
    hosts.install_host_pkg(&ctx, bind(pkg.build(), &ctx));
    hosts.verify_against(&ctx.flatten());
    let flat = ctx.flatten();
    assert!(flat.contains_key(&loc_id("net/index.rut", "connect")));
    assert!(flat.contains_key(&loc_id("net/tls/index.rut", "handshake")));
}

#[test]
fn an_async_row_registers_path_qualified() {
    let mut ctx = HostPkgContext::default();
    ctx.declare(
        loc_id("net/index.rut", "probe"),
        vec![Shape::elem(TY_I64)],
        Shape::future(Shape::elem(TY_I64)),
    );
    let mut pkg = HostPkg::new("myhost");
    rut_vm::pkg_async_fn!(pkg, ("net/index.rut", "probe"), (i64,) -> i64, |x: i64| async move {
        Ok::<i64, rut_vm::Trap>(x)
    });
    let mut hosts = HostRegistry::new();
    hosts.install_host_pkg(&ctx, bind(pkg.build(), &ctx));
    hosts.verify_against(&ctx.flatten());
    let flat = ctx.flatten();
    let id = loc_id("net/index.rut", "probe");
    assert!(flat.contains_key(&id));
    assert!(!flat.contains_key(&bid(&format!("{id}_start"))));
}

#[test]
#[should_panic(expected = "host pkg `myhost` registers `connect` twice — one row per name")]
fn a_duplicate_path_qualified_row_panics() {
    let mut pkg = HostPkg::new("myhost");
    pkg.register::<_, (i64,), i64, _>(("net/index.rut", "connect"), |_vm: &mut Vm, x: i64| x);
    pkg.register::<_, (i64,), i64, _>(("net/index.rut", "connect"), |_vm: &mut Vm, x: i64| x + 1);
}

// ---- the worker-born answer (L4c): `Hosted<T>` ------------------

struct Note(String);

impl HostPayload for Note {}

fn future_opaque_ty() -> (TypeTable, TypeId, TypeId) {
    let mut types = TypeTable::boot();
    let fut = types.push(rut_ir::types::RutType {
        name: rut_ir::Name::new(rut_ir::sym::FUTURE, "Future<opaque>"),
        kind: rut_ir::types::TyKind::Future { elem: TY_OPAQUE },
    });
    let fut_nil = types.push(rut_ir::types::RutType {
        name: rut_ir::Name::new(rut_ir::sym::FUTURE, "Future<nil>"),
        kind: rut_ir::types::TyKind::Future {
            elem: rut_ir::types::TY_NIL,
        },
    });
    (types, fut, fut_nil)
}

fn launch_main(job: u32, fut_nil: TypeId) -> Func {
    Func::Rut(FuncCode {
        name: "main".into(),
        params: vec![],
        ret: rut_ir::types::TY_NIL,
        n_captures: 0,
        regs: vec![fut_nil],
        argv: vec![],
        labels: vec![],
        spans: vec![],
        pos: vec![],
        code: vec![
            rut_ir::ops::Op::MakeFuture {
                dst: 0,
                func: job,
                argv_off: 0,
                argc: 0,
            },
            rut_ir::ops::Op::CallNat {
                nat: rut_ir::ops::Nat::FutureLaunch,
                recv: 0,
                argv_off: 0,
                argc: 0,
                dst: rut_ir::ops::NOREG,
            },
            rut_ir::ops::Op::Ret { val: None },
        ],
    })
}

fn host_thunk(name: &str, params: Vec<TypeId>, ret: TypeId) -> Func {
    Func::Host(HostFuncCode {
        binding: loc_id("index.rut", name),
        label: name.into(),
        params,
        ret,
    })
}

#[test]
fn a_hosted_answer_is_boxed_on_the_vm_thread_at_the_poll() {
    let (types, fut_opaque, fut_nil) = future_opaque_ty();
    let mut ctx = HostPkgContext::default();
    ctx.declare(
        loc_id("index.rut", "ask"),
        vec![Shape::elem(TY_I64)],
        Shape::future(Shape::elem(TY_OPAQUE)),
    );
    ctx.declare(
        loc_id("index.rut", "tell"),
        vec![Shape::elem(TY_OPAQUE)],
        Shape::elem(TY_STR),
    );

    let seen: Rc<RefCell<String>> = Rc::new(RefCell::new(String::new()));
    let seen2 = seen.clone();
    let mut pkg = HostPkg::new("probe");
    rut_vm::pkg_async_fn!(pkg, ("index.rut", "ask"), (i64,) -> Hosted<Note>, move |x: i64| async move {
        let (tx, rx) = rut_vm::oneshot::<Hosted<Note>>();
        std::thread::spawn(move || {
            let _ = tx.send(Hosted::new(Note(format!("{x}"))));
        });
        rx.await
            .map_err(|_| rut_vm::Trap::new(rut_vm::TrapKind::Invalid, "worker dropped"))
    });
    rut_vm::pkg_fn!(pkg, ("index.rut", "tell"), (Opaque<Note>,) -> String,
        move |_vm: &mut Vm, n: Opaque<Note>| {
            let text = n.with(|v| v.0.clone())?;
            *seen2.borrow_mut() = text.clone();
            Ok(text)
        },
    );
    let mut hosts = HostRegistry::new();
    hosts.install_host_pkg(&ctx, bind(pkg.build(), &ctx));
    hosts.verify_against(&ctx.flatten());

    assert_eq!(
        <Hosted<Note> as Answer>::SHAPE,
        Shape::elem(TY_OPAQUE),
        "the Hosted answer's shape is the host opaque"
    );

    let job = Func::Rut(FuncCode {
        name: "job".into(),
        params: vec![],
        ret: rut_ir::types::TY_NIL,
        n_captures: 0,
        regs: vec![TY_I64, fut_opaque, TY_OPAQUE, TY_STR],
        argv: vec![0, 2],
        labels: vec![],
        spans: vec![],
        pos: vec![],
        code: vec![
            rut_ir::ops::Op::ConstRaw { dst: 0, bits: 7 },
            rut_ir::ops::Op::Call {
                func: 0,
                argv_off: 0,
                argc: 1,
                dst: 1,
            },
            rut_ir::ops::Op::Await { fut: 1, dst: 2 },
            rut_ir::ops::Op::Call {
                func: 1,
                argv_off: 1,
                argc: 1,
                dst: 3,
            },
            rut_ir::ops::Op::Ret { val: None },
        ],
    });
    let mut prog = Program {
        types,
        funcs: vec![
            host_thunk("ask", vec![TY_I64], fut_opaque),
            host_thunk("tell", vec![TY_OPAQUE], TY_STR),
            job,
            launch_main(2, fut_nil),
        ],
        offers: vec![("main".into(), 3)],
        ..Program::default()
    };
    prog.finish();
    let mut vm = Vm::builder()
        .program(Rc::new(prog))
        .hosts(hosts)
        .build()
        .expect("the pkg vm boots");

    let base = vm.heap_usage();
    vm.call::<_, ()>("main", ()).expect("main launches the job");
    let idle = vm.run_until_idle(Wait::Block).expect("the task drains");
    assert_eq!(idle, rut_vm::interp::Idle::Drained);
    assert_eq!(
        seen.borrow().as_str(),
        "7",
        "the worker's text crossed the poll"
    );
    assert_eq!(
        vm.heap_usage(),
        base,
        "future cell + box + payload released exactly once"
    );
}

#[test]
fn a_failed_handler_future_traps_at_the_await() {
    let (types, fut_opaque, fut_nil) = future_opaque_ty();
    let mut pkg = HostPkg::new("probe");
    rut_vm::pkg_async_fn!(pkg, ("index.rut", "ask"), (i64,) -> Hosted<Note>, move |_x: i64| async move {
        Err::<Hosted<Note>, rut_vm::Trap>(rut_vm::Trap::new(
            rut_vm::TrapKind::Invalid,
            "probe exploded",
        ))
    });
    let mut ctx = HostPkgContext::default();
    ctx.declare(
        loc_id("index.rut", "ask"),
        vec![Shape::elem(TY_I64)],
        Shape::future(Shape::elem(TY_OPAQUE)),
    );
    let mut hosts = HostRegistry::new();
    hosts.install_host_pkg(&ctx, bind(pkg.build(), &ctx));
    let job = Func::Rut(FuncCode {
        name: "job".into(),
        params: vec![],
        ret: rut_ir::types::TY_NIL,
        n_captures: 0,
        regs: vec![TY_I64, fut_opaque, TY_OPAQUE],
        argv: vec![0],
        labels: vec![],
        spans: vec![],
        pos: vec![],
        code: vec![
            rut_ir::ops::Op::ConstRaw { dst: 0, bits: 1 },
            rut_ir::ops::Op::Call {
                func: 0,
                argv_off: 0,
                argc: 1,
                dst: 1,
            },
            rut_ir::ops::Op::Await { fut: 1, dst: 2 },
            rut_ir::ops::Op::Ret { val: None },
        ],
    });
    let mut prog = Program {
        types,
        funcs: vec![
            host_thunk("ask", vec![TY_I64], fut_opaque),
            job,
            launch_main(1, fut_nil),
        ],
        offers: vec![("main".into(), 2)],
        ..Program::default()
    };
    prog.finish();
    let mut vm = Vm::builder()
        .program(Rc::new(prog))
        .hosts(hosts)
        .build()
        .expect("the pkg vm boots");
    vm.call::<_, ()>("main", ()).expect("main launches the job");
    let err = vm
        .run_until_idle(Wait::Block)
        .expect_err("a failed handler future traps at the await");
    assert!(err.msg.contains("probe exploded"), "{}", err.msg);
}
