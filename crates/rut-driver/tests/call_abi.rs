//! P1's survivors, restated for the structural fork: free-function calls
//! are ordinary calls (every call is its own frame), dispatch parity
//! across every call form an interface-typed value can take (bare
//! concrete receiver, slot-bound local, merged origins), and the
//! cross-module member call binding the exporter's compiled fn. The
//! prim-target dual-ABI machinery died with prim satisfaction (a
//! primitive carries no members — capability rides wrapper structs),
//! and method-inlining retired with it: methods stay real calls (the
//! one-signature law — the receiver IS `argv[0]`, one `Call`).

use rut_ir::ops::Op;

/// One source pkg over the auto core — the chain's graph. Closure and
/// shape refusals come back as one span-0 diagnostic.
fn compiled(spec: &str, src: &str) -> rut_compiler::GraphOutput {
    graph_of(
        rut_driver::Session::builder()
            .bundle(rut_driver::BundleBuilder::module(spec, src).build())
            .build()
            .compile(),
    )
}

fn graph_of(c: Result<rut_driver::Compiled, rut_driver::RunError>) -> rut_compiler::GraphOutput {
    match c {
        Ok(c) => c.graph,
        Err(e) => rut_compiler::GraphOutput {
            diags: vec![rut_ast::lexer::diag::Diag::new(
                rut_ast::lexer::span::Span::new(0, 0),
                e.msg,
            )],
            program: None,
        },
    }
}

/// One source pkg over the auto core — the chain's Compiled (the
/// record's `ir_dump` is the IR sites' read).
fn compile(src: &str) -> rut_driver::Compiled {
    match rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("test", src).build())
        .build()
        .compile()
    {
        Ok(c) => c,
        // these are bare single-module bodies over the auto core: a
        // chain refusal is a suite bug, never a test expectation
        Err(e) => panic!("a bare single-module world composes: {}", e.msg),
    }
}

/// One world: `root` plus its declared deps, each dep a source pkg —
/// the root's manifest names the heads it uses (the nameability law)
/// and the graph builds each dep's exports from its source, linking
/// internally.
fn world(root: &str, src: &str, deps: &[(&str, &str)]) -> rut_driver::Compiled {
    let names: Vec<&str> = deps.iter().map(|(n, _)| *n).collect();
    let mut program = rut_driver::BundleBuilder::module(root, src)
        .manifest(rut_driver::Manifest::lib(root, &names));
    for (name, dep_src) in deps {
        program = program.pkg(rut_driver::Pkg::builder(name, dep_src).build());
    }
    match rut_driver::Session::builder()
        .bundle(program.build())
        .build()
        .compile()
    {
        Ok(c) => c,
        Err(e) => panic!("the dep world composes: {}", e.msg),
    }
}

/// Compile, flatten, verify, and run a single-module
/// `main` returning i32.
fn run_main(src: &str) -> i32 {
    let out = compile(src);
    assert!(out.graph.diags.is_empty(), "{:?}", out.graph.diags);
    let prog = out.graph.program.expect("program");
    let limits = rut_vm::interp::Limits {
        fuel: Some(2_000_000),
        heap_limit_bytes: Some(8 * 1024 * 1024),
    };
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(prog))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm");
    vm.call::<_, i32>("main", ()).expect("run")
}

fn main_of(p: &rut_ir::program::Program) -> &rut_ir::program::FuncCode {
    p.funcs
        .iter()
        .find(|f| f.name.as_ref() == "main")
        .expect("main compiled")
}

fn fn_named<'a>(
    p: &'a rut_ir::program::Program,
    name: &str,
) -> Option<&'a rut_ir::program::FuncCode> {
    p.funcs.iter().find(|f| f.name.as_ref() == name)
}

/// (b) a small free fn is a real call: `Op::Call` at the site, `mix64` is
/// its own `FuncCode`, and none of its ops land in `main`.
#[test]
fn a_small_free_fn_is_a_call() {
    let out = compile(
        "function mix64(bits: u64) -> u64 { return (14695981039346656037u64 ^ bits).wrapping_mul(1099511628211u64); }\n\
         offer function main() -> u64 {\n\
         \x20   let h = 0u64;\n\
         \x20   for (let i = 0; i < 4; i += 1) {\n\
         \x20       h = mix64(h ^ i as u64);\n\
         \x20   }\n\
         \x20   return h;\n\
         }\n",
    );
    assert!(out.graph.diags.is_empty(), "{:?}", out.graph.diags);
    let ir = out.ir_dump();
    let p = out.graph.program.expect("program");
    let main = main_of(&p);
    assert!(
        main.code.iter().any(|op| matches!(op, Op::Call { .. })),
        "free-fn call site must be a real call:\n{ir}"
    );
    let mix64 = fn_named(&p, "mix64").expect("mix64 is its own FuncCode");
    assert!(
        main.code
            .iter()
            .filter(|op| !matches!(op, Op::Ret { .. }))
            .all(|op| !mix64.code.contains(op)),
        "none of mix64's own ops may land in main:\n{ir}"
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
        "interface K {\n         \x20   function key(self) -> u64;\n         \x20   function key_eq(self, other: Self) -> bool;\n         }\n         function mix(bits: u64) -> u64 { return (bits ^ 14695981039346656037u64).wrapping_mul(1099511628211u64); }\n         struct KI implement K {\n         \x20   inner: i32;\n         \x20   public function new(v: i32) -> Self { return Self { inner: v }; }\n         \x20   public function key(self) -> u64 { return mix(self.inner as u64); }\n         \x20   public function key_eq(self, other: KI) -> bool { return self.inner == other.inner; }\n         }\n         struct KU implement K {\n         \x20   inner: u8;\n         \x20   public function new(v: u8) -> Self { return Self { inner: v }; }\n         \x20   public function key(self) -> u64 { return mix(self.inner as u64); }\n         \x20   public function key_eq(self, other: KU) -> bool { return self.inner == other.inner; }\n         }\n         struct Pt implement K { x: i32 ;\n\n         \x20   public function key(self) -> u64 { return mix(self.x as u64); }\n         \x20   public function key_eq(self, other: Pt) -> bool { return self.x == other.x; }\n         }\n                  function pick(k: bool) -> K {\n         \x20   if (k) { return KI::new(5); }\n         \x20   return KU::new(9u8);\n         }\n         offer function main() -> i32 {\n         \x20   let acc: i32 = 0;\n         \x20   let a = KI::new(5);\n         \x20   if (a.key_eq(KI::new(5))) { acc += 1; }\n         \x20   if (!a.key_eq(KI::new(6))) { acc += 10; }\n         \x20   let h1 = a.key();\n         \x20   let b = KU::new(9u8);\n         \x20   if (b.key_eq(KU::new(9u8))) { acc += 100; }\n         \x20   let h2 = b.key();\n         \x20   if (h1 == h2) { acc += 1000; }\n         \x20   let p = Pt { x: 3 };\n         \x20   let q = Pt { x: 3 };\n         \x20   if (p.key_eq(q)) { acc += 10000; }\n         \x20   if (!p.key_eq(Pt { x: 4 })) { acc += 100000; }\n         \x20   let wa: K = a;\n         \x20   if (wa.key_eq(a)) { acc += 1000000; }\n         \x20   if (wa.key() == h1) { acc += 10000000; }\n         \x20   let v: K = pick(true);\n         \x20   if (v.key_eq(KI::new(5))) { acc += 100000000; }\n         \x20   return acc;\n         }\n",
    );
    assert_eq!(checksum, 111_110_111);
}

/// (d) the slot path (`let hk: K = w; hk.m()`) still works: the
/// interface-typed local holds the ref-repr wrapper, the call binds the
/// concrete member statically (single origin) — no box is minted for a
/// ref-repr receiver, ever.
#[test]
fn slot_path_still_binds_statically() {
    let src = "interface T { function m(self) -> i32; }\n               struct WI implement T { inner: i32; \n public function new(v: i32) -> Self { return Self { inner: v }; } \n public function m(self) -> i32 { return self.inner + 100; } }\n               offer function main() -> i32 {\n               \x20   let w = WI::new(5);\n               \x20   let hk: T = w;\n               \x20   return hk.m();\n               }\n";
    let out = compile(src);
    assert!(out.graph.diags.is_empty(), "{:?}", out.graph.diags);
    let ir = out.ir_dump();
    let p = out.graph.program.expect("program");
    let main = main_of(&p);
    // a ref-repr receiver crosses as a reference — no box op
    assert!(
        main.code.iter().all(|op| !matches!(op, Op::Box { .. })),
        "ref-repr slot path never boxes:\n{ir}"
    );
    assert_eq!(run_main(src), 105);
}

/// (e) the foreign twin: a member call whose member lives in another
/// module binds the exporter's compiled id through the exports — one
/// direct `Call` (the receiver is `argv[0]`), linked, and correct.
#[test]
fn cross_module_member_call_binds_the_exporters_fn() {
    let dep_src = "interface T { function m(self) -> i32; }\n                   struct WI implement T { inner: i32; \n public function new(v: i32) -> Self { return Self { inner: v }; } \n public function m(self) -> i32 { return self.inner + 100; } }\n                   export function make() -> WI { return WI::new(5); }\n";
    // the dep compiles clean as its own root first
    let dep = compiled("dep", dep_src);
    assert!(dep.diags.is_empty(), "{:?}", dep.diags);

    // one world: the graph builds the dep's exports from its source and
    // links internally
    let out = world(
        "app",
        "import { WI, make } from \"dep\";\n\
         offer function main() -> i32 {\n\
         \x20   let w = make();\n\
         \x20   return w.m();\n\
         }\n",
        &[("dep", dep_src)],
    );
    assert!(out.graph.diags.is_empty(), "{:?}", out.graph.diags);
    let ir = out.ir_dump();
    let linked = out.graph.program.expect("linked program");
    assert!(
        main_of(&linked)
            .code
            .iter()
            .all(|op| !matches!(op, Op::Box { .. })),
        "cross-module member call is boxless:\n{ir}"
    );

    let main = main_of(&linked);
    let callee = main
        .code
        .iter()
        .find_map(|op| match op {
            Op::Call { func, .. } => Some(*func as usize),
            _ => None,
        })
        .expect("app main dispatches with the direct call");
    let fname = linked.funcs[callee].name.to_string();
    assert!(
        fname.contains("m"),
        "the linked callee is the dep's member: {fname}"
    );
    let limits = rut_vm::interp::Limits {
        fuel: Some(1_000_000),
        heap_limit_bytes: Some(4 * 1024 * 1024),
    };
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(linked))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm");
    assert_eq!(vm.call::<_, i32>("main", ()).expect("run"), 105);
}
