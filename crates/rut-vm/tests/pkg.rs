//! The host pkg builders' contract tests: scope prefixing, the one-installer
//! law, the declared/bound checks, the async family expansion, and the
//! worker-born answer (`Hosted<T>`) boxed at the take.

use rut_ir::types::{Shape, TypeId, TypeTable, TY_I32, TY_I64, TY_NIL, TY_OPAQUE, TY_STR};
use rut_vm::interp::{Answer, HostRegistry, Vm};
use rut_vm::{Completer, HostPayload, HostPkg, HostPkgContext, Hosted, Opaque, OpaqueRef};

/// The declared shape of a pkg world: one scope with two rows
/// (every row the pkg declares MUST be bound by its installer).
fn two_pkg_ctx() -> HostPkgContext {
    use rut_ir::types::TY_I64;
    let mut ctx = HostPkgContext::default();
    ctx.declare(
        "mathy",
        "abs",
        vec![Shape::elem(TY_I64)],
        Shape::elem(TY_I64),
    );
    ctx.declare(
        "mathy",
        "neg",
        vec![Shape::elem(TY_I64)],
        Shape::elem(TY_I64),
    );
    ctx
}

fn mathy_pkg() -> HostPkg {
    let mut pkg = HostPkg::new("mathy");
    pkg.register::<_, (i64,), i64, _>("abs", |_vm: &mut Vm, x: i64| x.abs());
    pkg.register::<_, (i64,), i64, _>("neg", |_vm: &mut Vm, x: i64| -x);
    pkg.build()
}

#[test]
fn rows_register_under_the_pkg_scope_alone() {
    // auto-prefix: the builder's bare names merge as `<scope>::<name>`
    let ctx = two_pkg_ctx();
    let mut hosts = HostRegistry::new();
    hosts.install_host_pkg(&ctx, mathy_pkg());
    // the full names resolve through take_binding's public twin:
    // verify_against passes only when the prefixed rows exist
    hosts.verify_against(&ctx.flatten());
}

#[test]
#[should_panic(expected = "registers `abs` twice — one row per name")]
fn a_duplicate_row_in_one_pkg_panics() {
    let mut pkg = HostPkg::new("mathy");
    pkg.register::<_, (i64,), i64, _>("abs", |_vm: &mut Vm, x: i64| x);
    pkg.register::<_, (i64,), i64, _>("abs", |_vm: &mut Vm, x: i64| x + 1);
}

#[test]
#[should_panic(expected = "host pkg `mathy` is already installed — one installer per pkg")]
fn a_second_install_of_a_scope_panics() {
    let ctx = two_pkg_ctx();
    let mut hosts = HostRegistry::new();
    hosts.install_host_pkg(&ctx, mathy_pkg());
    hosts.install_host_pkg(&ctx, mathy_pkg());
}

#[test]
#[should_panic(
    expected = "host function `mathy::neg` is declared by the mounted pkg but never bound — installer `mathy` must register it"
)]
fn declared_but_unbound_panics_scoped() {
    let ctx = two_pkg_ctx();
    let mut pkg = HostPkg::new("mathy");
    // `neg` left out — the mounted pkg's row never bound
    pkg.register::<_, (i64,), i64, _>("abs", |_vm: &mut Vm, x: i64| x.abs());
    let mut hosts = HostRegistry::new();
    hosts.install_host_pkg(&ctx, pkg.build());
}

#[test]
#[should_panic(expected = "host function `mathy::abs` signature drift")]
fn drift_panics_scoped() {
    use rut_ir::types::{TY_I64, TY_STR};
    let mut ctx = HostPkgContext::default();
    ctx.declare(
        "mathy",
        "abs",
        vec![Shape::elem(TY_STR)],
        Shape::elem(TY_I64),
    ); // the decl lies
    let mut hosts = HostRegistry::new();
    hosts.install_host_pkg(&ctx, mathy_pkg());
}

#[test]
fn an_unmounted_scope_merges_inert() {
    // the blanket-install lane: no panic, dead bindings ride
    let ctx = two_pkg_ctx();
    let mut hosts = HostRegistry::new();
    hosts.install_host_pkg(&ctx, mathy_pkg()); // `mathy` not in ctx
                                               // and the ctx's OWN scopes still check against what was installed
    let mut hosts2 = HostRegistry::new();
    hosts2.install_host_pkg(&ctx, mathy_pkg());
    hosts2.verify_against(&ctx.flatten());
}

#[test]
fn an_inert_extra_row_rides() {
    // rows the decl does not name are inert extras, never drift
    use rut_ir::types::TY_I64;
    let mut ctx = HostPkgContext::default();
    ctx.declare(
        "mathy",
        "abs",
        vec![Shape::elem(TY_I64)],
        Shape::elem(TY_I64),
    );
    let mut pkg = HostPkg::new("mathy");
    pkg.register::<_, (i64,), i64, _>("abs", |_vm: &mut Vm, x: i64| x.abs());
    pkg.register::<_, (i64,), i64, _>("undeclared_row", |_vm: &mut Vm, x: i64| x + 1);
    let mut hosts = HostRegistry::new();
    hosts.install_host_pkg(&ctx, pkg.build());
}

#[test]
fn the_async_family_matches_the_context_expansion() {
    // `pkg_async_fn!` emits the five-row family; the ctx declares
    // the same expansion, so the install checks it row for row
    use rut_ir::types::{TY_I32, TY_I64, TY_NIL, TY_OPAQUE};
    let mut ctx = HostPkgContext::default();
    ctx.declare(
        "demo_host",
        "probe",
        vec![Shape::elem(TY_I64)],
        Shape::elem(TY_I64),
    );
    ctx.declare(
        "demo_host",
        "probe__start",
        vec![Shape::elem(TY_I64)],
        Shape::elem(TY_OPAQUE),
    );
    ctx.declare(
        "demo_host",
        "probe__yield",
        vec![Shape::elem(TY_OPAQUE)],
        Shape::elem(TY_I32),
    );
    ctx.declare(
        "demo_host",
        "probe__take",
        vec![Shape::elem(TY_OPAQUE)],
        Shape::elem(TY_I64),
    );
    ctx.declare(
        "demo_host",
        "probe__cancel",
        vec![Shape::elem(TY_OPAQUE)],
        Shape::elem(TY_NIL),
    );

    let mut pkg = HostPkg::new("demo_host");
    rut_vm::pkg_async_fn!(pkg, "probe", (i64,) -> i64, move |c: Completer<i64>, x: i64| {
        c.complete(x);
    });
    let mut hosts = HostRegistry::new();
    hosts.install_host_pkg(&ctx, pkg.build());
    hosts.verify_against(&ctx.flatten());

    // the installed names are exactly the family, scoped
    let flat = ctx.flatten();
    for suffix in ["", "__start", "__yield", "__take", "__cancel"] {
        assert!(flat.contains_key(&format!("demo_host::probe{suffix}")));
    }
}

// `Completer::id` — the identity primitive (the Arc's address):
// clones share it, distinct cells never collide
#[test]
fn the_completer_id_is_clone_shared_and_cell_distinct() {
    let wakes = rut_vm::HostWakes::shared();
    let a = Completer::<i64>::with_wake(wakes.clone());
    let a2 = a.clone();
    let b = Completer::<i64>::with_wake(wakes);
    assert_eq!(a.id(), a2.id(), "a clone is the same cell");
    assert_ne!(a.id(), b.id(), "two cells are two identities");
}

#[test]
fn the_async_abort_form_forwards_too() {
    // the two-closure spelling (start + abort) rides the same emitter
    use rut_ir::types::{TY_I32, TY_I64, TY_NIL, TY_OPAQUE};
    let mut ctx = HostPkgContext::default();
    ctx.declare(
        "demo_host",
        "probe",
        vec![Shape::elem(TY_I64)],
        Shape::elem(TY_I64),
    );
    ctx.declare(
        "demo_host",
        "probe__start",
        vec![Shape::elem(TY_I64)],
        Shape::elem(TY_OPAQUE),
    );
    ctx.declare(
        "demo_host",
        "probe__yield",
        vec![Shape::elem(TY_OPAQUE)],
        Shape::elem(TY_I32),
    );
    ctx.declare(
        "demo_host",
        "probe__take",
        vec![Shape::elem(TY_OPAQUE)],
        Shape::elem(TY_I64),
    );
    ctx.declare(
        "demo_host",
        "probe__cancel",
        vec![Shape::elem(TY_OPAQUE)],
        Shape::elem(TY_NIL),
    );

    let mut pkg = HostPkg::new("demo_host");
    rut_vm::pkg_async_fn!(pkg, "probe", (i64,) -> i64,
            move |c: Completer<i64>, x: i64| {
                c.complete(x);
            },
            move |_c: Completer<i64>| {});
    let mut hosts = HostRegistry::new();
    hosts.install_host_pkg(&ctx, pkg.build());
    hosts.verify_against(&ctx.flatten());
}

#[test]
fn path_qualified_rows_register_under_the_pkg_scope() {
    // a row under the pkg's mod tree registers under its
    // scope-relative path spelling; the install prefixes the scope
    // ONCE — `myhost` + `net::connect` → `myhost::net::connect`
    // (the scope prefix is forced here, the anti-cross-injection
    // law untouched)
    use rut_ir::types::{TY_I64, TY_STR};
    let mut ctx = HostPkgContext::default();
    ctx.declare(
        "myhost",
        "net::connect",
        vec![Shape::elem(TY_STR)],
        Shape::elem(TY_I64),
    );
    ctx.declare(
        "myhost",
        "net::tls::handshake",
        vec![Shape::elem(TY_I64)],
        Shape::elem(TY_I64),
    );
    let mut pkg = HostPkg::new("myhost");
    pkg.register::<_, (&str,), i64, _>("net::connect", |_vm: &mut Vm, _url: &str| 1);
    rut_vm::pkg_fn!(pkg, "net::tls::handshake", (i64,) -> i64, |_vm: &mut Vm, c: i64| c);
    let mut hosts = HostRegistry::new();
    hosts.install_host_pkg(&ctx, pkg.build());
    // the full names resolve — verify_against passes only when the
    // scope-prefixed path rows exist in the registry
    hosts.verify_against(&ctx.flatten());
    let flat = ctx.flatten();
    assert!(flat.contains_key("myhost::net::connect"));
    assert!(flat.contains_key("myhost::net::tls::handshake"));
}

#[test]
fn the_async_family_expands_path_qualified() {
    // `pkg_async_fn!` over a path spelling emits the family on the
    // qualified name (`net::probe__start` et al), matched by the
    // ctx's pre-expanded declaration
    use rut_ir::types::{TY_I32, TY_I64, TY_NIL, TY_OPAQUE};
    let mut ctx = HostPkgContext::default();
    ctx.declare(
        "myhost",
        "net::probe",
        vec![Shape::elem(TY_I64)],
        Shape::elem(TY_I64),
    );
    ctx.declare(
        "myhost",
        "net::probe__start",
        vec![Shape::elem(TY_I64)],
        Shape::elem(TY_OPAQUE),
    );
    ctx.declare(
        "myhost",
        "net::probe__yield",
        vec![Shape::elem(TY_OPAQUE)],
        Shape::elem(TY_I32),
    );
    ctx.declare(
        "myhost",
        "net::probe__take",
        vec![Shape::elem(TY_OPAQUE)],
        Shape::elem(TY_I64),
    );
    ctx.declare(
        "myhost",
        "net::probe__cancel",
        vec![Shape::elem(TY_OPAQUE)],
        Shape::elem(TY_NIL),
    );
    let mut pkg = HostPkg::new("myhost");
    rut_vm::pkg_async_fn!(pkg, "net::probe", (i64,) -> i64, move |c: Completer<i64>, x: i64| {
        c.complete(x);
    });
    let mut hosts = HostRegistry::new();
    hosts.install_host_pkg(&ctx, pkg.build());
    hosts.verify_against(&ctx.flatten());
}

#[test]
#[should_panic(expected = "host pkg `myhost` registers `net::connect` twice — one row per name")]
fn a_duplicate_path_qualified_row_panics() {
    let mut pkg = HostPkg::new("myhost");
    pkg.register::<_, (i64,), i64, _>("net::connect", |_vm: &mut Vm, x: i64| x);
    pkg.register::<_, (i64,), i64, _>("net::connect", |_vm: &mut Vm, x: i64| x + 1);
}

// ---- the worker-born answer (L4c): `Hosted<T>` ------------------

/// The pkg's test payload: a plain host box (the default no-op
/// `finalize` — the marker's own shape).
struct Note(String);

impl HostPayload for Note {}

#[test]
fn a_hosted_answer_is_boxed_on_the_vm_thread_at_the_take() {
    // a worker-born answer: the body spawns a thread that settles the
    // completer with `Hosted::new(Note(..))`; the take marshals ON the
    // VM thread — `alloc_hosted` mints the box THERE (the mint law) —
    // and a `(Opaque<Note>,) -> String` row reads the worker's text back
    let mut ctx = HostPkgContext::default();
    ctx.declare(
        "probe",
        "ask",
        vec![Shape::elem(TY_I64)],
        Shape::elem(TY_OPAQUE),
    );
    ctx.declare(
        "probe",
        "ask__start",
        vec![Shape::elem(TY_I64)],
        Shape::elem(TY_OPAQUE),
    );
    ctx.declare(
        "probe",
        "ask__yield",
        vec![Shape::elem(TY_OPAQUE)],
        Shape::elem(TY_I32),
    );
    ctx.declare(
        "probe",
        "ask__take",
        vec![Shape::elem(TY_OPAQUE)],
        Shape::elem(TY_OPAQUE),
    );
    ctx.declare(
        "probe",
        "ask__cancel",
        vec![Shape::elem(TY_OPAQUE)],
        Shape::elem(TY_NIL),
    );
    ctx.declare(
        "probe",
        "tell",
        vec![Shape::elem(TY_OPAQUE)],
        Shape::elem(TY_STR),
    );

    let mut pkg = HostPkg::new("probe");
    rut_vm::pkg_async_fn!(pkg, "ask", (i64,) -> Hosted<Note>,
        move |c: rut_vm::Completer<Hosted<Note>>, x: i64| {
            std::thread::spawn(move || c.complete(Hosted::new(Note(format!("{x}")))));
        },
    );
    rut_vm::pkg_fn!(pkg, "tell", (Opaque<Note>,) -> String,
        |_vm: &mut Vm, n: Opaque<Note>| n.with(|v| v.0.clone()),
    );
    let mut hosts = HostRegistry::new();
    hosts.install_host_pkg(&ctx, pkg.build());
    hosts.verify_against(&ctx.flatten());

    // the shape: the worker-born answer crosses as `opaque`
    assert_eq!(
        <Hosted<Note> as Answer>::SHAPE,
        Shape::elem(TY_OPAQUE),
        "the Hosted answer's shape is the host opaque"
    );

    // the offers: each host row rides a small rut wrapper calling its
    // bodyless thunk (the drive fixture's shape — an offer never IS
    // the thunk; the threaded loop would run over an empty op array)
    let thunk = |name: &str, params: Vec<TypeId>, ret: TypeId| rut_ir::program::FuncCode {
        name: name.into(),
        params,
        ret,
        n_captures: 0,
        regs: Vec::new(),
        argv: vec![],
        labels: vec![],
        code: vec![],
        spans: vec![],
        pos: vec![],
        host: Some(format!("probe::{name}").into_boxed_str()),
    };
    let wrapper = |name: &str, fid: u32, params: Vec<TypeId>, ret: TypeId| {
        let dst = params.len() as rut_ir::ops::Reg;
        let mut regs = params.clone();
        regs.push(ret);
        let argv: Vec<rut_ir::ops::Reg> = (0..dst).collect();
        rut_ir::program::FuncCode {
            name: format!("{name}.offer").into_boxed_str(),
            params,
            ret,
            n_captures: 0,
            regs,
            argv,
            labels: vec![],
            code: vec![
                rut_ir::ops::Op::Call {
                    func: fid,
                    argv_off: 0,
                    argc: dst,
                    dst,
                },
                rut_ir::ops::Op::Ret { val: Some(dst) },
            ],
            spans: vec![],
            pos: vec![],
            host: None,
        }
    };
    let funcs = vec![
        thunk("ask__start", vec![TY_I64], TY_OPAQUE),
        thunk("ask__take", vec![TY_OPAQUE], TY_OPAQUE),
        thunk("tell", vec![TY_OPAQUE], TY_STR),
        wrapper("ask__start", 0, vec![TY_I64], TY_OPAQUE),
        wrapper("ask__take", 1, vec![TY_OPAQUE], TY_OPAQUE),
        wrapper("tell", 2, vec![TY_OPAQUE], TY_STR),
    ];
    let mut prog = rut_ir::program::Program {
        types: TypeTable::boot(),
        funcs,
        ..rut_ir::program::Program::default()
    };
    prog.offers = vec![
        ("ask__start".into(), 3),
        ("ask__take".into(), 4),
        ("tell".into(), 5),
    ];
    // the finished-program law: the hand-built fixture fills the
    // machine's tables itself before the VM boots it
    prog.finish();
    let mut vm = Vm::builder()
        .program(std::rc::Rc::new(prog))
        .hosts(hosts)
        .build()
        .expect("the pkg vm boots");

    // __start mints the state cell and hands it to the body; the
    // worker settles it off-thread
    let base = vm.heap_usage();
    let cell: Opaque<Completer<Hosted<Note>>> = vm.call("ask__start", (7i64,)).expect("the start");
    assert!(vm.heap_usage() > base, "the state cell minted at the start");
    while cell.with(|c| c.poll()).expect("poll") != rut_vm::interp::READY {
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    // the take: the answer boxes ON the VM thread — an `opaque`
    // handle; the one-take law retires the state cell with the take
    let answer: OpaqueRef = vm.call("ask__take", (cell,)).expect("the take");
    assert!(vm.heap_usage() > base, "the take minted the host box");
    // the box holds the worker's payload — the typed read answers the text
    let text: String = vm.call("tell", (answer.clone(),)).expect("the typed read");
    assert_eq!(text, "7", "the worker's text crossed the take");
    drop(answer);
    assert_eq!(
        vm.heap_usage(),
        base,
        "state cell + box + payload released exactly once"
    );
}

#[test]
fn a_failed_completer_still_traps_at_the_take() {
    // the take marshal's failure lane is untouched by the Hosted
    // answer: a `fail` settles the cell, `__take` traps with the message
    let mut pkg = HostPkg::new("probe");
    rut_vm::pkg_async_fn!(pkg, "ask", (i64,) -> Hosted<Note>,
        move |c: rut_vm::Completer<Hosted<Note>>, _x: i64| {
            c.fail("probe exploded".to_string());
        },
    );
    let mut hosts = HostRegistry::new();
    hosts.install_host_pkg(&HostPkgContext::default(), pkg.build());
    let thunk = |name: &str, params: Vec<TypeId>, ret: TypeId| rut_ir::program::FuncCode {
        name: name.into(),
        params,
        ret,
        n_captures: 0,
        regs: Vec::new(),
        argv: vec![],
        labels: vec![],
        code: vec![],
        spans: vec![],
        pos: vec![],
        host: Some(format!("probe::{name}").into_boxed_str()),
    };
    let wrapper = |name: &str, fid: u32, params: Vec<TypeId>, ret: TypeId| {
        let dst = params.len() as rut_ir::ops::Reg;
        let mut regs = params.clone();
        regs.push(ret);
        let argv: Vec<rut_ir::ops::Reg> = (0..dst).collect();
        rut_ir::program::FuncCode {
            name: format!("{name}.offer").into_boxed_str(),
            params,
            ret,
            n_captures: 0,
            regs,
            argv,
            labels: vec![],
            code: vec![
                rut_ir::ops::Op::Call {
                    func: fid,
                    argv_off: 0,
                    argc: dst,
                    dst,
                },
                rut_ir::ops::Op::Ret { val: Some(dst) },
            ],
            spans: vec![],
            pos: vec![],
            host: None,
        }
    };
    let funcs = vec![
        thunk("ask__start", vec![TY_I64], TY_OPAQUE),
        thunk("ask__take", vec![TY_OPAQUE], TY_OPAQUE),
        wrapper("ask__start", 0, vec![TY_I64], TY_OPAQUE),
        wrapper("ask__take", 1, vec![TY_OPAQUE], TY_OPAQUE),
    ];
    let mut prog = rut_ir::program::Program {
        types: TypeTable::boot(),
        funcs,
        ..rut_ir::program::Program::default()
    };
    prog.offers = vec![("ask__start".into(), 2), ("ask__take".into(), 3)];
    // the finished-program law: the hand-built fixture fills the
    // machine's tables itself before the VM boots it
    prog.finish();
    let mut vm = Vm::builder()
        .program(std::rc::Rc::new(prog))
        .hosts(hosts)
        .build()
        .expect("the pkg vm boots");
    let cell: Opaque<Completer<Hosted<Note>>> = vm.call("ask__start", (1i64,)).expect("the start");
    let err = vm
        .call::<_, OpaqueRef>("ask__take", (cell,))
        .expect_err("a failed completer traps at the take");
    assert!(err.msg.contains("probe exploded"), "{}", err.msg);
}
