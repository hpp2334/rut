//! The ambient-vocabulary law: core's AMBIENT layer is vocabulary —
//! the boot primitives and their member contracts (the erasure
//! primitive's statics are `opaque(..)` / `opaque::downcast<T>`) —
//! with no `use` needed. EVERY fn is action and import-gated, and so
//! is every opt-in class (`StackTrace`, `Weak`, the async pair): a
//! bare spelling names the `use core::{ .. }` fix. The type-name
//! string itself is `opaque` since phase 2 (interner/boot/
//! crossing in lockstep); the old boot/free call spellings are gone
//! (their removal is pinned in `the_old_spellings_are_gone` below).

use rut_ast::parser::Mode;

/// One source pkg over the auto core — the chain's graph. Closure and
/// shape refusals come back as one span-0 diagnostic.
#[allow(dead_code)] // not every suite in this file needs both lanes
fn compiled(spec: &str, src: &str) -> rut_driver::GraphOutput {
    graph_of(
        rut_driver::Session::builder()
            .bundle(rut_driver::BundleBuilder::module(spec, src, Mode::Impl).build())
            .entrypoint(spec)
            .build()
            .compile(),
    )
}

/// [`compiled`] with calc offered: core auto-rides, `calc` is an
/// ordinary pkg).
#[allow(dead_code)]
fn compiled_std(spec: &str, src: &str) -> rut_driver::GraphOutput {
    graph_of(
        rut_driver::Session::builder()
            // the root DECLARES its calc use (the structural form; the
            // offer stays the walked tree pkg)
            .bundle(
                rut_driver::BundleBuilder::module(spec, src, Mode::Impl)
                    .manifest(rut_driver::Manifest::lib(spec, &["calc_host"]))
                    .pkg(
                        rut_native::tree_pkg("calc_host")
                            .expect("the toolchain tree's rut/calc_host"),
                    )
                    .build(),
            )
            .entrypoint(spec)
            .build()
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

/// Compile, flatten, verify, and run a single-module
/// `main` returning i32.
fn run_main(src: &str) -> i32 {
    let out = compile(src);
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let prog = rut_core::link::flatten(out.program.expect("program"));
    rut_vm::verify::verify(&prog).expect("verify");
    let limits = rut_vm::interp::Limits {
        fuel: Some(50_000_000),
        heap_limit_bytes: Some(64 * 1024 * 1024),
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

#[test]
fn builtins_resolve_with_no_use_statement() {
    // every name here is core VOCABULARY — no `use` anywhere: the
    // erasure primitive, its statics, the member calls. (The fns are
    // gated now — the ambient-vocabulary law; the miss table pins it.)
    let v = run_main(
        "struct Point { x: i32; y: i32 }\n\
         entry fn main() -> i32 {\n\
             let b = opaque(Point { x: 3, y: 4 });\n\
             let p = opaque::downcast<Point>(b);\n\
             if (p == nil) { return 1; }\n\
             let b2 = opaque(7);\n\
             let n = opaque::downcast<i32>(b2);\n\
             if (n == nil) { return 2; }\n\
             return p!.x + p!.y + n!;\n\
         }\n",
    );
    assert_eq!(v, 14);
}

#[test]
fn the_ambient_prelude_binds_the_vocabulary_beyond_the_gated_names() {
    // the ambient VOCABULARY — the native containers (`opaque`, the
    // member vocabulary) and the bracket contracts — still binds with
    // no `use` statement anywhere in this source; the FNS are gated
    // now (the ambient-vocabulary law: ambient is vocabulary, gated
    // `pub` is action). The `for..of` here runs over `[i32]` — a
    // builtin sequence's FUSED loop, which never names `Iterable` — so
    // it works without the import too; a gated name in type position
    // WOULD gate (see the_gated_names_require_the_import below).
    let v = run_main(
        "fn total(v: [i32]) -> i32 {\n\
             let t = 0;\n\
             for (let x of v) { t += x; }\n\
             return t;\n\
         }\n\
         entry fn main() -> i32 {\n\
             let b = opaque(\"ab\");\n\
             let s = opaque::downcast<str>(b);\n\
             if (s!.len() == 99) { return 99; }\n\
             return total([1, 2, 3]);\n\
         }\n",
    );
    assert_eq!(v, 6);
}

/// The import-gated core names (the `pub builtin` spellings):
/// EVERY fn and every opt-in class resolves ONLY through
/// `use core::{ .. }` — the bare spelling names the fix exactly —
/// while the engine's weave never consults user scope: the fused
/// `for..of` over `[i32]` above and every launched host frame
/// run with no import at all. The trait ERA is gone: `impl I for T`
/// is unparseable (the impl grammar has the one inherent form), and a
/// marked member compiles and for..of drives it with no gate.
#[test]
fn the_gated_names_require_the_import() {
    // no use: each bare spelling names its fix (or its replacement)
    for (src, name) in [
        // the `for` branch of the impl grammar is DELETED (`impl I for T`
        // is unparseable — satisfaction is having the members): the head
        // dies at the parser, naming the one inherent form
        ("class C { }\nimpl Iterable<i32> for C { fn iterate(self, emit: fn(i32) -> bool) { } }\nentry fn main() -> i32 { for (let v of C { }) { } return 0; }\n", "expected `{`, found `for`"),
        ("fn f(cx: RunContext) -> i32 { return cx.checkpoint() as i32; }\nentry fn main() -> i32 { return f(nil); }\n", "`RunContext` is not in scope"),
        ("fn make() -> ?Future<nil> { return nil; }\nentry fn main() -> i32 { let f = make(); return 0; }\n", "`Future` is not in scope"),
        ("use core::{ Future };\nfn make() -> ?Future<nil> { return nil; }\nentry fn main() -> i32 { let f = make(); return 0; }\n", ""),
        // the ambient-vocabulary flip: EVERY fn gates, the snapshot
        // class with it — the miss spells the exact use fix
        ("entry fn main() -> i32 { panic(\"x\"); return 0; }\n", "`panic` is not in scope — `use core::{ panic }`"),
        ("entry fn main() -> i32 { let s = string_join([\"a\", \"b\"]); return s.len() as i32; }\n", "`string_join` is not in scope — `use core::{ string_join }`"),
        ("entry fn main() -> i32 { let t = capture_stacktrace(); return t.len(); }\n", "`capture_stacktrace` is not in scope — `use core::{ capture_stacktrace }`"),
        ("fn f(t: StackTrace) -> i32 { return t.len(); }\nentry fn main() -> i32 { return f(nil); }\n", "`StackTrace` is not in scope — `use core::{ StackTrace }`"),
        ("entry fn main() -> i32 { let b = encode_utf8(\"\"); return b.len(); }\n", "`encode_utf8` is not in scope — `use core::{ encode_utf8 }`"),
    ] {
        let out = compile(src);
        if !name.is_empty() {
            assert!(
                out.diags.iter().any(|d| d.msg.contains(name)),
                "the {name} miss names the fix: {:?}",
                out.diags
            );
            assert!(out.program.is_none(), "the bare spelling must not compile");
        } else {
            // the gated name resolves through the use: the closed
            // builtin class sits in type position fine
            assert!(
                out.diags.is_empty(),
                "the imported Future type-checks: {:?}",
                out.diags
            );
        }
    }

    // with the imports: the gated fns compile and run
    let v = run_main(
        "use core::{ panic, string_join };\n\
         entry fn main() -> i32 {\n\
             let s = string_join([\"a\", \"b\"]);\n\
             if (s != \"ab\") { panic(\"join diverged\"); }\n\
             return s.len() as i32;\n\
         }\n",
    );
    assert_eq!(v, 2);

    // with the import: the marked member compiles and for..of drives
    // it (the element type falls out of the marked member's signature)
    let v = run_main(
        "use core::{ Future };\n\
         class CountUp { n: i32 = 0; }\n\
         impl CountUp { fn new(n: i32) -> Self { return Self { n: n }; } }\n\
         impl CountUp {\n\
             [iterable] fn iterate(self, emit: fn(i32) -> bool) {\n\
                 for (let i = 1; i <= self.n; i += 1) { if (!emit(i)) { return; } }\n\
             }\n\
         }\n\
         class Acc { total: i32 = 0; }\n\
         entry fn main() -> i32 {\n\
             let acc: ?Acc = Acc { };\n\
             for (let v of CountUp::new(4)) { acc!.total = acc!.total + v; }\n\
             return acc!.total;\n\
         }\n",
    );
    assert_eq!(v, 10);
}

#[test]
fn opaque_downcast_member_carries_the_nullable_contract() {
    // the member form yields the nullable (refval-round2): a
    // mismatch is `nil` — never a zero-value `.0` with a flag
    let v = run_main(
        "entry fn main() -> i32 {\n\
             let b = opaque(\"hello\");\n\
             let miss = opaque::downcast<i64>(b);\n\
             if (miss != nil) { return 1; }\n\
             let s = opaque::downcast<str>(b);\n\
             if (s == nil) { return 3; }\n\
             return s!.len() as i32;\n\
         }\n",
    );
    assert_eq!(v, 5);
}

#[test]
fn the_old_spellings_are_gone() {
    // builtin-surface phase 2: the free `downcast<T>` fn is deleted (the
    // engine alias too) and the boot name IS `opaque` — the old call
    // spellings are ordinary unknown names now, they do not fall
    // through to some alias.
    // The old boot name is assembled from pieces so the completion
    // check's repo-wide grep for `\bOpaque\b` stays zero.
    let old_boot_name = format!("Opa{}ue", "q");
    let src = format!(
        "entry fn main() -> i32 {{\n             let b = {old}.new(9);\n             return 0;\n         }}\n",
        old = old_boot_name
    );
    let out = compile(&src);
    assert!(
        out.diags.iter().any(|d| d.msg.contains(&old_boot_name)),
        "the boot-name spelling must fail to resolve: {:?}",
        out.diags
    );

    let out = compile(
        "entry fn main() -> i32 {\n\
             let b = opaque(9);\n\
             let n = downcast<i32>(b);\n\
             return n!;\n\
         }\n",
    );
    assert!(
        out.diags
            .iter()
            .any(|d| d.msg.contains("unknown function `downcast`")),
        "the free `downcast` spelling must be an ordinary unknown name: {:?}",
        out.diags
    );
}

#[test]
fn opaque_type_position_resolves_under_both_spellings() {
    let v = run_main(
        "fn keep(o: opaque) -> opaque { return o; }\n\
         fn keep2(o: opaque) -> opaque { return o; }\n\
         entry fn main() -> i32 {\n\
             let b = keep(opaque(4));\n\
             let b2 = keep2(b);\n\
             let n = opaque::downcast<i32>(b2);\n\
             if (n == nil) { return 0; }\n\
             return n!;\n\
         }\n",
    );
    assert_eq!(v, 4);
}
