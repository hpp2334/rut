//! P1's survivors, restated for the structural fork: free-fn inlining
//! (bodies flatten into their callers under the budget), dispatch parity
//! across every call form an interface-typed value can take (bare
//! concrete receiver, slot-bound local, merged origins), and the
//! cross-module member call binding the exporter's compiled fn. The
//! prim-target dual-ABI machinery died with prim satisfaction (a
//! primitive carries no members — capability rides wrapper classes),
//! and method-inlining retired with it: methods stay real `CallM`s.

use rut_ast::parser::Mode;
use rut_core::ops::Op;

/// One source pkg over the auto core — the chain's graph. Closure and
/// shape refusals come back as one span-0 diagnostic.
fn compiled(spec: &str, src: &str) -> rut_driver::GraphOutput {
    graph_of(
        rut_driver::RutRun::new()
            .mount(rut_driver::Mounted::source(spec, src))
            .entrypoint(spec)
            .compile(),
    )
}

/// [`compiled`] with calc offered: core auto-rides, `calc` is an
/// ordinary pkg).
#[allow(dead_code)]
fn compiled_std(spec: &str, src: &str) -> rut_driver::GraphOutput {
    graph_of(
        rut_driver::RutRun::new()
            // the root DECLARES its calc use (the structural form; the
            // offer stays the walked tree pkg)
            .mount(
                rut_driver::Mounted::source(spec, src)
                    .manifest(rut_driver::Manifest::lib(spec, &["calc_host"])),
            )
            .mount(rut_native::tree_pkg("calc_host").expect("the toolchain tree's rut/calc_host"))
            .entrypoint(spec)
            .compile(),
    )
}

#[allow(dead_code)]
fn graph_of(c: Result<rut_driver::Compiled, rut_driver::RunError>) -> rut_driver::GraphOutput {
    match c {
        Ok(c) => c.graph,
        Err(e) => rut_driver::GraphOutput {
            diags: vec![rut_lexer::diag::Diag::new(
                rut_lexer::span::Span::new(0, 0),
                e.msg,
            )],
            program: None,
        },
    }
}

/// One source pkg over the auto core — the chain's graph. Closure and
/// shape refusals come back as one span-0 diagnostic.
fn compile(src: &str) -> rut_driver::GraphOutput {
    match rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("test", src, Mode::Impl).build())
        .build()
        .compile()
    {
        Ok(c) => c.graph,
        Err(e) => rut_driver::GraphOutput {
            diags: vec![rut_lexer::diag::Diag::new(
                rut_lexer::span::Span::new(0, 0),
                e.msg,
            )],
            program: None,
        },
    }
}

/// One world: `root` plus its declared deps, each dep a source pkg —
/// the root's manifest names the heads it uses (the nameability law)
/// and the graph builds each dep's surface from its source, linking
/// internally.
fn world(root: &str, src: &str, deps: &[(&str, &str)]) -> rut_driver::GraphOutput {
    let names: Vec<&str> = deps.iter().map(|(n, _)| *n).collect();
    let mut program = rut_driver::BundleBuilder::module(root, src, Mode::Impl)
        .manifest(rut_driver::Manifest::lib(root, &names));
    for (name, dep_src) in deps {
        program = program.pkg(rut_driver::Pkg::builder(name, dep_src, Mode::Impl).build());
    }
    graph_of(
        rut_driver::Session::builder()
            .bundle(program.build())
            .build()
            .compile(),
    )
}

/// Compile, flatten, verify, and run a single-module
/// `main` returning i32.
fn run_main(src: &str) -> i32 {
    let out = compile(src);
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let prog = rut_core::link::flatten(out.program.expect("program"));
    rut_vm::verify::verify(&prog).expect("verify");
    let limits = rut_vm::interp::Limits {
        fuel: Some(2_000_000),
        heap_limit_bytes: Some(8 * 1024 * 1024),
        interrupt_every: 1024,
    };
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(prog))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm");
    vm.call::<_, i32>("main", ()).expect("run")
}

fn main_of(p: &rut_core::binary::Program) -> &rut_core::binary::FuncCode {
    p.funcs
        .iter()
        .find(|f| p.name_of(f.name) == "main")
        .expect("main compiled")
}

/// (b) a `mix64`-shaped free fn flattens into its caller: no `call` at
/// the site (one frame saved per hash).
#[test]
fn mix64_shaped_free_fn_flattens() {
    let out = compile(
        "fn mix64(bits: u64) -> u64 { return (14695981039346656037u64 ^ bits).wrapping_mul(1099511628211u64); }\n\
         entry fn main() -> u64 {\n\
         \x20   let h = 0u64;\n\
         \x20   for (let i = 0; i < 4; i += 1) {\n\
         \x20       h = mix64(h ^ i as u64);\n\
         \x20   }\n\
         \x20   return h;\n\
         }\n",
    );
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let p = out.program.expect("program");
    let main = main_of(&p);
    assert!(
        main.code.iter().all(|op| !matches!(op, Op::Call { .. })),
        "free-fn call site must flatten:\n{}",
        rut_driver::ir_dump_of(&p.funcs, &p.interner)
    );
}

/// (c) checksum parity on an interface-heavy program: bare concrete
/// sites (static bind), wrapper sites, slot sites (`let wk: K = w`) and
/// merged origins (vtable) all answer identically. Expected checksum
/// derived from the branches: 1 + 10 + 100 + 10000 + 100000 + 1000000 +
/// 10000000 + 100000000 = 111110111 (the `h1 == h2` branch is
/// deliberately false — mix(5) != mix(9)).
#[test]
fn iface_heavy_checksum_parity() {
    let checksum = run_main(
        "interface K {\n\
         \x20   fn key(self) -> u64;\n\
         \x20   fn key_eq(self, other: Self) -> bool;\n\
         }\n\
         fn mix(bits: u64) -> u64 { return (bits ^ 14695981039346656037u64).wrapping_mul(1099511628211u64); }\n\
         class KI(i32);\n\
         impl KI {\n\
         \x20   pub fn key(self) -> u64 { return mix(self.inner as u64); }\n\
         \x20   pub fn key_eq(self, other: KI) -> bool { return self.inner == other.inner; }\n\
         }\n\
         class KU(u8);\n\
         impl KU {\n\
         \x20   pub fn key(self) -> u64 { return mix(self.inner as u64); }\n\
         \x20   pub fn key_eq(self, other: KU) -> bool { return self.inner == other.inner; }\n\
         }\n\
         struct Pt { x: i32 }\n\
         impl Pt {\n\
         \x20   pub fn key(self) -> u64 { return mix(self.x as u64); }\n\
         \x20   pub fn key_eq(self, other: Pt) -> bool { return self.x == other.x; }\n\
         }\n\
         fn pick(k: bool) -> K {\n\
         \x20   if (k) { return KI(5); }\n\
         \x20   return KU(9u8);\n\
         }\n\
         entry fn main() -> i32 {\n\
         \x20   let acc: i32 = 0;\n\
         \x20   let a = KI(5);\n\
         \x20   if (a.key_eq(KI(5))) { acc += 1; }\n\
         \x20   if (!a.key_eq(KI(6))) { acc += 10; }\n\
         \x20   let h1 = a.key();\n\
         \x20   let b = KU(9u8);\n\
         \x20   if (b.key_eq(KU(9u8))) { acc += 100; }\n\
         \x20   let h2 = b.key();\n\
         \x20   if (h1 == h2) { acc += 1000; }\n\
         \x20   let p = Pt { x: 3 };\n\
         \x20   let q = Pt { x: 3 };\n\
         \x20   if (p.key_eq(q)) { acc += 10000; }\n\
         \x20   if (!p.key_eq(Pt { x: 4 })) { acc += 100000; }\n\
         \x20   let wa: K = a;\n\
         \x20   if (wa.key_eq(a)) { acc += 1000000; }\n\
         \x20   if (wa.key() == h1) { acc += 10000000; }\n\
         \x20   let v: K = pick(true);\n\
         \x20   if (v.key_eq(KI(5))) { acc += 100000000; }\n\
         \x20   return acc;\n\
         }\n",
    );
    assert_eq!(checksum, 111_110_111);
}

/// (d) the slot path (`let hk: K = w; hk.m()`) still works: the
/// interface-typed local holds the ref-repr wrapper, the call binds the
/// concrete member statically (single origin) — no box is minted for a
/// ref-repr receiver, ever.
#[test]
fn slot_path_still_binds_statically() {
    let src = "interface T { fn m(self) -> i32; }\n\
               class WI(i32);\n\
               impl WI { pub fn m(self) -> i32 { return self.inner + 100; } }\n\
               entry fn main() -> i32 {\n\
               \x20   let w = WI(5);\n\
               \x20   let hk: T = w;\n\
               \x20   return hk.m();\n\
               }\n";
    let out = compile(src);
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let p = out.program.expect("program");
    let main = main_of(&p);
    // a ref-repr receiver crosses as a reference — no box op
    assert!(
        main.code.iter().all(|op| !matches!(op, Op::Box { .. })),
        "ref-repr slot path never boxes:\n{}",
        rut_driver::ir_dump_of(&p.funcs, &p.interner)
    );
    assert_eq!(run_main(src), 105);
}

/// (e) the extern twin: a member call whose member lives in another
/// module binds the exporter's compiled id through the surface — one
/// `CallM`, linked, and correct.
#[test]
fn cross_module_member_call_binds_the_exporters_fn() {
    let dep_src = "interface T { fn m(self) -> i32; }\n\
                   class WI(i32);\n\
                   impl WI { pub fn m(self) -> i32 { return self.inner + 100; } }\n\
                   pub fn make() -> WI { return WI(5); }\n";
    // the dep compiles clean as its own root first
    let dep = compiled("dep", dep_src);
    assert!(dep.diags.is_empty(), "{:?}", dep.diags);

    // one world: the graph builds the dep's surface from its source and
    // links internally
    let out = world(
        "app",
        "use dep::{WI, make};\n\
         entry fn main() -> i32 {\n\
         \x20   let w = make();\n\
         \x20   return w.m();\n\
         }\n",
        &[("dep", dep_src)],
    );
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let linked = out.program.expect("linked program");
    assert!(
        main_of(&linked)
            .code
            .iter()
            .all(|op| !matches!(op, Op::Box { .. })),
        "cross-module member call is boxless:\n{}",
        rut_driver::ir_dump_of(&linked.funcs, &linked.interner)
    );

    let main = main_of(&linked);
    let callee = main
        .code
        .iter()
        .find_map(|op| match op {
            Op::CallM { func, .. } => Some(*func as usize),
            _ => None,
        })
        .expect("app main dispatches with callm");
    let fname = linked.name_of(linked.funcs[callee].name);
    assert!(
        fname.contains("m"),
        "the linked callee is the dep's member: {fname}"
    );
    rut_vm::verify::verify(&linked).expect("verify");
    let limits = rut_vm::interp::Limits {
        fuel: Some(1_000_000),
        heap_limit_bytes: Some(4 * 1024 * 1024),
        interrupt_every: 1024,
    };
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(linked))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm");
    assert_eq!(vm.call::<_, i32>("main", ()).expect("run"), 105);
}
