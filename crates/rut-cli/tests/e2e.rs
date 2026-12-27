//! End-to-end — the demo page's 8 cases (demo/src/cases.ts)
//! compiled AND executed through the full pipeline: parse → check → LIR →
//! binary → decode → verify → interpret with budgets.

use std::cell::RefCell;
use std::rc::Rc;

use rut_ir::ops::{Nat, Op};

/// The libraries a single-file case declares by use (`ink`) —
/// mounted from the package crate as real packages (the driver does
/// not know their names): mounting `ink` brings its host rows along.
/// The mount snapshot for a case session (core+libs) — what the
/// installs answer to (`install_host_pkg`'s declared-side check) and
/// what `verify_against` re-checks at boot.
/// The case world: the libraries a case declares by use (`ink`)
/// — mounted through the package crate as real packages.
fn case_world() -> Vec<rut_driver::Pkg> {
    let mounted = rut_driver::Bundle::parse(rut_ink::ZIP)
        .expect("a package crate's zip is the packer's own bytes");
    mounted.pkgs().to_vec()
}

/// The logger use line the harness appends so the original spans of
/// `src` stay put. Appended only when `src` does not already spell it —
/// the NAME law errors a leaf spelled twice in one file.
fn with_logger_use(src: &str) -> String {
    if src.contains("import { Logger } from \"ink\"") {
        src.to_string()
    } else {
        format!("{src}\nimport {{Logger}} from \"ink\";\n")
    }
}

fn run_case(src: &str, fuel: u64) -> (Vec<String>, Option<String>, u64) {
    let (lines, trap, vm) = run_case_keep_vm(src, fuel);
    let out = lines.borrow().clone();
    (out, trap, vm.fuel_used())
}

/// The `run_case` shape, handing back the live Vm (and the shared line
/// sink) — for the cases that must drive a SECOND call on the same
/// interpreter after the first one trapped.
fn run_case_keep_vm(
    src: &str,
    fuel: u64,
) -> (Rc<RefCell<Vec<String>>>, Option<String>, rut_vm::interp::Vm) {
    // append the logger use so the original spans stay put
    let combined = with_logger_use(src);
    let out = compile(src, "main");
    assert!(
        out.graph.diags.is_empty(),
        "unexpected diags:\n{}",
        rut_ast::lexer::diag::render_diags(&combined, &out.graph.diags)
    );
    let plan = out.host_plan().clone();
    let ctx = plan.context();
    let prog = out.graph.program.expect("program");
    let lines: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let sink = lines.clone();
    let limits = rut_vm::interp::Limits {
        fuel: Some(fuel),
        heap_limit_bytes: Some(4 * 1024 * 1024),
    };
    // the bindings, BEFORE the Vm; the contract check panics
    // before any rut code runs
    let mut hosts = rut_vm::interp::HostRegistry::new();
    plan.install_engine(&mut hosts);
    for h in rut_ink::pkg(move |msg| {
        if std::env::var_os("RUT_E2E_DEBUG").is_some() {
            let bs: Vec<u32> = msg.bytes().map(|b| b as u32).collect();
            eprintln!("SINK: {bs:?}");
        }
        sink.borrow_mut().push(msg.to_string());
    })
    .hosts
    {
        let bound = plan.bind_pkg(h);
        hosts.install_host_pkg(&ctx, bound);
    }
    hosts.verify_against(&ctx.flatten());
    let mut vm = rut_vm::interp::Vm::builder()
        .program(Rc::new(prog))
        .limits(limits)
        .hosts(hosts)
        .build()
        .expect("vm");
    let trap = match vm.call::<_, ()>("main", ()) {
        Ok(_) => None,
        Err(t) => Some(t.name()),
    };
    (lines, trap, vm)
}

/// The demo-envelope lane over the case world: the same compile, plus
/// the AST dump JSON + IR render a `CompileOutput` carries (the dump tests).
fn compile_out(src: &str, module: &str) -> rut_compiler::CompileOutput {
    let combined = with_logger_use(src);
    // the recovering ENTRY is the recover choice — always a tree; the
    // dumps slice the Doc's own normalized text
    let p = rut_ast::parser::parse_with_recover(combined, &mut rut_ast::Interner::new());
    let diags = p.ast().errors().to_vec();
    let ast_json = rut_ast::AstPrinter::json_of(&p);
    if !diags.is_empty() {
        return rut_compiler::CompileOutput {
            diags,
            ast_json,
            ir_dump: String::new(),
        };
    }
    let compiled = compile(src, module);
    let ir_dump = compiled.ir_dump();
    rut_compiler::CompileOutput {
        diags: compiled.graph.diags,
        ast_json,
        ir_dump,
    }
}

/// The labeled text dump over the same normalized parse `compile_out` builds.
fn ast_text(src: &str) -> String {
    let combined = with_logger_use(src);
    let p = rut_ast::parser::parse_with_recover(combined, &mut rut_ast::Interner::new());
    rut_ast::AstPrinter::text_of(&p)
}

/// Compile a snippet with the logger use appended (the original spans of
/// `src` are preserved). The root DECLARES its uses structurally: the
/// case world's heads (`ink` — the libs the world mounts, `Logger`'s
/// use appended above included).
fn compile(src: &str, module: &str) -> rut_driver::Compiled {
    let combined = with_logger_use(src);
    let mut program = rut_driver::Bundle::builder().pkg(
        rut_driver::Pkg::builder(module, &combined)
            .manifest(rut_driver::Manifest::lib(module, &["ink"]))
            .build(),
    );
    let mounted = rut_driver::Bundle::parse(rut_ink::ZIP)
        .expect("a package crate's zip is the packer's own bytes");
    for p in mounted.pkgs() {
        program = program.pkg(p.clone());
    }
    program = program.root(module);
    let mut chain = rut_driver::Session::builder().bundle(program.build());
    for h in rut_ink::pkg(|_msg| {}).hosts {
        chain = chain.host(h);
    }
    chain.build().compile().expect("compile the case")
}

/// The bare world: one source pkg over the auto core — the
/// single-module diags the old `compile_module` lane answered (the
/// case world's helpers above mount the logger/case libs; these sites
/// assert the bare lane, and their sources have no `use` heads, so the
/// program check passes).
fn compile_bare(src: &str, module: &str) -> rut_driver::Compiled {
    rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module(module, src).build())
        .build()
        .compile()
        .expect("a bare single-module world composes")
}

#[test]
fn case1_hello_format() {
    let src = r#"
enum Flavor { Sweet, Sour }
function describe(f: Flavor) -> str {
    return when (f) {
        Flavor::Sweet -> "sweet",
        Flavor::Sour  -> "sour",
    };
}
offer function main() -> nil {
    let name = "rut";
    let n = 41 + 1;
    Logger::new("app").info(f"hi {name}! n={n} tab:\t");
    Logger::new("app").info(describe(Flavor::Sour));
}
"#;
    let (lines, trap, _) = run_case(src, 1_000_000);
    assert_eq!(trap, None);
    assert_eq!(lines, vec!["hi rut! n=42 tab:\t", "sour"]);
}

#[test]
fn case2_sharing() {
    // the by-reference law: every binding shares its cell —
    // `let q = p` aliases p, so writes through either are visible through
    // both. Sharing is pinned by the mutation probe; `==` on records is
    // now a compile error (pinned in crates/rut-driver/tests/eq_law.rs)
    let src = r#"
struct Point { x: f32; y: f32 }
offer function main() -> nil {
    let p = Point { x: 1, y: 2 };
    let q = p;
    p.x = 4;
    let r = p;
    r.x = 9;
    Logger::new("app").info(f"q.x={q.x} p.x={p.x} r.x={r.x}");
}
"#;
    let (lines, trap, _) = run_case(src, 1_000_000);
    assert_eq!(trap, None);
    assert_eq!(lines, vec!["q.x=9 p.x=9 r.x=9"]);
}

#[test]
fn case3b_opaque_downcast_nullable_laws() {
    // refval-round2: `opaque::downcast<T>(o) -> ?T` — the ALIAS handoff.
    // A match hands the box itself back (no tuple mint, no allocation):
    // the `?T` shares the box's inner cell, so writes through the
    // recovery are the source's, in both directions, through every
    // holder (the one-cell law). A prim payload reads the value copied
    // at `opaque(v)` construction. A mismatch is `nil` — the
    // zero-value-on-false tuple semantics is gone.
    let src = r#"
struct Point { x: i32; y: i32 }
function find(o: opaque) -> ?Point {
    return opaque::downcast<Point>(o);
}
offer function main() -> nil {
    let log = Logger::new("app");
    let pt = Point { x: 1, y: 2 };
    let b = opaque(pt);
    let p = opaque::downcast<Point>(b);
    let q = opaque::downcast<Point>(b);
    p!.x = 9;                      // through the recovery...
    q!.y = 7;                      // ...through a second holder...
    pt.y = 5;                      // ...and back the other way
    log.info(f"alias law: {pt.x} {pt.y} {p!.y} {q!.x}");
    // nil propagation: the mismatch flows through calls and guards
    let miss = find(opaque("nope"));
    log.info(f"miss is nil: {miss == nil}");
    if (p != nil) {
        log.info(f"guarded read: {p!.x}");
    }
}
"#;
    let (lines, trap, _) = run_case(src, 1_000_000);
    assert_eq!(trap, None);
    assert_eq!(
        lines,
        vec!["alias law: 9 5 5 9", "miss is nil: true", "guarded read: 9"]
    );
}

#[test]
fn case3c_opaque_downcast_prim_value_and_nil_trap() {
    // prim T: the VALUE (the bits copied at construction — reassigning
    // the source does not move the box's copy); wrong type -> nil; a
    // nil reaching a dereference is the NilDeref trap, never a silent
    // zero (the old `.0` zero-on-false is gone).
    let src = r#"
struct Point { x: i32; y: i32 }
offer function main() -> i32 {
    let n = 5;
    let b = opaque(n);
    n = 9;
    let v = opaque::downcast<i32>(b);
    if (v == nil) { return 1; }
    if (v! != 5) { return 2; }
    if (opaque::downcast<str>(b) != nil) { return 3; }
    let miss = opaque::downcast<Point>(opaque("s"));
    return miss!.x;
}
"#;
    let (lines, trap, _) = run_case(src, 1_000_000);
    assert_eq!(lines, Vec::<String>::new());
    assert_eq!(trap.as_deref(), Some("NilDeref"));
}

#[test]
fn case4_sieve() {
    let src = r#"
function sieve(limit: i32) -> [i32] {
    let marks: [u8] = [0; limit + 1];
    let primes: [i32] = [];
    for (let i = 2; i <= limit; i += 1) {
        if (marks[i] == 0u8) {
            primes.push(i);
            let m = i * i;
            while (m <= limit) {
                marks[m] = 1;
                m += i;
            }
        }
    }
    return primes;
}
offer function main() -> nil {
    let primes = sieve(100);
    Logger::new("app").info(f"{primes.len()} primes up to 100, last={primes[primes.len() - 1]}");
}
"#;
    let (lines, trap, _) = run_case(src, 10_000_000);
    assert_eq!(trap, None);
    assert_eq!(lines, vec!["25 primes up to 100, last=97"]);
}

#[test]
fn case5_when_exhaustive() {
    let src = r#"
enum Color { Red, Green, Blue }
function mix(a: Color, b: Color) -> str {
    return when (a) {
        Color::Red -> when (b) {
            Color::Red   -> "red+red",
            Color::Green -> "yellow",
            Color::Blue  -> "magenta",
        },
        Color::Green -> "greenish",
        Color::Blue  -> "blueish",
    };
}
offer function main() -> nil {
    Logger::new("app").info(mix(Color::Red, Color::Green));
    Logger::new("app").info(mix(Color::Blue, Color::Blue));
}
"#;
    let (lines, trap, _) = run_case(src, 1_000_000);
    assert_eq!(trap, None);
    assert_eq!(lines, vec!["yellow", "blueish"]);
}

#[test]
fn reassigned_interface_binding_dispatches_as_the_new_type() {
    // origin counting must re-derive at assignment: the
    // call after `w = B { .. }` answers 20 (B's member) — never 10, which
    // would mean A's statically-bound callee ran on a B
    let src = r#"
interface Get { function get(self) -> i32; }
struct A implement Get { v: i32 ;
 public function get(self) -> i32 { return 10; } }
struct B implement Get { v: i32 ;
 public function get(self) -> i32 { return 20; } }
offer function main() -> nil {
    let w: Get = A { v: 1 };
    Logger::new("app").info(f"first={w.get()}");
    w = B { v: 2 };
    Logger::new("app").info(f"second={w.get()}");
}
"#;
    let (lines, trap, _) = run_case(src, 1_000_000);
    assert_eq!(trap, None);
    assert_eq!(lines, vec!["first=10", "second=20"]);
}

#[test]
fn case6_interface_dispatch() {
    let src = r#"import { is_same_type } from "builtin";
interface Shape {
    function area(self) -> f32;
    function name(self) -> str;
}
// declared satisfaction: a Circle IS a Shape because its head NAMES
// the interface — the members live in its own body.
// The `[Shape]` element use is where each value satisfaction-boxes.
struct Circle implement Shape {
    r: f32;


    public function area(self) -> f32 { return 3.14159265f32 * self.r * self.r; }
    public function name(self) -> str { return "circle"; }
}
struct Square implement Shape {
    s: f32;


    public function area(self) -> f32 { return self.s * self.s; }
    public function name(self) -> str { return "square"; }
}
offer function main() -> nil {
    let shapes: [Shape] = [
        Circle { r: 1 },
        Square { s: 2 },
    ];
    for (let s of shapes) {
        Logger::new("app").info(f"{s.name()} area={s.area()}");
    }
    let c = Circle { r: 1 };
    Logger::new("app").info(f"c shape? {is_same_type<Circle, Shape>()}");
}
"#;
    let (lines, trap, _) = run_case(src, 1_000_000);
    assert_eq!(trap, None);
    assert_eq!(
        lines,
        vec!["circle area=3.1415927", "square area=4", "c shape? false"]
    );
}

#[test]
fn case7_closures_generics() {
    let src = r#"
function map<T, U>(v: [T], f: function(T) -> U) -> [U] {
    let out: [U] = [];
    for (let x of v) { out.push(f(x)); }
    return out;
}
offer function main() -> nil {
    let xs = [1, 2, 3, 4];
    let k = 10;
    let ys = map<i32, i32>(xs, (x) => x * k);
    Logger::new("app").info(f"{ys[0]} {ys[1]} {ys[2]} {ys[3]}");
}
"#;
    let (lines, trap, _) = run_case(src, 1_000_000);
    assert_eq!(trap, None);
    assert_eq!(lines, vec!["10 20 30 40"]);
}

#[test]
fn case8_fuel_traps_and_parks() {
    let src = r#"
offer function main() -> nil {
    let i = 0;
    while (true) {
        i += 1;
        if (i % 1000000 == 0) {
            Logger::new("app").info(f"tick {i}");
        }
    }
}
"#;
    // 10M fuel: bounded, resumable — the frame parks
    let (lines, trap, fuel_used) = run_case(src, 10_000_000);
    assert_eq!(trap.as_deref(), Some("OutOfFuel"));
    assert!(fuel_used >= 9_999_000, "fuel consumed: {fuel_used}");
    // whether a tick prints depends on ops/iteration; the CONTRACT is the
    // clean trap with the frame parked (no hang, no crash)
    assert!(lines.len() <= 10);
}

#[test]
fn overflow_traps_and_wrapping_escapes() {
    let src = r#"
offer function main() -> nil {
    let x = 2147483647;
    x = x.wrapping_add(1);   // wrapping: fine
    Logger::new("app").info(f"x={x}");
    let s = 1073741824;  // 1 << 30
    s = s.wrapping_shl(1);   // wrapping shl: bits shifted out are gone
    Logger::new("app").info(f"s={s}");
    s = s.wrapping_shl(1);   // same law
    Logger::new("app").info(f"s={s}");
    let u: u32 = 3221225472u32; // 0xC000_0000
    Logger::new("app").info(f"u={u.wrapping_shl(1)}");
    let y = 2147483647 + 1;  // trapping: overflow
    Logger::new("app").info(f"y={y}");
}
"#;
    let (lines, trap, _) = run_case(src, 1_000_000);
    assert_eq!(
        lines,
        vec!["x=-2147483648", "s=-2147483648", "s=0", "u=2147483648"]
    );
    assert_eq!(trap.as_deref(), Some("Overflow"));
}

#[test]
fn plain_shl_traps_when_bits_leave_the_width() {
    // `<<` traps; only `x.wrapping_shl(n)` wraps. This was
    // silently a RIGHT shift before BitOp::WrapShl existed.
    let src = r#"
offer function main() -> nil {
    Logger::new("app").info("before");
    let s = 1073741824 << 1;   // 1 << 31 does not fit i32
    Logger::new("app").info(f"after {s}");
}
"#;
    let (lines, trap, _) = run_case(src, 1_000_000);
    assert_eq!(lines, vec!["before"]);
    assert_eq!(trap.as_deref(), Some("Overflow"));
}

#[test]
fn shr_follows_signedness() {
    // `>>` is logical on unsigned (no sign-extension of the
    // top bit — u64's bit 63 is magnitude, not sign), arithmetic on signed.
    let src = r#"
offer function main() -> nil {
    let u: u64 = 0xFFFFFFFFFFFFFFFFu64;
    Logger::new("app").info(f"u={u >> 1}");
    let v: u32 = 0x80000000u32;
    Logger::new("app").info(f"v={v >> 31}");
    let s = -8 as i64;
    Logger::new("app").info(f"s={s >> 1}");
}
"#;
    let (lines, trap, _) = run_case(src, 1_000_000);
    assert_eq!(lines, vec!["u=9223372036854775807", "v=1", "s=-4"]);
    assert_eq!(trap, None);
}

#[test]
fn ne_on_primitives_is_not_eq() {
    // `!=` on numbers used to compile to `CmpOp::Eq` — silently the
    // opposite comparison. It flowed everywhere: `while (len % 64 != 56)`
    // never entered its body.
    let src = r#"
offer function main() -> nil {
    Logger::new("app").info(f"a={1 != 56}");
    Logger::new("app").info(f"b={1 == 56}");
    Logger::new("app").info(f"c={2 != 2}");
    if (3 != 4) { Logger::new("app").info("differs"); } else { Logger::new("app").info("equal"); }
    let m: [u8] = [];
    m.push(0x80);
    while (m.len() % 64 != 56) { m.push(0); }
    Logger::new("app").info(f"padded={m.len()}");
}
"#;
    let (lines, trap, _) = run_case(src, 1_000_000);
    assert_eq!(
        lines,
        vec!["a=true", "b=false", "c=false", "differs", "padded=56"]
    );
    assert_eq!(trap, None);
}

#[test]
fn bare_array_repeat_fill_with_a_value_reads_back() {
    // `[v; n]` — n slots of the repeat value. (The old `zeroed(n)` has no
    // generic shape: the repeat construction needs a VALUE, and a generic
    // `T` has none. The form used to emit ArrNew with a hardcoded ZERO
    // length — the argument was silently dropped, and the first
    // index-assign on it trapped out of bounds.)
    let src = r#"
offer function main() -> nil {
    let k: [u32] = [0; 4];
    Logger::new("app").info(f"a len={k.len()} k3={k[3]}");
    k[0] = 7;
    k[3] = 9;
    Logger::new("app").info(f"b k0={k[0]} k3={k[3]} len={k.len()}");
    let j: [u8] = [0; 3];
    j.push(1);
    Logger::new("app").info(f"c len={j.len()} j0={j[0]} j3={j[3]}");
    let e: [u32] = [0; 0];
    let b: [u32] = [];
    Logger::new("app").info(f"d {e.len()} {b.len()}");
}
"#;
    let (lines, trap, _) = run_case(src, 1_000_000);
    assert_eq!(
        lines,
        vec![
            "a len=4 k3=0",
            "b k0=7 k3=9 len=4",
            "c len=4 j0=0 j3=1",
            "d 0 0"
        ]
    );
    assert_eq!(trap, None);
}

#[test]
fn generic_static_receiver_resolves() {
    // `Bag<u32>::from(..)` parses as a Method over Path[Bag<u32>] — the
    // static-receiver route used to demand an EMPTY generics list, so the
    // callee fell through to expression-compile and died as `unknown name
    // Bag — module paths`, order-dependently. The explicit type argument
    // now reaches the static: it plays the annotation's role.
    let src = r#"
struct Bag<T> {
    items: [T];

    function from(items: [T]) -> Self { return Self { items: items }; }
    function at(self, i: i32) -> T { return self.items[i]; }
    function len(self) -> i32 { return self.items.len(); }
}
offer function main() -> nil {
    let a: Bag<u32> = Bag<u32>::from([1, 2, 3]);
    let b = Bag<u32>::from([4, 5]);
    let c = Bag<u8>::from([250, 251]);
    let d: Bag<u32> = Bag::from([6, 7]);   // bare form, annotation-driven
    Logger::new("app").info(f"a={a.at(0) + a.at(1) + a.at(2)} b={b.at(0)} c={c.at(1)} d={d.at(1)} n={d.len()}");
}
"#;
    let (lines, trap, _) = run_case(src, 1_000_000);
    assert_eq!(lines, vec!["a=6 b=4 c=251 d=7 n=2"]);
    assert_eq!(trap, None);
    // everywhere else, explicit generics on a static head stay a clear error
    // (the route engages on the path shape itself — a retired head spells
    // the same clear error)
    let bad = "offer function main() -> nil { let x = Option<i32>::some(5); Logger::new(\"app\").info(f\"{x.value}\"); }";
    let out = compile_out(bad, "main");
    // explicit generics on the retired head stay a clear error
    assert!(out.diags.iter().any(|d| d
        .msg
        .contains("generic type paths (`Option<..>::some`) are not supported")));
    // and the plain (non-generic) spelling is the head stage's own
    // answer — the annotation slot's exact cascade (`unknown type
    // `Option``), the head-only squiggle
    let unused =
        "offer function main() -> nil { let x = Option::some(5); Logger::new(\"app\").info(f\"{x}\"); }";
    let out = compile_out(unused, "main");
    assert!(out
        .diags
        .iter()
        .any(|d| d.msg.contains("unknown type `Option`")));
}

#[test]
fn heap_budget_traps_before_the_write() {
    // OutOfMemory leaves the heap byte-identical — a tiny
    // budget fails the array allocation cleanly. `[u8]` packs one byte
    // per element, so it takes 5M elements to exceed the 4 MB budget.
    let src = r#"
offer function main() -> nil {
    let v: [u8] = [0; 5000000];
    Logger::new("app").info("allocated");
}
"#;
    let (lines, trap, _) = run_case(src, 1_000_000);
    assert_eq!(lines, Vec::<String>::new());
    assert_eq!(trap.as_deref(), Some("OutOfMemory"));
}

#[test]
fn const_law_is_enforced() {
    // the shallow const law: a `const` binding's DIRECT reassign
    // refuses; writes through it stay legal (see const_law.rs)
    let src = r#"
offer function main() -> nil {
    const x = 1;
    x = 2;
}
"#;
    let out = compile(src, "main");
    assert!(
        out.graph
            .diags
            .iter()
            .any(|d| d.msg.contains("a `const` binding is not reassignable")),
        "want the const-law diag: {:?}",
        out.graph.diags
    );
    assert!(out.graph.program.is_none());
}

#[test]
fn when_exhaustiveness_is_enforced() {
    let src = r#"
enum Color { Red, Green, Blue }
offer function main() -> nil {
    Logger::new("app").info(when (Color::Red) { Color::Red -> "r" });
}
"#;
    let out = compile(src, "main");
    assert!(
        out.graph.diags.iter().any(|d| d.msg.contains("exhaustive")),
        "{:?}",
        out.graph.diags
    );
}

#[test]
fn option_eq_is_a_compile_error() {
    let src = r#"
offer function main() -> nil {
    let a = Option.some(1);
    Logger::new("app").info(f"{a == a}");
}
"#;
    let out = compile(src, "main");
    assert!(
        out.graph.diags.iter().any(|d| d.msg.contains("Option")),
        "{:?}",
        out.graph.diags
    );
}

#[test]
fn dump_is_labeled_and_spanned() {
    // the CLI text dump and the demo JSON tree render from one mapping:
    // labeled `field: value` lines, `- item` bullets, spans on every node,
    // and no display strings on the JSON wire
    let src = r#"enum Flavor { Sweet, Sour }
offer function main() -> nil { Logger::new("app").info(f"{1 + 1}"); }
"#;
    // the AST dumps ride CompileOutput (the demo envelope lane)
    let out = compile_out(src, "main");
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let text = ast_text(src);
    // v2 dump shapes: DFS-numbered ids (root Module @0, first item @1)
    // and EXACT item spans (the enum ends at its own `}`)
    assert!(text.contains("@0 Module [0,127)"), "root: {text}");
    assert!(text.contains("@1 Enum Flavor [0,27)"), "header: {text}");
    assert!(text.contains("vis: private"), "vis label: {text}");
    assert!(text.contains("- Sour"), "member bullet: {text}");
    let json = &out.ast_json;
    let root = serde_hint_parse(json);
    assert_eq!(root.kind, "Module");
    assert!(json.contains("\"span\":[0,27]"), "span on the wire: {json}");
    for banned in ["\"text\"", "\"label\"", "\"fields\"", "\"summary\""] {
        assert!(!json.contains(banned), "banned key {banned} on the wire");
    }
}

/// tiny structural probe: the root object's `kind` (no serde in this crate)
fn serde_hint_parse(json: &str) -> KindProbe {
    let i = json.find("\"kind\":\"").expect("kind key") + 8;
    let rest = &json[i..];
    let end = rest.find('"').unwrap();
    KindProbe {
        kind: rest[..end].to_string(),
    }
}
struct KindProbe {
    kind: String,
}

#[test]
fn if_else_chains_execute_both_arms() {
    // else-blocks and else-if chains were a stubbed statement ("expected a
    // statement") — the corpus never compiled them
    let src = r#"
function classify(n: i32) -> str {
    if (n == 0) {
        return "zero";
    } else if (n < 0) {
        return "negative";
    } else {
        return "positive";
    }
}
offer function main() -> nil {
    Logger::new("app").info(classify(0));
    Logger::new("app").info(classify(-3));
    Logger::new("app").info(classify(7));
    let late = 0;
    for (let i = 0; i < 4; i += 1) {
        if (i % 2 == 0) { late += 1; } else { late += 10; }
    }
    Logger::new("app").info(f"late={late}");
}
"#;
    let (lines, trap, _) = run_case(src, 1_000_000);
    assert_eq!(trap, None);
    assert_eq!(lines, vec!["zero", "negative", "positive", "late=22"]);
}

#[test]
fn shortcircuit_truth_table() {
    // && and || both miscompiled: the rhs value never reached the result
    // register (&& was always false; f||t was false too)
    let src = r#"
offer function main() -> nil {
    let t = true;
    let f = false;
    Logger::new("app").info(f"and: {t && t} {t && f} {f && t} {f && f}");
    Logger::new("app").info(f"or:  {t || t} {t || f} {f || t} {f || f}");
    let n = 6;
    if (n > 0 && n % 2 == 0) { Logger::new("app").info("even positive"); }
    if (n < 0 || n % 3 == 0) { Logger::new("app").info("div by 3 or negative"); }
}
"#;
    let (lines, trap, _) = run_case(src, 1_000_000);
    assert_eq!(trap, None);
    assert_eq!(
        lines,
        vec![
            "and: true false false false",
            "or:  true true true false",
            "even positive",
            "div by 3 or negative",
        ]
    );
}

#[test]
fn zero_param_struct_constructor_and_self_ty() {
    // zero-param struct methods panicked on params[0]; `Self` in signature
    // position was rejected at the call site
    let src = r#"
struct Counter {
    n: i32;

    function new() -> Self { return Self { n: 0 }; }
    function bump(self) -> nil { self.n += 1; }
    function count(self) -> i32 { return self.n; }
}
struct Wrapped {
    inner: Counter;

    function new() -> Self { return Self { inner: Counter::new() }; }
    function bump(self) -> nil { self.inner.bump(); }
    function count(self) -> i32 { return self.inner.count(); }
}
offer function main() -> nil {
    let c = Counter::new();
    c.bump();
    c.bump();
    Logger::new("app").info(f"count={c.count()}");
    let w = Wrapped::new();
    w.bump();
    Logger::new("app").info(f"wrapped={w.count()}");
}
"#;
    let (lines, trap, _) = run_case(src, 1_000_000);
    assert_eq!(trap, None);
    assert_eq!(lines, vec!["count=2", "wrapped=1"]);
}

#[test]
fn when_statement_block_arms() {
    // `when` as a statement with block bodies was rejected ("unsupported
    // expression in this build") — the statement form
    let src = r#"
enum Light { Green, Yellow, Red }
offer function main() -> nil {
    let dropped = 0;
    let kept = 0;
    for (let i = 0; i < 6; i += 1) {
        when (i % 3) {
            0       -> { dropped += 1; },
            1, 2    -> { kept += 1; },
            else    -> { kept += 100; },
        }
    }
    Logger::new("app").info(f"dropped={dropped} kept={kept}");
    when (Light::Red) {
        Light::Green  -> { Logger::new("app").info("go"); },
        Light::Yellow -> { Logger::new("app").info("brake"); },
        Light::Red    -> { Logger::new("app").info("stop"); },
    }
}
"#;
    let (lines, trap, _) = run_case(src, 1_000_000);
    assert_eq!(trap, None);
    assert_eq!(lines, vec!["dropped=2 kept=4", "stop"]);
}

#[test]
fn enum_singletons_survive_their_use_sites() {
    // EnumNew stored the immortal singleton slot WITHOUT taking an owned
    // reference — every frame teardown over-released, freeing the "immortal"
    // cell while the singleton map still pointed at it (heap corruption;
    // detected by case1's thread, locked here with many use sites)
    let src = r#"
enum Flavor { Sweet, Sour, Salty }
function describe(f: Flavor) -> str {
    return when (f) {
        Flavor::Sweet  -> "sweet",
        Flavor::Sour   -> "sour",
        Flavor::Salty  -> "salty",
    };
}
offer function main() -> nil {
    let hits = [describe(Flavor::Sweet), describe(Flavor::Sour), describe(Flavor::Salty)];
    Logger::new("app").info(hits[0]);
    Logger::new("app").info(hits[1]);
    Logger::new("app").info(hits[2]);
    for (let i = 0; i < 50; i += 1) {
        Logger::new("app").info(describe(when (i % 2) { 0 -> Flavor::Sweet, else -> Flavor::Salty }));
    }
}
"#;
    let (lines, trap, _) = run_case(src, 1_000_000);
    assert_eq!(trap, None);
    assert_eq!(lines[0], "sweet");
    assert_eq!(lines[1], "sour");
    assert_eq!(lines[2], "salty");
    assert_eq!(lines.len(), 53);
    assert!(lines[3..].iter().all(|l| l == "sweet" || l == "salty"));
}

// ---- the offer surface: host-callable fns, no main ----

fn offer_vm(src: &str) -> rut_vm::interp::Vm {
    let out = compile(src, "m");
    assert!(
        out.graph.diags.is_empty(),
        "unexpected diags:\n{}",
        rut_ast::lexer::diag::render_diags(src, &out.graph.diags)
    );
    let plan = out.host_plan().clone();
    let ctx = plan.context();
    let prog = out.graph.program.as_ref().expect("program").clone();
    let limits = rut_vm::interp::Limits {
        fuel: Some(1_000_000),
        heap_limit_bytes: Some(4 * 1024 * 1024),
    };
    // the compiled program carries ink's thunks (mount =
    // declare) — install them, sink discarded
    let mut hosts = rut_vm::interp::HostRegistry::new();
    plan.install_engine(&mut hosts);
    for h in rut_ink::pkg(|_msg| {}).hosts {
        let bound = plan.bind_pkg(h);
        hosts.install_host_pkg(&ctx, bound);
    }
    rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(prog))
        .limits(limits)
        .hosts(hosts)
        .build()
        .expect("vm")
}

#[test]
fn offer_fns_compile_without_main_and_cross_values() {
    // a module with entries and NO main compiles (entries are roots) and
    // the host drives it: opaque container in/out, primitives, bytes,
    // and tuples (the v1.1 error/presence convention) crossing back
    let src = r#"
struct Row { id: i32; }
struct Box { rows: [Row]; }

offer function make() -> opaque { let b: ?Box = Box { rows: [] }; return opaque(b); }
offer function put(c: opaque) -> u32 {
    let b = opaque::downcast<?Box>(c);
    b!!.rows.push(Row { id: 1 });
    return b!!.rows.len() as u32;
}
offer function echo_bytes(v: bytes) -> bytes { return v; }
offer function maybe(v: i32) -> (i32, bool) {
    return when (v > 0) { true -> (v, true), else -> (0, false) };
}
offer function checked(v: i32) -> (i32, str) {
    return when (v >= 0) { true -> (v, ""), else -> (0, "negative") };
}
"#;
    let mut vm = offer_vm(src);
    let c: rut_vm::OpaqueRef = vm.call("make", ()).unwrap();
    assert_eq!(vm.call::<_, u32>("put", (c.clone(),)).unwrap(), 1);
    assert_eq!(vm.call::<_, u32>("put", (c.clone(),)).unwrap(), 2);
    assert_eq!(
        vm.call::<_, Vec<u8>>("echo_bytes", (vec![1u8, 2, 250],))
            .unwrap(),
        vec![1, 2, 250]
    );
    assert_eq!(
        vm.call::<_, (i32, bool)>("maybe", (7i32,)).unwrap(),
        (7, true)
    );
    assert_eq!(
        vm.call::<_, (i32, bool)>("maybe", (-1i32,)).unwrap(),
        (0, false)
    );
    assert_eq!(
        vm.call::<_, (i32, String)>("checked", (3i32,)).unwrap(),
        (3, "".to_string())
    );
    assert_eq!(
        vm.call::<_, (i32, String)>("checked", (-3i32,)).unwrap(),
        (0, "negative".to_string())
    );
    // embedder mistakes are named traps, never silent zeros
    let err = vm.call::<_, (i32, bool)>("maybe", ("x",)).unwrap_err();
    assert!(err.msg.contains("argument"), "{}", err.msg);
}

#[test]
fn offer_crossing_rule_is_compile_time() {
    // the crossing rule: ONLY primitives, `str`, `nil`, `bytes`, `?T`
    // over those, anonymous tuples of crossable types, and `opaque`
    // cross. A named record never does — not even one whose every field
    // would cross (the row is named; the rule never recurses into it).
    // `[T]` of non-crossing types never did.
    let src = r#"
struct Row { id: i32; }
offer function bad_ret() -> [Row] { return []; }
"#;
    let out = compile(src, "m");
    assert!(
        out.graph
            .diags
            .iter()
            .any(|d| d.msg.contains("returns `Array<Row>`")),
        "{:?}",
        out.graph.diags
    );

    // a prim-field struct return rejects: the field types would cross
    // tuple-ish, but the row is named — `Point` used to slip through
    let src = r#"
struct Point { x: i32; y: i32 }
offer function get_point() -> Point { return Point { x: 1, y: 2 }; }
"#;
    let out = compile(src, "m");
    let combined = with_logger_use(src);
    let d = out
        .graph
        .diags
        .iter()
        .find(|d| d.msg.contains("returns `Point`"))
        .expect("the named-record return rejects");
    // span'd source diagnostic: the span starts at the return type's
    // spelling (the parser's type-node span carries one trailing token
    // char, the start is the pin)
    assert_eq!(
        &combined[d.span.lo as usize..d.span.lo as usize + 5],
        "Point"
    );

    // and the parameter side rejects the same way
    let src = r#"
struct Point { x: i32; y: i32 }
offer function put_point(p: Point) -> nil { }
"#;
    let out = compile(src, "m");
    let combined = with_logger_use(src);
    let d = out
        .graph
        .diags
        .iter()
        .find(|d| d.msg.contains("parameter `p` is `Point`"))
        .expect("the named-record param rejects");
    // the span starts at the parameter's spelling, naming it and its type
    assert_eq!(
        &combined[d.span.lo as usize..d.span.lo as usize + 8],
        "p: Point"
    );

    // an anonymous tuple carrying a named record rejects too: the
    // recursion descends and the record's row answers
    let src = r#"
struct Row { id: i32; }
offer function pair() -> (Row, i32) { return (Row { id: 1 }, 2); }
"#;
    let out = compile(src, "m");
    assert!(
        out.graph
            .diags
            .iter()
            .any(|d| d.msg.contains("returns `(Row, i32)`")),
        "{:?}",
        out.graph.diags
    );

    // `[u8]` is a mutable sequence, not the binary type: it does not
    // cross — `bytes` is what does
    let src = r#"
offer function old_buffer(v: [u8]) -> [u8] { return v; }
"#;
    let out = compile(src, "m");
    assert!(
        out.graph
            .diags
            .iter()
            .any(|d| d.msg.contains("parameter `v` is `Array<u8>`")),
        "{:?}",
        out.graph.diags
    );

    let src = r#"
offer function generic<T>(v: T) -> T { return v; }
"#;
    let out = compile(src, "m");
    assert!(
        out.graph
            .diags
            .iter()
            .any(|d| d.msg.contains("cannot be generic")),
        "{:?}",
        out.graph.diags
    );
}

#[test]
fn anonymous_tuples_still_cross_the_digest_shape() {
    // the lanes the tightening must not close: anonymous tuples of
    // crossable types cross field-by-field (02-digest rides `(bytes,
    // str)`), `?T` over crossable, plain prims, `bytes`, `opaque` —
    // every one of these compiles clean
    let cases = [
        "offer function pair(data: bytes) -> (bytes, str) { return (data, \"\"); }",
        "offer function opt_pair(i: i32) -> (i32, ?str) { return (i, nil); }",
        "offer function mixed(i: i32) -> (i32, str, ?bytes) { return (i, \"\", nil); }",
        "offer function opt() -> ?str { return nil; }",
        "offer function prims(i: i64, f: f64, ok: bool) -> i64 { return i; }",
        "offer function buf(v: bytes) -> bytes { return v; }",
        "offer function box_(o: opaque) -> opaque { return o; }",
    ];
    for src in cases {
        let out = compile(src, "m");
        assert!(
            out.graph.diags.is_empty(),
            "`{src}` must keep crossing:\n{:?}",
            out.graph.diags.iter().map(|d| &d.msg).collect::<Vec<_>>()
        );
        assert!(out.graph.program.is_some(), "`{src}` produces a binary");
    }
}

#[test]
fn bytes_are_an_immutable_primitive() {
    // bytes is the immutable binary primitive. Construction via
    // bytes(n)/bytes::from(..), a `[u8]` builder freezes into one, and ==
    // compares content. `[u8]` is a mutable sequence, not the binary type.
    let src = r#"
import { decode_utf8, encode_utf8 } from "builtin";
offer function main() -> nil {
    let z = bytes(3);
    Logger::new("app").info(f"z={z.len()}");
    let a = bytes::from([1, 2, 3]);
    let b = bytes::from([1, 2, 3]);
    Logger::new("app").info(f"a={a.len()} eq={a == b} ne={a != z}");
    let buf: [u8] = [];
    buf.push(9);
    buf.push(8);
    let f = bytes::from(buf);
    Logger::new("app").info(f"f={f.len()} f0={f[0]} f1={f[1]}");
    let enc = encode_utf8("rut");
    let (dec, derr) = decode_utf8(enc);
    Logger::new("app").info(f"enc={enc.len()} dec={dec!}");
    let sum: u8 = 0u8;
    for (let x of a) { sum = sum + x; }
    Logger::new("app").info(f"sum={sum}");
}
"#;
    let (lines, trap, _) = run_case(src, 1_000_000);
    assert_eq!(trap, None);
    assert_eq!(
        lines,
        vec![
            "z=3",
            "a=3 eq=true ne=true",
            "f=2 f0=9 f1=8",
            "enc=3 dec=rut",
            "sum=6"
        ]
    );
}

#[test]
fn bytes_index_out_of_bounds_traps() {
    let src = r#"
offer function main() -> nil {
    let a = bytes::from([1]);
    Logger::new("app").info(f"{a[5]}");
}
"#;
    let (_, trap, _) = run_case(src, 1_000_000);
    assert_eq!(trap.as_deref(), Some("IndexOutOfBounds"));
}

#[test]
fn str_index_ascii_and_utf8_and_for_of_array() {
    // `str` is a `char` sequence: the ASCII fast path makes `s[i]`/`for..of`
    // O(1), while a non-ASCII string still decodes the UTF-8 prefix. The
    // `for..of` over the fixed `[T]` also exercises the hoisted length.
    let src = r#"
offer function main() -> nil {
    let a = "ACGT";
    let u = "héllo";
    let k = 0;
    for (let c of u) { k += 1; }
    Logger::new("app").info(f"{a[0]}{a[3]}{u[1]} {k}");
    let xs = [10, 20, 30];
    let s = 0;
    for (let x of xs) { s += x; }
    Logger::new("app").info(f"s={s}");
}
"#;
    let (lines, trap, _) = run_case(src, 1_000_000);
    assert_eq!(trap, None);
    assert_eq!(lines, vec!["ATé 5", "s=60"]);
}

#[test]
fn str_index_out_of_bounds_traps() {
    let src = r#"
offer function main() -> nil {
    let a = "ACGT";
    Logger::new("app").info(f"{a[9]}");
}
"#;
    let (_, trap, _) = run_case(src, 1_000_000);
    assert_eq!(trap.as_deref(), Some("IndexOutOfBounds"));
}

#[test]
fn plain_pub_stays_unrestricted() {
    // `pub` is use-visibility for rut modules, NOT
    // the host surface: a Stack crosses fine between rut fns
    let src = r#"
struct Row { id: i32; }
export struct Stack {
    items: [Row];                // unannotated member = module-private


    function new() -> Self { return Self { items: [] }; }
    function push(self, id: i32) -> nil { self.items.push(Row { id: id }); }
    public function len(self) -> i32 { return self.items.len(); }
}
export function drain(s: Stack) -> i32 { return s.len(); }
offer function main() -> nil {
    let st = Stack::new();
    st.push(1);
    Logger::new("app").info(f"drained {drain(st)}");
}
"#;
    let (lines, trap, _) = run_case(src, 1_000_000);
    assert_eq!(trap, None);
    assert_eq!(lines, vec!["drained 1"]);
}

#[test]
fn member_pub_scopes_compile_and_run() {
    // the pub scopes apply to struct members —
    // parsing, the AST dump label, and the compiled call path
    let src = r#"
export struct Gauge {
    n: i32;                        // unannotated = module-private
    public w: i32;                    // public field


    public function new() -> Self { return Self { n: 0, w: 3 }; }
    public(pkg) function bump(self) -> nil { self.n += self.w; }
    function raw(self) -> i32 { return self.n; }
    function secret(self) -> i32 { return self.n * 100; }
}
offer function main() -> nil {
    let g = Gauge::new();
    g.bump();
    g.bump();
    Logger::new("app").info(f"gauge={g.raw()} secret={g.secret()} w={g.w}");
}
"#;
    // the dump labels member visibility (annotated members only) —
    // the AST dumps ride CompileOutput (the demo envelope lane)
    let out = compile_out(src, "main");
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let text = ast_text(src);
    assert!(
        text.contains("vis: public(pkg)"),
        "member vis label: {}",
        text
    );
    assert!(
        !text.contains("vis: private\n      name: n"),
        "unannotated stays quiet: {}",
        text
    );
    let (lines, trap, _) = run_case(src, 1_000_000);
    assert_eq!(trap, None);
    assert_eq!(lines, vec!["gauge=6 secret=600 w=3"]);
}

#[test]
fn recursive_struct_tree_runs() {
    // recursive shapes are legal; v1.1 spells
    // the recursive edge as a pointer (`left: *Node`, nil = leaf). They
    // used to fail at resolve (`unknown type Node`) because the record was
    // registered only after its fields resolved, and the layout pass
    // inlined field payloads (infinite recursion). Fields are registered
    // first and laid out as handle slots.
    let src = r#"
struct Node {
    value: i32,
    left: ?Node,
    right: ?Node,
}
function make(depth: i32, v: i32) -> Node {
    if (depth <= 0) {
        return Node { value: v, left: nil, right: nil };
    }
    let l = make(depth - 1, v * 2);
    let r = make(depth - 1, v * 2 + 1);
    return Node { value: v, left: l, right: r };
}
function count(n: Node) -> i32 {
    let c = 1;
    if (n.left != nil) { c += count(n.left!); }
    if (n.right != nil) { c += count(n.right!); }
    return c;
}
offer function main() -> nil {
    Logger::new("app").info(f"CHECKSUM {count(make(10, 1))}");
}
"#;
    let (lines, trap, _) = run_case(src, 5_000_000);
    assert_eq!(trap, None);
    assert_eq!(lines, vec!["CHECKSUM 2047"]);
}

#[test]
fn forward_and_mutually_recursive_types_resolve() {
    // `Early` names `Later` before it is declared; `Later` names `Early`
    // back. Declaration order must not matter.
    let src = r#"
struct Early {
    later: Later,
    tag: i32,
}
struct Later {
    back: ?Early,
    x: i32,
}
function make_early() -> Early {
    return Early { later: Later { back: nil, x: 7 }, tag: 1 };
}
offer function main() -> nil {
    let e = make_early();
    Logger::new("app").info(f"tag={e.tag} x={e.later.x}");
}
"#;
    let (lines, trap, _) = run_case(src, 1_000_000);
    assert_eq!(trap, None);
    assert_eq!(lines, vec!["tag=1 x=7"]);
}

#[test]
fn recursive_struct_field_resolves_and_runs() {
    // The struct form of a self-referential field (a handle slot, so
    // pointer-sized) — `demo/src/examples/node-cycle/main.rut`'s shape.
    let src = r#"
struct Node {
    v: i32 = 0;
    next: ?Node = nil;


    function new() -> Self { return Self {}; }
    function val(self) -> i32 { return self.v; }
}
offer function main() -> nil {
    let a = Node::new();
    Logger::new("app").info(f"v={a.val()} has_next={a.next != nil}");
}
"#;
    let (lines, trap, _) = run_case(src, 1_000_000);
    assert_eq!(trap, None);
    assert_eq!(lines, vec!["v=0 has_next=false"]);
}

#[test]
fn generic_box_over_array_runs() {
    // a generic struct over the growable heap array `[T]`, monomorphized
    // for i32: the box owns its `[T]`, pushes grow in place, and the
    // fused `v[i]` load yields `T` (no pointer-array backing, no `!`).
    let src = r#"
struct Box2<T> {
    items: [T];


    function new() -> Self { return Self { items: [] }; }
    function len(self) -> i32 { return self.items.len(); }
    function add(self, v: T) -> nil { self.items.push(v); }
    function get(self, i: i32) -> T { return self.items[i]; }
    // v1.1: pop returns the value; an empty pop is the caller's contract
    // breach (guard with `len()`), not an error value
    function pop(self) -> T { return self.items.pop(); }
}
offer function main() -> nil {
    let v: Box2<i32> = Box2::new();
    v.add(10);
    v.add(20);
    v.add(30);
    v.add(40);
    v.add(50);
    Logger::new("app").info(f"{v.len()} {v.get(0)} {v.get(4)} {v.get(2)}");
    let p = v.pop();
    Logger::new("app").info(f"{v.len()} {p}");
}
"#;
    let (lines, trap, _) = run_case(src, 2_000_000);
    assert_eq!(trap, None);
    assert_eq!(lines, vec!["5 10 50 30", "4 50"]);
}

#[test]
fn array_slice_syntax_runs() {
    // `[T]` is the one sequence; `v[i]`, `v[i] = x`, and `for (x of v)`
    // all lower onto the builtin array cell
    let src = r#"
offer function main() -> nil {
    let v: [i32] = [];
    v.push(1); v.push(2); v.push(3);
    v[0] = 10;
    let sum = 0;
    for (let x of v) { sum += x; }
    let w: [i32] = [7, 8];
    let z: [u8] = [0; 3];
    Logger::new("app").info(f"{v[0]} {v.len()} {sum} {w[1]} {z.len()}");
}
"#;
    let (lines, trap, _) = run_case(src, 1_000_000);
    assert_eq!(trap, None);
    assert_eq!(lines, vec!["10 3 15 8 3"]);
}

#[test]
fn array_grow_via_module_loader_runs() {
    // a consumer over the mounted world grows a builtin `[T]` in place
    // (push/pop) and runs — ink rides the same mount (with its host
    // rows).
    // the full std shape (not just core): the load-time contract
    // requires mount ↔ bindings to agree
    let mut program = rut_driver::Bundle::builder();
    for p in case_world() {
        program = program.pkg(p); // ink — from the tree
    }
    program = program.pkg(
        rut_driver::Pkg::builder(
            "app_main",
            r#"
import { Logger } from "ink";
offer function main() -> nil {
    let v: [i32] = [];
    v.push(10);
    v.push(20);
    v.push(30);
    let top = v.pop();
    Logger::new("app").info(f"{v.len()} {top}");
}
"#,
        )
        // the root declares the heads it names (the nameability law —
        // mounted-but-undeclared is D5)
        .manifest(rut_driver::Manifest::lib("app_main", &["ink"]))
        .build(),
    );
    let program = program.root("app_main").build();
    let out = rut_driver::Session::builder()
        .bundle(program)
        .build()
        .compile()
        .expect("compile the walk");
    assert!(
        out.graph.diags.is_empty(),
        "diags: {:?}",
        out.graph.diags.iter().map(|d| &d.msg).collect::<Vec<_>>()
    );
    let plan = out.host_plan().clone();
    let ctx = plan.context();
    let prog = out.graph.program.expect("program");

    let lines: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let sink = lines.clone();
    let limits = rut_vm::interp::Limits {
        fuel: Some(2_000_000),
        heap_limit_bytes: Some(4 * 1024 * 1024),
    };
    let mut hosts = rut_vm::interp::HostRegistry::new();
    plan.install_engine(&mut hosts);
    for h in rut_ink::pkg(move |msg| sink.borrow_mut().push(msg.to_string())).hosts {
        let bound = plan.bind_pkg(h);
        hosts.install_host_pkg(&ctx, bound);
    }
    hosts.verify_against(&ctx.flatten()); // the load-time contract
    let mut vm = rut_vm::interp::Vm::builder()
        .program(Rc::new(prog))
        .limits(limits)
        .hosts(hosts)
        .build()
        .expect("vm");
    let trap = vm.call::<_, ()>("main", ()).err().map(|t| t.name());
    assert_eq!(trap, None);
    assert_eq!(*lines.borrow(), vec!["2 30"]);
}

#[test]
fn std_collection_via_module_loader_runs() {
    // a consumer over the mounted world uses the builtin `[str]` sequence
    // (`str::join` reads it directly), so this exercises the rut-source
    // module loader end to end
    let mut program = rut_driver::Bundle::builder();
    for p in case_world() {
        program = program.pkg(p); // ink — from the tree
    }
    program = program.pkg(
        rut_driver::Pkg::builder(
            "app_main",
            r#"
import { Logger } from "ink";
offer function main() -> nil {
    let v: [str] = [];
    v.push("hello");
    v.push(" ");
    v.push("world");
    let s = str::join(v);
    Logger::new("app").info(f"{s.len()} {s}");
}
"#,
        )
        // the root declares the heads it names (the nameability law —
        // mounted-but-undeclared is D5; core rides free)
        .manifest(rut_driver::Manifest::lib("app_main", &["ink"]))
        .build(),
    );
    let program = program.root("app_main").build();
    let out = rut_driver::Session::builder()
        .bundle(program)
        .build()
        .compile()
        .expect("compile the walk");
    assert!(
        out.graph.diags.is_empty(),
        "diags: {:?}",
        out.graph.diags.iter().map(|d| &d.msg).collect::<Vec<_>>()
    );
    let plan = out.host_plan().clone();
    let ctx = plan.context();
    let prog = out.graph.program.expect("program");

    let lines: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let sink = lines.clone();
    let limits = rut_vm::interp::Limits {
        fuel: Some(4_000_000),
        heap_limit_bytes: Some(4 * 1024 * 1024),
    };
    let mut hosts = rut_vm::interp::HostRegistry::new();
    plan.install_engine(&mut hosts);
    for h in rut_ink::pkg(move |msg| sink.borrow_mut().push(msg.to_string())).hosts {
        let bound = plan.bind_pkg(h);
        hosts.install_host_pkg(&ctx, bound);
    }
    hosts.verify_against(&ctx.flatten()); // the load-time contract
    let mut vm = rut_vm::interp::Vm::builder()
        .program(Rc::new(prog))
        .limits(limits)
        .hosts(hosts)
        .build()
        .expect("vm");
    let trap = vm.call::<_, ()>("main", ()).err().map(|t| t.name());
    assert_eq!(trap, None);
    assert_eq!(*lines.borrow(), vec!["11 hello world"]);
}

#[test]
fn fstring_single_part_needs_no_concat() {
    // `f"{s}"` is the identity on a string — the LIR elides the
    // one-argument `Concat` this used to emit; the
    // observable result is unchanged.
    let src = r#"
offer function main() {
    let s = "abc";
    let t = f"{s}";
    let c = "x";
    let u = f"{c}";
    Logger::new("app").info(f"{t} {u} {t.len()}");
}
"#;
    let (lines, trap, _) = run_case(src, 1_000_000);
    assert_eq!(trap, None);
    assert_eq!(lines, vec!["abc x 3"]);
}

#[test]
fn fstring_accumulator_appends_in_place() {
    // `s = f"{s}..."` lowers to `Concat([s, ..]) -> s` (dst == args[0]), so
    // the VM appends into the uniquely-owned cell — amortized growth, not a
    // copy of the whole prefix each step. Correctness must hold for the
    // bail cases (alias in a later part, different target) too.
    let src = r#"
offer function main() -> nil {
    let s = "";
    let i = 0;
    while (i < 1000) { s = f"{s}ab"; i += 1; }
    let a = "a";
    a = f"{a}{a}";
    let base = "x";
    let b = f"{base}y";
    let n = "";
    let k = 0;
    while (k < 5) { n = f"{n}{k},"; k += 1; }
    Logger::new("app").info(f"{s.len()} {a} {b} {base} {n}");
}
"#;
    let (lines, trap, _) = run_case(src, 4_000_000);
    assert_eq!(trap, None);
    assert_eq!(lines, vec!["2000 aa xy x 0,1,2,3,4,"]);
}

#[test]
fn fstring_accumulator_is_linear_at_100k() {
    // THE 100k accumulator pin: `out = f"{out}{t}"` appends a short str in
    // a loop and must complete inside the harness's fuel + 4 MiB heap
    // budgets while staying FAST — the in-place append (dst == args[0],
    // rc == 1, geometric growth) runs this in milliseconds, while the copy
    // path would copy the whole prefix every step (≈ 10^10 octets
    // cumulative — minutes, not ms). The budgets bound the linear path's
    // own envelope (fuel O(n), live heap O(n)); the shape test below is
    // the deterministic linearity discriminator.
    let src = r#"
offer function main() -> nil {
    let out = "";
    let t = "xy";
    let i = 0;
    while (i < 100000) {
        out = f"{out}{t}";
        i += 1;
    }
    Logger::new("app").info(f"{out.len()}");
}
"#;
    let (lines, trap, _) = run_case(src, 8_000_000);
    assert_eq!(trap, None);
    assert_eq!(lines, vec!["200000"]);
}

#[test]
fn fstring_accumulator_concat_lowers_with_dst_as_first_arg() {
    // the DETERMINISTIC linearity pin. Budgets alone cannot catch the
    // quadratic path: fuel is one per OP (both lowerings run the same op
    // count per step) and the heap budget refunds at cell death (both
    // paths peak at ≈ 2× the final size LIVE). The discriminator is the
    // lowering's SHAPE: `out = f"{out}{t}"` must emit `Concat` with
    // `dst == argv[0]` — the runtime in-place append's precondition —
    // which `compile_fstr_into` arranges by reusing the accumulator's own
    // register as the destination. A fresh-dst regression (copy the
    // prefix every step) fails THIS test, not just the wall clock.
    let src = r#"
offer function main() -> nil {
    let out = "";
    let t = "xy";
    let i = 0;
    while (i < 4) { out = f"{out}{t}"; i += 1; }
}
"#;
    let out = compile(src, "main");
    let combined = with_logger_use(src);
    assert!(
        out.graph.diags.is_empty(),
        "unexpected diags:\n{}",
        rut_ast::lexer::diag::render_diags(&combined, &out.graph.diags)
    );
    let prog = out.graph.program.as_ref().expect("program").clone();
    let (_, main_fid) = prog
        .offers
        .iter()
        .find(|(id, _)| id.as_ref() == "main")
        .expect("main offer function");
    let f = &prog.funcs[*main_fid as usize];
    let in_place = f.code().iter().any(|op| match op {
        Op::CallNat {
            nat: Nat::Concat,
            argv_off,
            argc,
            dst,
            ..
        } if *argc >= 2 => f
            .as_rut()
            .is_some_and(|r| r.argv.get(*argv_off as usize) == Some(dst)),
        _ => false,
    });
    assert!(
        in_place,
        "the f-string accumulator must lower to Concat with dst == argv[0] \
         (the in-place append precondition); a fresh dst makes every step \
         copy the whole prefix — quadratic"
    );
}

#[test]
fn decode_at_100k_stays_in_budget() {
    // decode at 100k inside the fuel budget: the strict decode is ONE
    // host op (`Op::DecodeUtf8` — the inline walker that rode the
    // in-place Concat chain retired with the `bytes.decode` member),
    // so the ≈40-ops-per-octet budget the old lowering needed is now
    // trivially met. Correctness: every octet survives.
    let src = r#"
import { decode_utf8 } from "builtin";
offer function main() -> nil {
    let b: [u8] = [0; 100000];
    let i = 0;
    while (i < 100000) { b[i] = (65 + i % 26) as u8; i += 1; }
    let (out, e) = decode_utf8(bytes::from(b));
    if (e != nil) { Logger::new("app").info(f"err={e!}"); return; }
    Logger::new("app").info(f"{out!.len()}");
}
"#;
    let (lines, trap, _) = run_case(src, 24_000_000);
    assert_eq!(trap, None);
    assert_eq!(lines, vec!["100000"]);
}

#[test]
fn fstring_accumulator_with_alias_stays_correct_on_the_slow_path() {
    // the rc == 1 law is the pin's other edge: `alias` shares the cell, so
    // the accumulator's cell is NOT uniquely owned and the guard must keep
    // excluding it from the in-place append. Correctness is the assertion —
    // the alias keeps the pre-loop text while `out` grows past it.
    let src = r#"
offer function main() -> nil {
    let out = "head";
    let alias = out;
    let t = "xy";
    let i = 0;
    while (i < 100000) {
        out = f"{out}{t}";
        i += 1;
    }
    Logger::new("app").info(f"{out.len()} {alias.len()}");
}
"#;
    let (lines, trap, _) = run_case(src, 8_000_000);
    assert_eq!(trap, None);
    assert_eq!(lines, vec!["200004 4"]);
}

#[test]
fn str_join_and_array_run() {
    // the `str::join([str])` type-method reads a builtin `[str]` directly
    let src = r#"
offer function main() -> nil {
    let v: [str] = [];
    v.push("x"); v.push("y"); v.push("z");
    let e: [str] = [];
    Logger::new("app").info(f"{str::join(v)} {str::join(e).len()}");
}
"#;
    let (lines, trap, _) = run_case(src, 1_000_000);
    assert_eq!(trap, None);
    assert_eq!(lines, vec!["xyz 0"]);
}

#[test]
fn as_casts_truncate_like_c_and_rust() {
    // `expr as T`: conversions never trap. int→int keeps
    // the target's low bits (signed targets sign-extend), float→int
    // truncates toward zero and saturates at the bounds (NaN -> 0). The
    // cast binds tighter than `*` (Rust placement) and chains left.
    let src = r#"
import { Logger } from "ink";
offer function main() -> nil {
    let a = 300 as u8;
    let b = -1 as u8;
    let c = 4294967295u32 as i32;
    let d = 2.9 as i32;
    let e = 1.0e300f64 as i32;
    let f = (0.0 / 0.0) as i32;
    let g = -300 as u8;
    let h = 2u8 * 300 as u8;
    let i = 300 as u8 as i32;
    let j = -2.9 as i32;
    let k = 1.0e300f64 as u8;
    Logger::new("app").info(f"{a} {b} {c} {d} {e} {f} {g} {h} {i} {j} {k}");
}
"#;
    let (lines, trap, _) = run_case(src, 1_000_000);
    assert_eq!(trap, None);
    assert_eq!(lines, vec!["44 255 -1 2 2147483647 0 212 88 44 -2 255"]);

    // the cast RHS is restricted to the numeric primitives at the parse
    // level — anything else leaves `as` unmatched, so `1 as str` is a
    // syntax error
    let bad = "offer function main() -> nil { let x = 1 as str; }";
    let out = compile_bare(bad, "main");
    assert!(out.graph.diags.iter().any(|d| d.msg.contains("expected")));
}

#[test]
fn unsuffixed_int_literals_must_fit_i32() {
    // bidirectional inference absorbs an unsuffixed literal
    // only while it fits the `i32` default — past it the literal must
    // declare its width, even in a `u64` position, so a dropped or
    // doubled digit can't masquerade as a constant
    let ok = "offer function main() -> nil { let x: u64 = 5; let y = 2147483647; }";
    let out = compile_bare(ok, "main");
    assert!(
        out.graph.diags.is_empty(),
        "diags: {:?}",
        out.graph.diags.iter().map(|d| &d.msg).collect::<Vec<_>>()
    );

    let in_u64_ctx = "offer function main() -> nil { let x: u64 = 13503953896175478587; }";
    let out = compile_bare(in_u64_ctx, "main");
    assert!(out
        .graph
        .diags
        .iter()
        .any(|d| d.msg.contains("exceeds the `i32` default") && d.msg.contains("u64")));

    let no_ctx = "offer function main() -> nil { let x = 99999999999; }";
    let out = compile_bare(no_ctx, "main");
    assert!(out
        .graph
        .diags
        .iter()
        .any(|d| d.msg.contains("exceeds the `i32` default")));

    let fixed = "offer function main() -> nil { let x: u64 = 13503953896175478587u64; }";
    let out = compile_bare(fixed, "main");
    assert!(
        out.graph.diags.is_empty(),
        "diags: {:?}",
        out.graph.diags.iter().map(|d| &d.msg).collect::<Vec<_>>()
    );

    // floats: magnitude is the trigger, precision is not
    let float_ok = "offer function main() -> nil { let x: f64 = 0.1; }";
    let out = compile_bare(float_ok, "main");
    assert!(out.graph.diags.is_empty());

    let float_bad = "offer function main() -> nil { let x: f64 = 1.0e300; }";
    let out = compile_bare(float_bad, "main");
    assert!(out
        .graph
        .diags
        .iter()
        .any(|d| d.msg.contains("exceeds the `f32` default")));

    let float_fixed = "offer function main() -> nil { let x: f64 = 1.0e300f64; }";
    let out = compile_bare(float_fixed, "main");
    assert!(out.graph.diags.is_empty());
}

#[test]
fn primitive_numeric_methods_run() {
    // core's integer primitive methods (ambient by kind on the
    // primitives, compiler-lowered) + the float primitives' own
    // ambient math members (`2.0f64.sqrt()` is the f64 row — the
    // width is the receiver's), and the constants are core's math
    // module consts (`use builtin::math::{ PI }`).
    let src = r#"
import { math } from "builtin";
offer function main() -> nil {
    let log = Logger::new("app");
    // i32 wrapping
    log.info(f"{2147483647.wrapping_add(1)} {(-2147483647 - 1).wrapping_sub(1)} {65536.wrapping_mul(65536)}");
    // i32 saturating
    log.info(f"{2147483647.saturating_add(1)} {(-2147483647 - 1).saturating_sub(1)} {65536.saturating_mul(65536)} {(-65536).saturating_mul(65536)}");
    // i32 checked -> (value, ok) — the v1.1 tuple convention
    let a = 2147483647.checked_add(1);
    let b = 1.checked_add(2);
    let c = 65536.checked_mul(65536);
    let d = (-65536).checked_mul(65536);
    log.info(f"{a.1} {b.1} {b.0} {c.1} {d.1}");
    log.info(f"{a.0} {c.0}");
    // u8 edges
    let u: u8 = 255;
    let z: u8 = 0;
    let cu = u.checked_add(1u8);
    let cs = z.checked_sub(1u8);
    log.info(f"{u.wrapping_add(1u8)} {u.saturating_add(1u8)} {cu.1}");
    log.info(f"{z.wrapping_sub(1u8)} {z.saturating_sub(1u8)} {cs.1}");
    // i8 edges
    let lo: i8 = -127 - 1;
    let hi: i8 = 127;
    log.info(f"{hi.wrapping_add(1i8)} {hi.saturating_add(1i8)} {lo.wrapping_sub(1i8)} {lo.saturating_sub(1i8)}");
    // u64 edge
    let w: u64 = 18446744073709551615u64;
    let cw = w.checked_add(1u64);
    log.info(f"{w.wrapping_add(1u64)} {w.saturating_add(1u64)} {cw.1}");
    // wrapping shift
    log.info(f"{1073741824.wrapping_shl(1)}");
    // float members (the ambient surface, f64 rows) + constants
    log.info(f"{(-2.5f64).abs()} {1.0f64.min(2.0)} {1.0f64.max(2.0)} {(-3.5f64).signum()} {0.0f64.signum()} {4.5f64.signum()}");
    log.info(f"{2.0f64.sqrt()} {math::PI}");
}
"#;
    let (lines, trap, _) = run_case(src, 2_000_000);
    assert_eq!(trap, None);
    assert_eq!(
        lines,
        vec![
            "-2147483648 2147483647 0",
            "2147483647 -2147483648 2147483647 -2147483648",
            "false true 3 false false",
            "-2147483648 0",
            "0 255 false",
            "255 0 false",
            "-128 127 127 -128",
            "0 18446744073709551615 false",
            "-2147483648",
            "2.5 1 2 -1 0 1",
            "1.4142135623730951 3.141592653589793",
        ]
    );
}

#[test]
fn float_member_surface_runs() {
    // the float primitives' own ambient member surface (compiler-
    // lowered to the per-width `Nat` rows): `x.sqrt()` — the width is
    // the receiver's, no `use`, no package. The `atan2` receiver is
    // the `y` of `atan2(y, x)`; `fma` is `mul_add`; `signum` keeps the
    // JS `Math.sign` law (±0 stay 0, NaN passes through).
    let src = r#"
import { NAN } from "builtin";
offer function main() -> nil {
    let log = Logger::new("f64");
    // the unary libm rows
    log.info(f"{4.0f64.sqrt()} {2.7f64.floor()} {2.2f64.ceil()} {2.5f64.round()} {(-2.5f64).round()} {(-2.7f64).trunc()}");
    log.info(f"{0.0f64.exp()} {1.0f64.ln()} {8.0f64.log2()} {1000.0f64.log10()}");
    log.info(f"{0.0f64.sin()} {0.0f64.cos()}");
    // the binary members — the receiver leads, `atan2`'s receiver-y order
    log.info(f"{3.0f64.pow(2.0)} {(1.0f64).atan2(0.0)} {3.0f64.hypot(4.0)} {3.0f64.copysign(-1.0)}");
    // the ternary fma + the helpers
    log.info(f"{2.0f64.fma(3.0, 4.0)} {(-2.5f64).abs()} {1.0f64.min(2.0)} {1.0f64.max(2.0)}");
    log.info(f"{2.0f64.sqrt()} {4.0f64.sqrt()}");
    // the JS signum law over ±x / ±0 / NaN
    log.info(f"{4.5f64.signum()} {(-3.5f64).signum()} {0.0f64.signum()} {(-0.0f64).signum()} {NAN.signum()}");
}
"#;
    let (lines, trap, _) = run_case(src, 2_000_000);
    assert_eq!(trap, None);
    assert_eq!(
        lines,
        vec![
            "2 2 3 3 -3 -2",
            "1 0 3 3",
            "0 1",
            "9 1.5707963267948966 5 -3",
            "10 2.5 1 2",
            "1.4142135623730951 2",
            "1 -1 0 0 NaN",
        ]
    );
}

#[test]
fn float_member_f32_twins_run() {
    // the widen law: the slot is f64 at rest, the width rides the op —
    // unsuffixed literals default f32, so `2.0.sqrt()` IS the f32 row,
    // and its answer prints f32-rounded (distinct from the f64 one).
    let src = r#"
offer function main() -> nil {
    let log = Logger::new("f32");
    log.info(f"{2.0.sqrt()} {(-2.5).abs()} {1.0.min(2.0)} {1.0.max(2.0)}");
    log.info(f"{3.0.pow(2.0)} {3.0.copysign(-1.0)} {2.0.fma(3.0, 4.0)} {3.0.hypot(4.0)}");
    log.info(f"{(-3.5).signum()} {0.0.signum()} {2.7.floor()} {2.2.ceil()}");
    // the width survives the boundary: 0.1f32 rounds differently from
    // 0.1f64, and sqrt(x*x) comes back f32-rounded
    let x: f32 = 0.1;
    let r: f32 = (x * x).sqrt();
    log.info(f"{x} {r}");
}
"#;
    let (lines, trap, _) = run_case(src, 1_000_000);
    assert_eq!(trap, None);
    assert_eq!(
        lines,
        vec!["1.4142135 2.5 1 2", "9 -3 10 5", "-1 0 2 3", "0.1 0.1",]
    );
}

#[test]
fn float_member_arity_and_type_refuse() {
    // wrong arg count — the unary members take none
    let out = compile_bare(
        r#"offer function main() -> nil { let x = 4.0f64.sqrt(1.0); }"#,
        "main",
    );
    assert!(
        out.graph
            .diags
            .iter()
            .any(|d| d.msg.contains("`x.sqrt()` takes no arguments")),
        "the arity miss must be diagnosed: {:?}",
        out.graph.diags
    );
    // wrong arg width — a genuinely `f32` argument on an `f64`
    // receiver (an unsuffixed LITERAL adapts to the receiver's width,
    // so the pin needs the variable)
    let out = compile_bare(
        r#"offer function main() -> nil { let y: f32 = 2.0; let x = 4.0f64.pow(y); }"#,
        "main",
    );
    assert!(
        out.graph.diags.iter().any(|d| d
            .msg
            .contains("`x.pow(y)` takes one `f64` argument — the receiver's width")),
        "the width miss must be diagnosed: {:?}",
        out.graph.diags
    );
    // unknown member — the miss names the surface
    let out = compile_bare(
        r#"offer function main() -> nil { let x = 4.0f64.isqrt(); }"#,
        "main",
    );
    assert!(
        out.graph.diags.iter().any(|d| d
            .msg
            .contains("`f64` has no method `isqrt` — its members are the float math surface:")),
        "the member miss must be diagnosed: {:?}",
        out.graph.diags
    );
    // surplus generics — the pre-existing closed-contract gate covers
    // the float receivers (`x.sqrt<f64>()` refuses; no re-arm)
    let out = compile_bare(
        r#"offer function main() -> nil { let x = 4.0f64.sqrt<f64>(); }"#,
        "main",
    );
    assert!(
        out.graph
            .diags
            .iter()
            .any(|d| d.msg.contains("`sqrt` takes 0 type argument(s), 1 given")),
        "the surplus generics must be diagnosed: {:?}",
        out.graph.diags
    );
}

#[test]
fn case_f32_math_surface() {
    // the f32 members: unsuffixed float literals default to f32, so
    // `2.0.sqrt()` IS the f32 row — the width falls out of the
    // receiver, no suffix to spell
    let src = r#"
offer function main() -> nil {
    Logger::new("f32").info(f"{2.0.sqrt()} {(-2.5).abs()} {1.0.min(2.0)} {1.0.max(2.0)}");
    Logger::new("f32").info(f"{(-3.5).signum()} {0.0.signum()} {4.5.signum()} {3.0.copysign(-1.0)}");
    Logger::new("f32").info(f"{2.0.fma(3.0, 4.0)} {2.0.pow(10.0)} {2.7.floor()} {3.0.hypot(4.0)}");
    // the width survives the boundary: 0.1f32 rounds differently from
    // 0.1f64, and sqrt(x*x) comes back f32-rounded
    let x: f32 = 0.1;
    let r: f32 = (x * x).sqrt();
    Logger::new("f32").info(f"{x} {r}");
}
"#;
    let (lines, trap, _) = run_case(src, 1_000_000);
    assert_eq!(trap, None);
    assert_eq!(
        lines,
        vec!["1.4142135 2.5 1 2", "-1 0 1 -3", "10 1024 2 5", "0.1 0.1",]
    );
}

#[test]
fn float_member_widths() {
    // the width law end to end: inference from an annotated variable
    // (each width its own row), an explicit-width literal, an
    // unsuffixed literal at the f32 default, and a same-width binary
    // member
    let src = r#"
import { math } from "builtin";
offer function main() -> nil {
    let log = Logger::new("w");
    let d: f64 = 2.0;
    let f: f32 = 2.0;
    log.info(f"{d.sqrt()} {f.sqrt()} {(4.0f64).sqrt()} {(3.0f64).pow(2.0)}");
    log.info(f"{math::E} {math::SQRT_2}");
}
"#;
    let (lines, trap, _) = run_case(src, 1_000_000);
    assert_eq!(trap, None);
    assert_eq!(
        lines,
        vec![
            "1.4142135623730951 1.4142135 2 9",
            "2.718281828459045 1.4142135623730951"
        ]
    );
}

#[test]
fn the_fully_qualified_const_form_reads_core_math() {
    // the pkg-rooted CONST form against core's own math module: no
    // `use` at all — the path roots at `core`, walks the `pub mod
    // math` tree, and reads the consts where they live. The fq-FN twin
    // rides `the_fully_qualified_module_path_needs_no_use` (driver
    // tests, a synthetic dep); this pin holds the const lane
    // end-to-end on the repo's own packages, fn beside const, with VM
    // values.
    let src = r#"
import { math } from "builtin";
offer function main() -> nil {
    Logger::new("fq").info(f"{(4.0f64).sqrt()} {math::PI} {math::E}");
}
"#;
    let (lines, trap, _) = run_case(src, 1_000_000);
    assert_eq!(trap, None);
    assert_eq!(lines, vec!["2 3.141592653589793 2.718281828459045"]);
}

#[test]
fn core_nan_const_is_name_explicit() {
    // `NAN` is core's one const: name-explicit — `use
    // builtin::{NAN}` — f64 bits materialized with `ConstRaw`; NaN
    // semantics hold (compares false against itself)
    let with = r#"
import { NAN } from "builtin";
offer function main() -> nil {
    Logger::new("app").info(f"{NAN} {NAN == NAN} {NAN < 1.0}");
}
"#;
    let (lines, trap, _) = run_case(with, 1_000_000);
    assert_eq!(trap, None);
    assert_eq!(lines, vec!["NaN false false"]);

    // without the use, the name does not resolve — the prelude is
    // never ambient
    let without = r#"
offer function main() -> nil {
    let x = NAN;
}
"#;
    let out = compile_bare(without, "main");
    assert!(
        out.graph.diags.iter().any(|d| d.msg.contains("NAN")),
        "the bare name must be diagnosed: {:?}",
        out.graph.diags
    );
}

#[test]
fn core_math_consts_run() {
    // core's `math` module: the 14 f64 constants ride the ordinary
    // module-const machinery — import-gated (`use builtin::math::{ PI }`)
    // or qualified (`builtin::math::PI`), never ambient; the bare name is
    // refused with the fix named. (f64-only — the width falls out of
    // the float members, not the constants.)
    let with = r#"
import { math } from "builtin";
offer function main() -> nil {
    let log = Logger::new("math");
    log.info(f"{math::PI} {math::E} {math::PI == 3.141592653589793} {math::E == 2.718281828459045}");
    log.info(f"{math::SQRT_2} {math::TAU}");
}
"#;
    let (lines, trap, _) = run_case(with, 1_000_000);
    assert_eq!(trap, None);
    assert_eq!(
        lines,
        vec![
            "3.141592653589793 2.718281828459045 true true",
            "1.4142135623730951 6.283185307179586",
        ]
    );

    // the qualified form roots at the pkg name — no `use` at all
    let qualified = r#"
import { math } from "builtin";
offer function main() -> nil {
    Logger::new("fq").info(f"{math::PI} {math::LN_2}");
}
"#;
    let (lines, trap, _) = run_case(qualified, 1_000_000);
    assert_eq!(trap, None);
    assert_eq!(lines, vec!["3.141592653589793 0.6931471805599453"]);

    // without the use, the bare name does not resolve — the prelude is
    // never ambient
    let bare = r#"
offer function main() -> nil {
    let x = PI;
}
"#;
    let out = compile_bare(bare, "main");
    assert!(
        out.graph
            .diags
            .iter()
            .any(|d| d.msg.contains("`PI` is not bound — no `import` names it")),
        "the bare name must be diagnosed with the fix: {:?}",
        out.graph.diags
    );

    // the negated literals ride the same machinery: the surface fold's
    // exact sign flip end to end — NEG_INFINITY/MIN through the
    // qualified dep-module lane (MIN checksummed: its decimal
    // expansion is ~310 digits), and the source-level loader arm via a
    // negated local const read bare
    let negated = r#"
import { math } from "builtin";
const NEG_HALF: f64 = -0.5;
offer function main() -> nil {
    let log = Logger::new("neg");
    log.info(f"{math::NEG_INFINITY} {math::MIN == -1.7976931348623157e308f64}");
    log.info(f"{NEG_HALF} {math::MIN < -1.0e300f64}");
}
"#;
    let (lines, trap, _) = run_case(negated, 1_000_000);
    assert_eq!(trap, None);
    assert_eq!(lines, vec!["-inf true", "-0.5 true"]);
}

#[test]
fn generic_interface_dispatch() {
    // `Wrap<i32>` — one interface id per type-argument list, satisfied
    // structurally: B's inherent impl carries the member, the
    // interface-typed use (`let w: Wrap<i32> = b`) boxes it
    let src = r#"
interface Wrap<T> {
    function get(self) -> T;
}
struct B implement Wrap<i32> {
    v: i32;


    public function new(v: i32) -> Self { return Self { v: v }; }
    public function get(self) -> i32 { return self.v; }
}
offer function main() -> nil {
    let b = B::new(7);
    let w: Wrap<i32> = b;
    Logger::new("app").info(f"{w.get()}");
}
"#;
    let (lines, trap, _) = run_case(src, 1_000_000);
    assert_eq!(trap, None);
    assert_eq!(lines, vec!["7"]);
}

#[test]
fn user_iteration_drives_through_the_member() {
    // v31 retired the `[iterable]` marker: a user type drives its own
    // iteration through an ORDINARY member — the caller hands the emit
    // closure straight to `it.iterate(..)`. The loop shapes map onto
    // the emit's answers: `continue` is `return true`, `break` is
    // `return false` (the source stops at the drive's return);
    // captures are by value, so the accumulator is a shared cell
    // (`?Acc`). `total` takes the concrete type: the member is
    // ordinary inherent surface, so the call binds statically.
    let src = r#"
import { Logger } from "ink";

struct Acc { total: i32 = 0; }

struct CountUp {
    n: i32;


    function new(n: i32) -> Self { return Self { n: n }; }
    function iterate(self, emit: function(i32) -> bool) {
        for (let i = 1; i <= self.n; i += 1) {
            if (!emit(i)) { return; }
        }
    }
}

function total(it: CountUp) -> i32 {
    let acc: ?Acc = Acc { };
    it.iterate(function (v: i32) -> bool { acc!.total = acc!.total + v; return true; });
    return acc!.total;
}

offer function main() -> nil {
    let log = Logger::new("it");
    let acc: ?Acc = Acc { };
    // the loop-shape drive: skip the evens, stop past 6
    CountUp::new(9).iterate(function (v: i32) -> bool {
        if (v % 2 == 0) { return true; }
        if (v > 6) { return false; }
        acc!.total = acc!.total + v;
        return true;
    });
    log.info(f"sum={acc!.total}");
    log.info(f"total={total(CountUp::new(4))}");
}
"#;
    let (lines, trap, _) = run_case(src, 1_000_000);
    assert_eq!(trap, None);
    assert_eq!(lines, vec!["sum=9", "total=10"]);
}

#[test]
fn for_of_over_a_user_type_is_refused() {
    // the `[iterable]` desugar is GONE: for-of takes a sequence only
    // (`[T]`, `map`, `str`, `bytes`), and a user type — here one whose
    // own `iterate` member exists and runs — is refused at the loop
    // head; the drive is the member call the test above runs
    let out = compile(
        r#"
struct CountUp {
    n: i32;
    function new(n: i32) -> Self { return Self { n: n }; }
    function iterate(self, emit: function(i32) -> bool) {
        for (let i = 1; i <= self.n; i += 1) {
            if (!emit(i)) { return; }
        }
    }
}
offer function main() -> nil {
    for (let v of CountUp::new(9)) {
        let _ = v;
    }
}
"#,
        "main",
    );
    assert!(
        out.graph.diags.iter().any(|d| d
            .msg
            .contains("`for (let .. of ..)` needs a sequence — `CountUp` is not one")),
        "{:?}",
        out.graph.diags
    );
}

#[test]
fn a_braced_struct_call_form_is_refused() {
    // the `[constructor]` cut's other half: the struct call form
    // `Type(..)` is the NEWTYPE mint only — a braced (ordinary) struct
    // constructs through a struct method or a record literal, and the
    // bare call form is refused with the fix spelled
    let out = compile(
        r#"
struct CountUp {
    n: i32;
    function new(n: i32) -> Self { return Self { n: n }; }
}
offer function main() -> nil {
    let c = CountUp(9);
    let _ = c;
}
"#,
        "main",
    );
    assert!(
        out.graph.diags.iter().any(|d| d
            .msg == "`CountUp` is not callable — construct through a struct method (`CountUp::new(..)`) or a record literal (`CountUp { .. }`) where every field is visible"),
        "{:?}",
        out.graph.diags
    );
}

#[test]
fn a_retired_marker_word_is_refused() {
    // `[disposal]` is the only bracket marker (v31): a retired word —
    // `[iterable]` here, `[constructor]` identically — parses but is
    // refused as not a designated surface
    let out = compile(
        r#"
struct CountUp {
    n: i32;
    [iterable] function iterate(self, emit: function(i32) -> bool) { }
}
offer function main() -> nil { }
"#,
        "main",
    );
    assert!(
        out.graph.diags.iter().any(|d| d.msg
            == "`[iterable]` is not a designated surface — the only marker is `[disposal]`"),
        "{:?}",
        out.graph.diags
    );
}

#[test]
fn for_of_array_yields_element_references() {
    // `[T]` fused loops yield the element. Ref-typed elements alias the
    // stored slot — writes through the loop var (`row.push`, `r.v = ..`)
    // hit the sequence; scalar/str uses deref automatically at value
    // positions; `str` itself keeps value yields.
    let src = r#"
import { Logger } from "ink";
struct Row { v: i32 }
offer function main() -> nil {
    let log = Logger::new("ref");
    let xs: [i32] = [];
    xs.push(1); xs.push(2); xs.push(3);
    let sum = 0;
    for (let v of xs) { sum += v; }
    log.info(f"sum={sum}");
    let m: [[i32]] = [];
    let r0: [i32] = []; r0.push(10); m.push(r0);
    for (let row of m) { row.push(20); }
    log.info(f"rowlen={m[0].len()}");
    let rs: [Row] = [];
    rs.push(Row { v: 5 });
    for (let r of rs) { r.v = 7; }
    log.info(f"v={rs[0].v}");
    let hits = 0;
    for (let v of xs) { if (v == 2) { hits += 1; } }
    log.info(f"hits={hits}");
}
"#;
    let (lines, trap, _) = run_case(src, 1_000_000);
    assert_eq!(trap, None);
    assert_eq!(lines, vec!["sum=6", "rowlen=2", "v=7", "hits=1"]);
}

#[test]
fn float_literal_defaults_to_f32() {
    // an uncontextualized float literal is `f32`; the slot
    // carries f32 precision, so a literal and a computed f32 agree.
    let src = r#"
offer function main() -> nil {
    let a = 0.1;            // default: f32
    let b: f64 = 0.1;       // annotation: f64
    let c = 0.1 + 0.0;      // computed f32
    Logger::new("app").info(f"{a} {b} {c}");
    Logger::new("app").info(f"{a == c}");
}
"#;
    let (lines, trap, _) = run_case(src, 1_000_000);
    assert_eq!(trap, None);
    assert_eq!(lines, vec!["0.1 0.1 0.1", "true"]);
}

#[test]
fn float_literal_default_does_not_implicitly_widen() {
    // the default is f32, and there are no implicit numeric conversions:
    // feeding it to `f64` is a width error
    let src = r#"
offer function main() -> nil {
    let a = 0.1;                 // f32 by default
    let v: [f64] = [];
    v.push(a);                   // must not widen to f64
}
"#;
    let out = compile(src, "main");
    let msg = out
        .graph
        .diags
        .iter()
        .map(|d| d.msg.clone())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        msg.contains("f32") && msg.contains("f64"),
        "expected a width diagnostic, got:\n{msg}"
    );
}

#[test]
fn literals_adapt_to_expected_float_in_unary_and_binary() {
    // `-2.0` as an `f64` argument and the lhs of `1.0 / 4.0` under an
    // `f64` annotation both take the expected type
    let src = r#"
function offset(x: f64) -> f64 { return x + 0.5; }
offer function main() -> nil {
    let r = offset(-2.0);
    let v: f64 = 1.0 / 4.0;
    Logger::new("app").info(f"{r} {v}");
}
"#;
    let (lines, trap, _) = run_case(src, 1_000_000);
    assert_eq!(trap, None);
    assert_eq!(lines, vec!["-1.5 0.25"]);
}

// ---- A1 surface: nil + *T, &x,
// tuples, anonymous closures, zero-value field defaults ----

#[test]
fn a9_repeat_fill_and_addr_of_roundtrip() {
    // `[v; n]` fills n slots with the value (scalars copy,
    // refs share the cell); `&x`/`*p` round-trip; `[*T]` slots read nil
    // before a store
    let src = r#"
struct P { x: i32 = 0 }
offer function main() -> nil {
    let a: [i32] = [0; 8];
    a[3] = 33;
    Logger::new("t").info(f"a3={a[3]} len={a.len()}");
    let ps: [?P] = [nil; 2];
    let p0 = P { x: 4 };
    ps[0] = p0;
    Logger::new("t").info(f"p0={ps[0]!.x} p1nil={ps[1] == nil}");
    let all: [i32] = [9; 3];
    Logger::new("t").info(f"all={all[0]} {all[1]} {all[2]}");
    let shared = P { x: 5 };
    let both: [?P] = [shared; 2];
    both[1]!.x = 6;
    Logger::new("t").info(f"shared={both[0]!.x}");
    let n: i32 = 3;
    let sized: [i32] = [2; n * 2];
    Logger::new("t").info(f"sized={sized.len()} last={sized[5]}");
}
"#;
    let (lines, trap, _) = run_case(src, 1_000_000);
    assert_eq!(trap, None);
    assert_eq!(
        lines,
        vec![
            "a3=33 len=8",
            "p0=4 p1nil=true",
            "all=9 9 9",
            "shared=6",
            "sized=6 last=2",
        ]
    );
}

#[test]
fn a1_addr_of_deref_and_nil() {
    let src = r#"
struct P { x: i32 = 0; }
offer function main() -> nil {
    let p: ?P = P { x: 5 };
    Logger::new("t").info(f"x={p!.x} nil={p == nil}");
    let n: ?P = nil;
    Logger::new("t").info(f"n nil={n == nil}");
}
"#;
    let (lines, trap, _) = run_case(src, 100_000);
    assert_eq!(trap, None);
    assert_eq!(lines, vec!["x=5 nil=false", "n nil=true"]);
}

#[test]
fn a1_nil_deref_traps() {
    // FLIPPED with the law: the un-asserted field read is the demand
    // diagnostic; the honest spelling `n!.x` traps NilDeref AT the
    // assert. (Old expectation: `n.x` compiled and trapped at the read.)
    let out = compile_out(
        r#"
struct P { x: i32 = 0; }
offer function main() -> nil {
    let n: ?P = nil;
    let _ = n.x;
}
"#,
        "main",
    );
    assert!(
        out.diags
            .iter()
            .any(|d| d.msg.contains("`?P` derefs only through `!`")),
        "the un-asserted read demands: {:?}",
        out.diags
    );
    let (_, trap, _) = run_case(
        r#"
struct P { x: i32 = 0; }
offer function main() -> nil {
    let n: ?P = nil;
    let _ = n!.x;
}
"#,
        100_000,
    );
    assert_eq!(trap.as_deref(), Some("NilDeref"));
}

// ---- Disposal: the engine calls the `[disposal]` member at refcount zero ----

#[test]
fn disposal_runs_at_refcount_zero() {
    let src = r#"
import { DisposalContext } from "builtin";
struct P { x: i32 = 0; 
 [disposal] function dispose(self, cx: DisposalContext) { Logger::new("t").info(f"dropped {self.x}"); } }
offer function main() -> nil { let p = P { x: 9 }; Logger::new("t").info("body done"); }
"#;
    let (lines, trap, _) = run_case(src, 100_000);
    assert_eq!(trap, None);
    assert_eq!(lines, vec!["body done", "dropped 9"]);
}

#[test]
fn disposal_fires_in_reverse_binding_order_at_frame_end() {
    // two locals, two types, each with a dispose: the frame-end release
    // walks the registers in binding order, the drain pops LIFO — the
    // later local's dispose runs first
    let src = r#"
import { DisposalContext } from "builtin";
struct A { 
 [disposal] function dispose_a(self, cx: DisposalContext) { Logger::new("t").info("dispose:a"); } }
struct B { 
 [disposal] function dispose_b(self, cx: DisposalContext) { Logger::new("t").info("dispose:b"); } }
offer function main() -> nil {
    let a = A { };
    let b = B { };
    Logger::new("t").info("body done");
}
"#;
    let (lines, trap, _) = run_case(src, 100_000);
    assert_eq!(trap, None);
    assert_eq!(lines, vec!["body done", "dispose:b", "dispose:a"]);
}

#[test]
fn dispose_runs_when_a_binding_is_rebound_mid_frame() {
    // the rebind drops the old cell's last strong handle INSIDE the
    // frame; the drain at the root call's end runs its dispose
    let src = r#"
import { DisposalContext } from "builtin";
struct A { n: i32 = 0; 
 [disposal] function release(self, cx: DisposalContext) { Logger::new("t").info(f"gone {self.n}"); } }
offer function main() -> nil {
    let a = A { n: 1 };
    a = A { n: 2 };
    Logger::new("t").info("body done");
}
"#;
    let (lines, trap, _) = run_case(src, 100_000);
    assert_eq!(trap, None);
    // cell 1 dies at the rebind (mid-frame), cell 2 at the frame end —
    // the LIFO drain runs the younger cell's dispose first
    assert_eq!(lines, vec!["body done", "gone 2", "gone 1"]);
}

#[test]
fn dispose_cascades_through_a_record_field() {
    // the parent outlives the call; the child dies at the callee's ret —
    // its dispose queues mid-run and drains at the root call's end
    let src = r#"
import { DisposalContext } from "builtin";
struct Kid { 
 [disposal] function release_kid(self, cx: DisposalContext) { Logger::new("t").info("kid gone"); } }
struct Parent { kid: ?Kid = nil; }
offer function main() -> nil {
    let p = Parent { kid: Kid { } };
    Logger::new("t").info("body done");
}
"#;
    let (lines, trap, _) = run_case(src, 100_000);
    assert_eq!(trap, None);
    assert_eq!(lines, vec!["body done", "kid gone"]);
}

#[test]
fn a_trap_in_dispose_propagates() {
    let src = r#"
import { DisposalContext, panic } from "builtin";
struct A { 
 [disposal] function boom(self, cx: DisposalContext) { panic("boom in dispose"); } }
offer function main() -> nil {
    let a = A { };
    Logger::new("t").info("body done");
}
"#;
    let (lines, trap, _) = run_case(src, 100_000);
    assert_eq!(lines, vec!["body done"]);
    assert_eq!(trap.as_deref(), Some("Panic"));
}

#[test]
fn the_vm_survives_a_trapping_dispose_for_the_next_call() {
    // the trapping dispose surfaces as a trap AND leaves the Vm usable:
    // the next call on the same interpreter runs to completion
    let src = r#"
import { DisposalContext, panic } from "builtin";
struct A { 
 [disposal] function boom(self, cx: DisposalContext) { panic("boom in dispose"); } }
offer function main() -> nil {
    let a = A { };
    Logger::new("t").info("body done");
}
offer function next_call() -> i64 {
    Logger::new("t").info("still here");
    return 7;
}
"#;
    let (lines, trap, mut vm) = run_case_keep_vm(src, 100_000);
    assert_eq!(lines.borrow().clone(), vec!["body done"]);
    assert_eq!(trap.as_deref(), Some("Panic"));
    assert_eq!(
        vm.call::<_, i64>("next_call", ())
            .expect("vm survives the trapping dispose"),
        7
    );
    assert_eq!(lines.borrow().clone(), vec!["body done", "still here"]);
}

#[test]
fn disposal_takes_self_first() {
    // the engine calls the `[disposal]` member on the pinned cell — a
    // receiver-less spelling refuses (the cx param + nil ret are the
    // ordinary descriptor signature check; the NAME stays free). The
    // receiver itself is a plain `self` — the `mut self` form is gone.
    let src = r#"
import { DisposalContext } from "builtin";
struct P { x: i32 = 0; 
 [disposal] function dispose(cx: DisposalContext) { } }
offer function main() -> nil { }
"#;
    let out = compile(src, "main");
    assert!(
        out.graph
            .diags
            .iter()
            .any(|d| d.msg.contains("`[disposal]` member takes `self` first")),
        "{:?}",
        out.graph.diags
    );
}

#[test]
fn disposal_refuses_a_generic_target() {
    let src = r#"
import { DisposalContext } from "builtin";
struct Box2<T> { v: T; 
 [disposal] function dispose(self, cx: DisposalContext) { } }
offer function main() -> nil { }
"#;
    let out = compile(src, "main");
    assert!(
        out.graph.diags.iter().any(|d| d
            .msg
            .contains("a generic type has no single concrete cell type")),
        "{:?}",
        out.graph.diags
    );
}

#[test]
fn a1_tuples_multi_return() {
    let src = r#"
function divmod(a: i32, b: i32) -> (i32, i32) {
    return (a / b, a % b);
}
offer function main() -> nil {
    let (q, r) = divmod(7, 2);
    Logger::new("t").info(f"q={q} r={r}");
    Logger::new("t").info(f"t1={divmod(9, 4).1}");
}
"#;
    let (lines, trap, _) = run_case(src, 100_000);
    assert_eq!(trap, None);
    assert_eq!(lines, vec!["q=3 r=1", "t1=1"]);
}

#[test]
fn a1_anonymous_fn_and_fn_typed_param() {
    let src = r#"
function apply(f: function(i32) -> i32, v: i32) -> i32 {
    return f(v);
}
offer function main() -> nil {
    let r = apply(function (x: i32) -> i32 { return x + 1; }, 5);
    Logger::new("t").info(f"r={r}");
}
"#;
    let (lines, trap, _) = run_case(src, 100_000);
    assert_eq!(trap, None);
    assert_eq!(lines, vec!["r=6"]);
}

#[test]
fn a1_fn_name_as_value_argument() {
    // the bare fn-path lane: a fn name in value position resolves to
    // the fn's value — `apply(double, 3)` rides the fn-typed
    // indirect-call lane like any fn-typed argument
    let src = r#"
function double(x: i32) -> i32 { return x * 2; }
function apply(f: function(i32) -> i32, v: i32) -> i32 {
    return f(v);
}
offer function main() -> nil {
    Logger::new("t").info(f"r={apply(double, 3)}");
}
"#;
    let (lines, trap, _) = run_case(src, 100_000);
    assert_eq!(trap, None);
    assert_eq!(lines, vec!["r=6"]);
}

#[test]
fn a1_fn_value_captured_by_lambda() {
    // the capture law pins fn values: `!is_ref` — the immediate-slot
    // copy, no cell promotion
    let src = r#"
function inc(x: i32) -> i32 { return x + 1; }
function apply(f: function(i32) -> i32, v: i32) -> i32 { return f(v); }
offer function main() -> nil {
    let g = inc;
    let h = function (x: i32) -> i32 { return g(x) * 10; };
    Logger::new("t").info(f"r={apply(h, 4)}");
}
"#;
    let (lines, trap, _) = run_case(src, 100_000);
    assert_eq!(trap, None);
    assert_eq!(lines, vec!["r=50"]);
}

#[test]
fn a1_fn_value_stored_and_called_later() {
    // the `drive` shape, hand-written: a fn value in a local and in a
    // field, each called later through the indirect-call lane (the
    // field call through `self`, as the drive field spells it)
    let src = r#"
function square(x: i32) -> i32 { return x * x; }
struct Runner { op: function(i32) -> i32; 

    function run(self, v: i32) -> i32 { return (self.op)(v); }
}
offer function main() -> nil {
    let f = square;
    let r = Runner { op: square };
    let a = f(5);
    let b = r.run(6);
    Logger::new("t").info(f"local={a} field={b}");
}
"#;
    let (lines, trap, _) = run_case(src, 100_000);
    assert_eq!(trap, None);
    assert_eq!(lines, vec!["local=25 field=36"]);
}

#[test]
fn a1_every_field_covered_replaces_zero_fill() {
    // the zero-fill of yesteryear is gone: an empty literal over
    // fields with no declared initializers yields the
    // every-field-covered law's diagnostic...
    let src = r#"
struct P3 { x: i32; s: str; }
offer function main() -> nil {
    let p = P3 { };
    Logger::new("t").info(f"x={p.x} s=[{p.s}]");
}
"#;
    let out = compile(src, "main");
    assert!(
        out.graph
            .diags
            .iter()
            .any(|d| d.msg.contains("missing field `x` in the `P3` literal")),
        "{:?}",
        out.graph.diags
    );
    assert!(out.graph.program.is_none());

    // ...and the legal omission is the declared initializer: a spelled
    // field rides beside the covered ones
    let src = r#"
struct P3 { x: i32 = 0; s: str = ""; }
offer function main() -> nil {
    let p = P3 { x: 7 };
    Logger::new("t").info(f"x={p.x} s=[{p.s}]");
}
"#;
    let (lines, trap, _) = run_case(src, 100_000);
    assert_eq!(trap, None);
    assert_eq!(lines, vec!["x=7 s=[]"]);
}

#[test]
fn dbg_digest() {
    let src =
        std::fs::read_to_string("../../examples/02-digest/src/index.rut").expect("digest.rut");
    let mut program = rut_driver::Bundle::builder();
    // json mounted light (the base only — the encode half's traits and
    // writer); the test kit's zip IS the mount
    let walked = rut_driver::Bundle::parse(&rut_testkit::package_zip("json"))
        .expect("the test kit's zip is the packer's own bytes");
    for p in walked.pkgs() {
        program = program.pkg(p.clone());
    }
    // the root declares the heads it names (the nameability law —
    // mounted-but-undeclared is D5)
    program = program.pkg(
        rut_driver::Pkg::builder("digests", &src)
            .manifest(rut_driver::Manifest::lib("digests", &["json"]))
            .build(),
    );
    program = program.root("digests");
    let out = rut_driver::Session::builder()
        .bundle(program.build())
        .build()
        .compile()
        .expect("compile digests");
    assert!(
        out.graph.diags.is_empty(),
        "{:?}",
        out.graph
            .diags
            .iter()
            .map(|d| d.msg.clone())
            .collect::<Vec<_>>()
    );
    println!("{}", out.ir_dump());
}

#[test]
fn dbg_digest_md5() {
    let src = r#"
struct Row { id: i32; }
struct Box { rows: [Row]; }
offer function make() -> opaque { let b: ?Box = Box { rows: [] }; return opaque(b); }
offer function put(c: opaque) -> u32 {
    let b = opaque::downcast<?Box>(c);
    b!!.rows.push(Row { id: 1 });
    return b!!.rows.len() as u32;
}
"#;
    let out = compile(src, "m");
    let plan = out.host_plan().clone();
    let ctx = plan.context();
    let prog = out.graph.program.as_ref().expect("program").clone();
    let limits = rut_vm::interp::Limits {
        fuel: Some(1_000_000),
        heap_limit_bytes: Some(8 * 1024 * 1024),
    };
    let mut hosts0 = rut_vm::interp::HostRegistry::new();
    plan.install_engine(&mut hosts0);
    for h in rut_ink::pkg(|_msg| {}).hosts {
        let bound = plan.bind_pkg(h);
        hosts0.install_host_pkg(&ctx, bound);
    }
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(prog.clone()))
        .limits(limits)
        .hosts(hosts0)
        .build()
        .unwrap();
    let c: rut_vm::OpaqueRef = vm.call("make", ()).unwrap();
    for _ in 0..2 {
        for f in prog.funcs.iter() {
            if f.name() == "put" {
                for (jj, op) in f.code().iter().enumerate() {
                    if (40..=45).contains(&jj) {
                        println!("put op {jj}: {op:?}");
                    }
                }
            }
        }
        let r = vm.call::<_, u32>("put", (c.clone(),));
        println!("PUT RESULT {r:?}");
    }
}

#[test]
fn dbg_array_build() {
    let src = r#"
function table() -> [str] {
    let t: [str] = [];
    t.push("a");
    t.push("b");
    return t;
}
offer function main() -> nil {
    let t = table();
    Logger::new("t").info(f"len={t.len()} first={t[0]}");
}
"#;
    let out = compile(src, "main");
    println!("IR:\n{}", out.ir_dump());
    let (lines, trap, _) = run_case(src, 100_000);
    println!("LINES {lines:?} TRAP {trap:?}");
}

#[test]
fn a2_sharing_semantics() {
    // the by-reference law: `let snap = o` shares o's cell —
    // mutations through either binding are visible through both
    let src = r#"
struct Inner { v: i32 = 0; }
struct Outer { inner: Inner; nums: [i32]; tag: str; }
offer function main() -> nil {
    let o = Outer { inner: Inner { v: 1 }, nums: [], tag: "x" };
    o.nums.push(7);
    let snap = o;
    o.inner.v = 99;
    o.nums.push(8);
    o.tag = "y";
    Logger::new("t").info(f"snap inner={snap.inner.v} tag=[{snap.tag}]");
    Logger::new("t").info(f"o inner={o.inner.v} tag=[{o.tag}] n0={o.nums[0]} n1={o.nums[1]}");
    Logger::new("t").info(f"snap n={snap.nums.len()}");
}
"#;
    let (lines, trap, _) = run_case(src, 200_000);
    assert_eq!(trap, None);
    assert_eq!(
        lines,
        vec![
            "snap inner=99 tag=[y]",
            "o inner=99 tag=[y] n0=7 n1=8",
            "snap n=2",
        ]
    );
}

#[test]
fn a2_mutating_method_hits_the_original() {
    // receiver aliasing: push on the binding mutates the binding's cell
    let src = r#"
offer function main() -> nil {
    let t: [str] = [];
    t.push("a");
    t.push("b");
    Logger::new("t").info(f"len={t.len()} first={t[0]}");
}
"#;
    let (lines, trap, _) = run_case(src, 100_000);
    assert_eq!(trap, None);
    assert_eq!(lines, vec!["len=2 first=a"]);
}

#[test]
fn dbg_freeze() {
    let src = r#"
offer function f(s: str) -> (bytes, str) {
    let out: [u8] = [];
    out.push(7);
    return (bytes::from(out), s);
}
"#;
    let out = compile(src, "m");
    println!("IR:\n{}", out.graph.diags.len()); // (debug lane: diags only)
    println!(
        "DIAGS: {:?}",
        out.graph
            .diags
            .iter()
            .map(|d| d.msg.clone())
            .collect::<Vec<_>>()
    );
}

#[test]
fn dbg_digest_diags() {
    let src = std::fs::read_to_string("../../examples/02-digest/src/index.rut").unwrap();
    // the bare world refuses this source's `use` heads at the closure
    // check — the old envelope folded that refusal into one span-0
    // diagnostic, and this debug lane prints whatever comes back
    let out = match rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("digests", &src).build())
        .build()
        .compile()
    {
        Ok(c) => c.graph.diags,
        Err(e) => vec![rut_ast::lexer::diag::Diag::new(
            rut_ast::lexer::span::Span::new(0, 0),
            e.msg,
        )],
    };
    for d in &out {
        let line = src[..d.span.lo as usize]
            .bytes()
            .filter(|&b| b == b'\n')
            .count()
            + 1;
        println!("DIAG line {line}: {}", d.msg);
    }
}

#[test]
fn str_slices_read_through_and_flatten() {
    // `s.slice(from, to)` shares the parent's block: codepoint bounds,
    // byte offsets inside; reads go through (len, ==, f-string holes,
    // for-of); slicing a slice adds offsets on the same block; a slice
    // stored in a `[str]` keeps its window alive; appending to a sliced
    // string copies its own text out first (no write reaches the slice).
    let src = r#"
import { Logger } from "ink";
offer function main() -> nil {
    let log = Logger::new("view");
    let s = "hello world";
    let w = s.slice(6, 11);
    log.info(f"[{w}] len={w.len()}");
    let orl = w.slice(1, 4);
    log.info(f"[{orl}]");
    if (w == "world") { log.info("eq"); }
    let u = "héllo wörld";
    log.info(f"[{u.slice(1, 5)}]");
    let parts: [str] = [];
    parts.push(s.slice(0, 5));
    parts.push(u.slice(6, 11));
    log.info(f"[{parts[0]}][{parts[1]}]");
    let joined = parts[0];
    joined = f"{joined}!";
    log.info(f"[{joined}] base=[{parts[0]}]");
    let n = 0;
    for (let c of w) { n += 1; }
    log.info(f"n={n}");
}
"#;
    let (lines, trap, _) = run_case(src, 1_000_000);
    assert_eq!(trap, None);
    assert_eq!(
        lines,
        vec![
            "[world] len=5",
            "[orl]",
            "eq",
            "[éllo]",
            "[hello][wörld]",
            "[hello!] base=[hello]",
            "n=5"
        ]
    );
}

#[test]
fn str_slice_bounds_trap() {
    // out-of-bounds slices are traps, reversed ranges are traps
    let src = r#"
import { Logger } from "ink";
offer function main() -> nil {
    let s = "hello";
    let t = s.slice(3, 1);
    Logger::new("view").info(t);
}
"#;
    let (_, trap, _) = run_case(src, 1_000_000);
    assert!(trap.is_some());
}

#[test]
fn array_slices_are_independent_copies() {
    // `v.slice(from, to)` on `[T]` is an ordinary `[T]` sharing the
    // receiver's block: reads go through, the first write on either side
    // copies that side's window, reslicing adds offsets, and for-of walks
    // the slice.
    let src = r#"
import { Logger } from "ink";
offer function main() -> nil {
    let log = Logger::new("win");
    let v: [i32] = [];
    v.push(1); v.push(2); v.push(3); v.push(4);
    let w = v.slice(1, 3);
    log.info(f"[{w[0]} {w[1]}] len={w.len()}");
    w[0] = 20;
    log.info(f"v1={v[1]} w0={w[0]}");
    let w2 = w.slice(0, 1);
    w2[0] = 99;
    log.info(f"v1={v[1]} w0={w[0]} w2={w2[0]}");
    let s = 0;
    for (let x of w) { s += x; }
    log.info(f"s={s}");
    v.push(5);
    log.info(f"wlen={w.len()} vlen={v.len()} v1={v[1]}");
}
"#;
    let (lines, trap, _) = run_case(src, 1_000_000);
    assert_eq!(trap, None);
    assert_eq!(
        lines,
        vec![
            "[2 3] len=2",
            "v1=2 w0=20",
            "v1=2 w0=20 w2=99",
            "s=23",
            "wlen=2 vlen=5 v1=2"
        ]
    );
}

#[test]
fn array_slices_are_growable_and_bounds_checked() {
    // a slice is an ordinary `[T]`: push/pop grow or shrink the slice
    // only (copying its window out first), and its bounds are its own.
    let src = r#"
import { Logger } from "ink";
offer function main() -> nil {
    let log = Logger::new("win");
    let v: [i32] = [];
    v.push(1); v.push(2);
    let w = v.slice(0, 2);
    w.push(3);
    log.info(f"{w.len()} {v.len()} {w[2]}");
    let x = w.pop();
    log.info(f"{x} {w.len()}");
}
"#;
    let (lines, trap, _) = run_case(src, 1_000_000);
    assert_eq!(trap, None);
    assert_eq!(lines, vec!["3 2 3", "3 2"]);

    let src = r#"
import { Logger } from "ink";
offer function main() -> nil {
    let v: [i32] = [];
    v.push(1); v.push(2);
    let w = v.slice(0, 2);
    let x = w[5];
    Logger::new("win").info(f"{x}");
}
"#;
    let (_, trap, _) = run_case(src, 1_000_000);
    assert_eq!(trap.as_deref(), Some("IndexOutOfBounds"));
}

#[test]
fn nil_is_the_empty_type_and_value() {
    // v1.2: `unit` is gone. `nil` names the empty type, its one value,
    // and the pointer null — one word, three seats.
    let src = r#"
struct Node { v: i32 }
export function noop() -> nil { return; }
offer function main() -> nil {
    let u: nil = nil;
    let p: ?Node = nil;
    Logger::new("app").info(f"nil={p == nil} u={u == nil}");
    noop();
}
"#;
    let (lines, trap, _) = run_case(src, 1_000_000);
    assert_eq!(trap, None);
    assert_eq!(lines, vec!["nil=true u=true"]);
}

#[test]
fn retired_unit_name_is_an_ordinary_unknown_type() {
    // the removed `unit` name is an ordinary identifier now: the type
    // position falls to the plain unknown-type diagnostic (the book's
    // `nil` spelling — packages.md — is what a user writes instead)
    let out = compile_bare("offer function main() -> unit { }", "main");
    assert!(out
        .graph
        .diags
        .iter()
        .any(|d| d.msg.contains("unknown type `unit`")));
}

// ---- the capture law: primitives copy, ref-headed bindings share the slot ----

#[test]
fn capture_rebind_inside_the_emit_closure_propagates() {
    // case 1 — a ref-headed binding reassigned inside the emit closure
    // (the member drive that replaced the desugared `for..of` body)
    // shares its slot with the closure: the rebind is visible after
    // the drive (it stayed invisible under the copy law)
    let src = r#"
import { Logger } from "ink";

struct Box2 { v: i32 }

struct Gen {
    n: i32;


    function new(n: i32) -> Self { return Self { n: n }; }
    function iterate(self, emit: function(i32) -> bool) {
        let i = 0;
        while (i < self.n) {
            if (!emit(i)) { return; }
            i += 1;
        }
    }
}

offer function main() -> nil {
    let log = Logger::new("cap");
    let cur = Box2 { v: -1 };
    Gen::new(3).iterate(function (b: i32) -> bool {
        cur = Box2 { v: b * 100 };
        return true;
    });
    log.info(f"last={cur.v}");
}
"#;
    let (lines, trap, _) = run_case(src, 1_000_000);
    assert_eq!(trap, None);
    assert_eq!(lines, vec!["last=200"]);
}

#[test]
fn capture_rebind_after_lambda_creation_is_seen() {
    // case 2 — a lambda that captured a ref-headed binding sees a LATER
    // reassignment of it (the binding shares its slot with the closure)
    let src = r#"
import { Logger } from "ink";
offer function main() -> nil {
    let log = Logger::new("cap");
    let xs: [i32] = [];
    xs.push(1);
    let get = function() -> i32 { return xs.len(); };
    let ys: [i32] = [];
    ys.push(9); ys.push(9);
    xs = ys;
    log.info(f"see={get()}");
}
"#;
    let (lines, trap, _) = run_case(src, 1_000_000);
    assert_eq!(trap, None);
    assert_eq!(lines, vec!["see=2"]);
}

#[test]
fn capture_rebind_inside_lambda_propagates_out() {
    // case 3 — a reassignment INSIDE a lambda is visible to the
    // enclosing frame after the call
    let src = r#"
import { Logger } from "ink";
offer function main() -> nil {
    let log = Logger::new("cap");
    let zs: [i32] = [];
    zs.push(5);
    let set = function() -> bool { let fresh: [i32] = []; zs = fresh; zs.push(7); return true; };
    set();
    log.info(f"len={zs.len()} first={zs[0]}");
}
"#;
    let (lines, trap, _) = run_case(src, 1_000_000);
    assert_eq!(trap, None);
    assert_eq!(lines, vec!["len=1 first=7"]);
}

#[test]
fn primitive_capture_stays_a_copy() {
    // case 4 — PINNED: primitives copy. A lambda reassigning a captured
    // scalar mutates its own frame's copy; the enclosing binding never
    // moves (each call starts from the captured value)
    let src = r#"
import { Logger } from "ink";
offer function main() -> nil {
    let log = Logger::new("cap");
    let count = 0;
    let bump = function() -> i32 { count = count + 1; return count; };
    let a = bump();
    let b = bump();
    log.info(f"inner={a},{b} outer={count}");
}
"#;
    let (lines, trap, _) = run_case(src, 1_000_000);
    assert_eq!(trap, None);
    assert_eq!(lines, vec!["inner=1,1 outer=0"]);
}

#[test]
fn read_only_ref_capture_and_push_through_capture_unchanged() {
    // case 5 — the working cases stay working: a read-only capture and
    // a method mutation through a capture (the handle shares the cell)
    let src = r#"
import { Logger } from "ink";
offer function main() -> nil {
    let log = Logger::new("cap");
    let ws: [i32] = [];
    let add = function(v: i32) -> bool { ws.push(v); return true; };
    add(1); add(2);
    log.info(f"len={ws.len()} first={ws[0]}");
}
"#;
    let (lines, trap, _) = run_case(src, 1_000_000);
    assert_eq!(trap, None);
    assert_eq!(lines, vec!["len=2 first=1"]);
}

#[test]
fn nested_member_drives_share_slots() {
    // case 6 — nested member drives (the emit closures that replaced
    // the desugared loops): a rebind in the inner body (and one in the
    // outer body, read by the inner) propagates through the two
    // closure frames to the outermost binding
    let src = r#"
import { Logger } from "ink";

struct Box2 { v: i32 }

struct Gen {
    n: i32;


    function new(n: i32) -> Self { return Self { n: n }; }
    function iterate(self, emit: function(i32) -> bool) {
        let i = 0;
        while (i < self.n) {
            if (!emit(i)) { return; }
            i += 1;
        }
    }
}

offer function main() -> nil {
    let log = Logger::new("cap");
    let picked = Box2 { v: -1 };
    Gen::new(2).iterate(function (a: i32) -> bool {
        Gen::new(2).iterate(function (b: i32) -> bool {
            if (b == 1) { picked = Box2 { v: a * 10 + b }; }
            return true;
        });
        return true;
    });
    log.info(f"picked={picked.v}");
    let shared: [i32] = [];
    shared.push(0);
    Gen::new(2).iterate(function (a: i32) -> bool {
        let fresh: [i32] = [];
        shared = fresh;
        Gen::new(2).iterate(function (b: i32) -> bool {
            shared.push(a * 10 + b);
            return true;
        });
        return true;
    });
    log.info(f"len={shared.len()} last={shared[shared.len()-1]}");
}
"#;
    let (lines, trap, _) = run_case(src, 2_000_000);
    assert_eq!(trap, None);
    assert_eq!(lines, vec!["picked=11", "len=2 last=11"]);
}

#[test]
fn sugar_law_fused_loop_and_member_drive_agree() {
    // case 7 — a stashed lambda capturing the per-element binding sees
    // the value current at call time — the last element — in BOTH
    // forms: the fused loop's var (ONE variable reassigned per
    // iteration) and the member drive's emit parameter (fresh per
    // call, the last stash winning)
    let src = r#"
import { Logger } from "ink";

struct Count3 {


    function new() -> Self { return Self { }; }
    function iterate(self, emit: function(i32) -> bool) {
        emit(7); emit(8); emit(9);
        return;
    }
}

offer function main() -> nil {
    let log = Logger::new("cap");
    let grab: ?(function() -> i32) = nil;
    let src: [i32] = [7, 8, 9];
    for (let x of src) {
        grab = function() -> i32 { return x; };
    }
    let fused = grab!();
    let grab2: ?(function() -> i32) = nil;
    Count3::new().iterate(function (y: i32) -> bool {
        grab2 = function() -> i32 { return y; };
        return true;
    });
    let desug = grab2!();
    log.info(f"fused={fused} desug={desug}");
}
"#;
    let (lines, trap, _) = run_case(src, 2_000_000);
    assert_eq!(trap, None);
    assert_eq!(lines, vec!["fused=9 desug=9"]);
}

#[test]
fn the_main_convention_is_retired_pub_main_is_not_host_callable() {
    // the S12b hole, closed by construction: `pub fn main` used to join
    // the export table WITHOUT the crossing check and trapped at the
    // boundary (a record return compiled, exported, then died at call).
    // The convention is gone: a `pub fn main` is library surface only —
    // it compiles, it is callable from rut, and the export table (the
    // host-callable surface) carries only `offer function`s.
    let src = r#"
struct Point { x: i32; y: i32 }

export function main() -> Point {
    return Point { x: 1, y: 2 };
}
"#;
    let out = compile(src, "main");
    assert!(
        out.graph.diags.is_empty(),
        "`pub fn main` is an ordinary pub fn — it still compiles: {:?}",
        out.graph.diags.iter().map(|d| &d.msg).collect::<Vec<_>>()
    );
    let prog = out.graph.program.as_ref().expect("program").clone();
    assert!(
        prog.offer("main").is_none(),
        "`pub fn main` is no offer — the host cannot call it"
    );
    assert!(
        prog.offers.is_empty(),
        "no offer fns declared — the offer table is empty: {:?}",
        prog.offers
            .iter()
            .map(|(n, _)| n.to_string())
            .collect::<Vec<_>>()
    );

    // the same shape spelled `offer function main` IS the host-callable door —
    // and the crossing rule is the wall in that door now: a record
    // return rejects at the declaration (the S12b shape is
    // unconstructible through either spelling), a crossable signature
    // exports
    let record = r#"
struct Point { x: i32; y: i32 }

offer function main() -> Point {
    return Point { x: 1, y: 2 };
}
"#;
    let out = compile(record, "main");
    assert!(
        out.graph
            .diags
            .iter()
            .any(|d| d.msg.contains("returns `Point`")),
        "a named-record return rejects at the declaration: {:?}",
        out.graph.diags.iter().map(|d| &d.msg).collect::<Vec<_>>()
    );

    let good = r#"
offer function main() -> (i32, i32) {
    return (1, 2);
}
"#;
    let out = compile(good, "main");
    assert!(
        out.graph.diags.is_empty(),
        "the crossable twin compiles: {:?}",
        out.graph.diags.iter().map(|d| &d.msg).collect::<Vec<_>>()
    );
    let prog = out.graph.program.as_ref().expect("program").clone();
    assert!(
        prog.offer("main").is_some(),
        "`offer function main` is the offer the host calls"
    );
}

#[test]
fn struct_field_init_shorthand_compiles_and_runs() {
    // `Task { id, .. }` means `Task { id: id, .. }` — the parser
    // desugars the field-init shorthand to a like-named value read, so
    // the COMPILED values (not just the parse) must come out identical
    let src = r#"
struct Task {
    id: i32;
    title: str;
    completed: bool;
}
offer function main() -> nil {
    let id = 41 + 1;
    let t = Task { id, title: "Eat an apple", completed: false };
    Logger::new("app").info(f"{t.id} {t.title} {t.completed}");
}
"#;
    let (lines, trap, _) = run_case(src, 1_000_000);
    assert_eq!(trap, None);
    assert_eq!(lines, vec!["42 Eat an apple false"]);
}

// ---- loop variables + the const law — the CLI e2e lane's pins ----
//
// Mutability is the default; `const` is the shallow opt-out. The law's
// shapes map here as:
//
//   1. for-of field write through a plain loop var — the user's todo
//      snippet verbatim (`toggle_task` + `format_list`), the canonical
//      happy path, run end to end below.
//   2. for-of plain `let` field write compiles (the default's proof)
//      — for_of_plain_let_field_write_compiles.
//   3. for-of `const` whole-var reassign → the const-law error
//      (for_of_const_whole_var_reassign_is_refused; driver twin:
//      rut-driver/tests/const_law.rs::
//      for_of_const_whole_var_reassign_is_refused).
//   4. for-c body assigns the induction var → legal (the loop's
//      update machinery is not user reassignment) —
//      for_c_body_assignment_compiles.
//   5. `const` in a for-c header → refused at parse (the induction
//      variable is reassigned by the loop) —
//      for_c_const_header_is_refused; driver twin:
//      const_law.rs::for_c_const_header_is_refused.
//   6. `for (let i = 0; ..)` works end to end — already pinned in
//      this lane by case4_sieve and case8_fuel_traps_and_parks;
//      cross-referenced, not duplicated.
//   7. the capture law × const: a closure's reassign of a captured
//      `const` refuses (closure_capture_of_const_reassign_is_refused;
//      driver twin: const_law.rs::closure_capture_of_const_reassign_is_refused);
//      a write THROUGH a captured binding lands in the shared cell
//      (closure_capture_of_mut_loop_var_writes_through_the_shared_cell).
//   8. async for-of — pinned at the driver level
//      (const_law.rs::async_for_of_const_var_runs /
//      async_for_of_const_reassign_diagnoses, compile → link → verify
//      → VM → async drive through the futures pair); this lane mounts
//      no async host world, so duplicating that harness 1:1 would buy
//      nothing — cross-referenced, not duplicated.
//   9. fmt: `const` survives parse→fmt→parse — pinned in
//      rut-fmt/tests/pin.rs::loop_header_const_survives_parse_fmt_parse
//      (byte-level round-trip + idempotence) and VM-verified in
//      rut-fmt/tests/semantic_equiv.rs::loop_header_const_survives_formatting.

/// The canonical happy path: the user's todo snippet verbatim. The
/// loop variable is mutable by default, so `task.completed =
/// !task.completed` is legal — and the write must land on the STORED
/// elements, so the format after the toggle sees the flipped flags.
#[test]
fn loop_todo_toggle_and_format_list_end_to_end() {
    let src = r#"
import { Logger } from "ink";

struct Task {
    title: str;
    completed: bool;
}

struct TodoList {
    tasks: [Task];


    function new() -> Self { return Self { tasks: [] }; }
    function add(self, title: str) -> nil { self.tasks.push(Task { title: title, completed: false }); }
    function toggle_task(self) -> nil {
        for (let task of self.tasks) { task.completed = !task.completed; }
    }
    function format_list(self) -> str {
        let out = "";
        for (let task of self.tasks) {
            let mark = if (task.completed) { "[x] " } else { "[ ] " };
            out = f"{out}{mark}{task.title}";
        }
        return out;
    }
}

offer function main() -> nil {
    let log = Logger::new("todo");
    let list = TodoList::new();
    list.add("buy milk");
    list.add("walk dog");
    list.add("write rut");
    log.info(list.format_list());
    list.toggle_task();
    log.info(list.format_list());
}
"#;
    let (lines, trap, _) = run_case(src, 1_000_000);
    assert_eq!(trap, None);
    assert_eq!(
        lines,
        vec![
            "[ ] buy milk[ ] walk dog[ ] write rut",
            "[x] buy milk[x] walk dog[x] write rut",
        ]
    );
}

#[test]
fn for_of_plain_let_field_write_compiles() {
    // the loop variable is mutable by default: a field write through it
    // compiles clean (no header flag to spell)
    let src = r#"
struct Task { completed: bool }
offer function main() -> nil {
    let tasks = [Task { completed: false }];
    for (let t of tasks) {
        t.completed = true;
    }
}
"#;
    let out = compile(src, "main");
    assert!(
        out.graph.diags.is_empty(),
        "the field write is legal: {:?}",
        out.graph.diags
    );
    assert!(out.graph.program.is_some());
}

#[test]
fn for_of_const_whole_var_reassign_is_refused() {
    // the const element view refuses the binding's own reassignment
    let src = r#"
struct Task { completed: bool }
offer function main() -> nil {
    let tasks = [Task { completed: false }];
    for (const t of tasks) {
        t = Task { completed: true };
    }
}
"#;
    let out = compile(src, "main");
    assert!(
        out.graph
            .diags
            .iter()
            .any(|d| d.msg.contains("a `const` binding is not reassignable")),
        "want the const-law diag: {:?}",
        out.graph.diags
    );
    assert!(out.graph.program.is_none());
}

#[test]
fn for_c_body_assignment_compiles() {
    // the induction var is mutable: the BODY assigning it compiles
    let src = r#"
offer function main() -> nil {
    let n = 3;
    for (let i = 0; n > 0; i) {
        i = i + 1;
        n -= 1;
    }
}
"#;
    let out = compile(src, "main");
    assert!(
        out.graph.diags.is_empty(),
        "the body assignment is legal: {:?}",
        out.graph.diags
    );
    assert!(out.graph.program.is_some());
}

#[test]
fn for_c_const_header_is_refused() {
    // the induction variable is reassigned by the loop itself — `const`
    // in a for-c header refuses at parse (the one dedicated diag)
    let src = r#"
offer function main() -> nil {
    for (const i = 0; i < 3; i += 1) {
        Logger::new("law").info(f"{i}");
    }
}
"#;
    let out = compile(src, "main");
    assert!(
        out.graph
            .diags
            .iter()
            .any(|d| d.msg.contains("reassigned by the loop")),
        "want the for-c const refusal: {:?}",
        out.graph.diags
    );
    assert!(out.graph.program.is_none());
}

#[test]
fn closure_capture_of_mut_loop_var_writes_through_the_shared_cell() {
    // the lambda's write through the captured `f` must land on the
    // stored element: the capture pools the loop var's shared cell (the
    // promotion machinery is unchanged; the capture inherits the
    // header's mut)
    let src = r#"
import { Logger } from "ink";
struct Flag { on: bool }
offer function main() -> nil {
    let log = Logger::new("cap");
    let flags = [Flag { on: false }];
    for (let f of flags) {
        let set = function () -> bool { f.on = true; return f.on; };
        set();
    }
    log.info(f"on={flags[0].on}");
}
"#;
    let (lines, trap, _) = run_case(src, 1_000_000);
    assert_eq!(trap, None);
    assert_eq!(lines, vec!["on=true"]);
}

#[test]
fn closure_capture_of_const_reassign_is_refused() {
    // the capture inherits the const flag: the closure frame's reassign
    // of the captured binding refuses through the shared const lane
    let src = r#"
offer function main() -> nil {
    const base = 10;
    let bump = function () -> i32 {
        base = base + 1;
        return base;
    };
    bump();
}
"#;
    let out = compile(src, "main");
    assert!(
        out.graph
            .diags
            .iter()
            .any(|d| d.msg.contains("a `const` binding is not reassignable")),
        "want the const-law refusal for the captured const: {:?}",
        out.graph.diags
    );
    assert!(out.graph.program.is_none());
}
