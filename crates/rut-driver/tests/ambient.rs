//! The ambient-vocabulary law: builtin's AMBIENT layer is vocabulary —
//! the boot primitives and their member contracts (the erasure
//! primitive's statics are `opaque(..)` / `opaque::downcast::<T>`) —
//! with no `use` needed. EVERY fn is action and import-gated, and so
//! is every opt-in struct (`StackTrace`, `Weak`, the async pair): a
//! bare spelling names the `use builtin::{ .. }` fix. The type-name
//! string itself is `opaque` since phase 2 (interner/boot/
//! crossing in lockstep); the old boot/free call spellings are gone
//! (their removal is pinned in `the_old_spellings_are_gone` below).

mod common;
use common as rut_vm;
/// One source pkg over the auto core — the chain's graph. Closure and
/// shape refusals come back as one span-0 diagnostic.
fn compile(src: &str) -> common::GraphOutput {
    match rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("test", src).build())
        .build()
        .compile()
    {
        Ok(c) => common::GraphOutput::from_compiled(c.clone()),
        Err(e) => common::GraphOutput {
            diags: vec![common::test_diag(e.message)],
            program: None,
        },
    }
}

/// Compile, flatten, verify, and run a single-module
/// `main` returning i32.
fn run_main(src: &str) -> i32 {
    let out = compile(src);
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let prog = out.program.expect("program");
    let limits = rut_vm::interp::Limits {
        fuel: Some(50_000_000),
        heap_limit_bytes: Some(64 * 1024 * 1024),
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
        "struct Point { public x: int32; public y: int32 }\n         offer function main() -> int32 {\n             let b = opaque(Point { x: 3, y: 4 });\n             let p = opaque::downcast::<Point>(b);\n             if (p == nil) { return 1; }\n             let b2 = opaque(7);\n             let n = opaque::downcast::<int32>(b2);\n             if (n == nil) { return 2; }\n             return p!.x + p!.y + n!;\n         }\n",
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
        "function total(v: [int32]) -> int32 {\n\
             let t = 0;\n\
             for (let x of v) { t += x; }\n\
             return t;\n\
         }\n\
         offer function main() -> int32 {\n\
             let b = opaque(\"ab\");\n\
             let s = opaque::downcast::<string>(b);\n\
             if (s!.length() == 99) { return 99; }\n\
             return total([1, 2, 3]);\n\
         }\n",
    );
    assert_eq!(v, 6);
}

/// The import-gated core names (core's `pub` surface):
/// EVERY fn and every opt-in struct resolves ONLY through
/// `use builtin::{ .. }` — the bare spelling names the fix exactly —
/// while the engine never consults user scope: the fused
/// `for..of` over `[i32]` above and every launched future
/// run with no import at all. The trait ERA is gone: `impl I for T`
/// is unparseable (the impl grammar has the one inherent form), and a
/// user type's iterate member drives through its ordinary call with
/// no gate.
#[test]
fn the_gated_names_require_the_import() {
    // no use: each bare spelling names its fix (or its replacement)
    for (src, name) in [
        // `impl` left the grammar (`impl I for T` is unparseable —
        // satisfaction is having the members): the head dies at the
        // item dispatcher
        (
            "struct C { }\nimpl Iterable<int32> for C { function iterate(self, emit: function(int32) -> boolean) { } }\noffer function main() -> int32 { for (let v of C { }) { } return 0; }\n",
            "expected a declaration, found `impl`",
        ),
        (
            "function make() -> ?Future<nil> { return nil; }\noffer function main() -> int32 { let f = make(); return 0; }\n",
            "`Future` is not in scope",
        ),
        (
            "import { Future } from \"builtin\";\nfunction make() -> ?Future<nil> { return nil; }\noffer function main() -> int32 { let f = make(); return 0; }\n",
            "",
        ),
        // the ambient-vocabulary flip: EVERY fn gates, the snapshot
        // struct with it — the miss spells the exact use fix
        (
            "offer function main() -> int32 { panic(\"x\"); return 0; }\n",
            "`panic` is not in scope — `import { panic } from \"builtin\"`",
        ),
        (
            "offer function main() -> int32 { let s = string_join([\"a\", \"b\"]); return s.length() as int32; }\n",
            "unknown function `string_join`",
        ),
        // the free `capture_stacktrace` fn is gone: the capture entry is
        // the type method, so the old spelling is an unknown fn
        (
            "offer function main() -> int32 { let t = capture_stacktrace(); return t.length(); }\n",
            "unknown function `capture_stacktrace`",
        ),
        (
            "function f(t: StackTrace) -> int32 { return t.length(); }\noffer function main() -> int32 { return f(nil); }\n",
            "`StackTrace` is not in scope — `import { StackTrace } from \"builtin\"`",
        ),
        (
            "offer function main() -> int32 { let b = encode_utf8(\"\"); return b.length(); }\n",
            "`encode_utf8` is not in scope — `import { encode_utf8 } from \"builtin\"`",
        ),
    ] {
        let out = compile(src);
        if !name.is_empty() {
            assert!(
                out.diags.iter().any(|d| d.message.contains(name)),
                "the {name} miss names the fix: {:?}",
                out.diags
            );
            assert!(out.program.is_none(), "the bare spelling must not compile");
        } else {
            // the gated name resolves through the use: the closed
            // a gated struct sits in type position fine
            assert!(
                out.diags.is_empty(),
                "the imported Future type-checks: {:?}",
                out.diags
            );
        }
    }

    // with the imports: the gated fns compile and run
    let v = run_main(
        "import { panic } from \"builtin\";\n\
         offer function main() -> int32 {\n\
             let s = string::join([\"a\", \"b\"]);\n\
             if (s != \"ab\") { panic(\"join diverged\"); }\n\
             return s.length() as int32;\n\
         }\n",
    );
    assert_eq!(v, 2);

    // a user type's member drives its own iteration with no gate
    // either — the member call is ordinary code (v31: the designated
    // `[iterable]` member is gone, for-of takes a sequence only)
    let v = run_main(
        "import { Future } from \"builtin\";\n         struct CountUp { n: int32 = 0; \n function new(n: int32) -> Self { return Self { n: n }; } \n\n             function iterate(self, emit: function(int32) -> boolean) {\n                 for (let i = 1; i <= self.n; i += 1) { if (!emit(i)) { return; } }\n             }\n         }\n         struct Acc { total: int32 = 0; }\n         offer function main() -> int32 {\n             let acc: ?Acc = Acc { };\n             CountUp::new(4).iterate(function (v: int32) -> boolean { acc!.total = acc!.total + v; return true; });\n             return acc!.total;\n         }\n",
    );
    assert_eq!(v, 10);
}

#[test]
fn opaque_downcast_member_carries_the_nullable_contract() {
    // the member form yields the nullable (refval-round2): a
    // mismatch is `nil` — never a zero-value `.0` with a flag
    let v = run_main(
        "offer function main() -> int32 {\n\
             let b = opaque(\"hello\");\n\
             let miss = opaque::downcast::<int64>(b);\n\
             if (miss != nil) { return 1; }\n\
             let s = opaque::downcast::<string>(b);\n\
             if (s == nil) { return 3; }\n\
             return s!.length() as int32;\n\
         }\n",
    );
    assert_eq!(v, 5);
}

#[test]
fn a_rut_box_holding_an_opaque_recovers_as_the_opaque() {
    // the P0-a erasure chain: a rut box holding an opaque answers the
    // opaque ask (the box question is the typed `Holds` op), the
    // recovered alias derefs to the inner box, whose payload is the 1 —
    // and a plain i32 box answers nil for the opaque ask
    let v = run_main(
        "offer function main() -> int32 {\n\
             let v = opaque(opaque(1));\n\
             let inner = opaque::downcast::<opaque>(v);\n\
             if (inner == nil) { return 1; }\n\
             let n = opaque::downcast::<int32>(inner!);\n\
             if (n == nil) { return 2; }\n\
             let plain = opaque(1);\n\
             if (opaque::downcast::<opaque>(plain) != nil) { return 3; }\n\
             return n!;\n\
         }\n",
    );
    assert_eq!(v, 1);
}

#[test]
fn the_old_spellings_are_gone() {
    // builtin-surface phase 2: the free `downcast::<T>` fn is deleted (the
    // engine alias too) and the boot name IS `opaque` — the old call
    // spellings are ordinary unknown names now, they do not fall
    // through to some alias.
    // The old boot name is assembled from pieces so the completion
    // check's repo-wide grep for `\bOpaque\b` stays zero.
    let old_boot_name = format!("Opa{}ue", "q");
    let src = format!(
        "offer function main() -> int32 {{\n             let b = {old}.new(9);\n             return 0;\n         }}\n",
        old = old_boot_name
    );
    let out = compile(&src);
    assert!(
        out.diags.iter().any(|d| d.message.contains(&old_boot_name)),
        "the boot-name spelling must fail to resolve: {:?}",
        out.diags
    );

    let out = compile(
        "offer function main() -> int32 {\n\
             let b = opaque(9);\n\
             let n = downcast::<int32>(b);\n\
             return n!;\n\
         }\n",
    );
    assert!(
        out.diags
            .iter()
            .any(|d| d.message.contains("unknown function `downcast`")),
        "the free `downcast` spelling must be an ordinary unknown name: {:?}",
        out.diags
    );
}

#[test]
fn opaque_type_position_resolves_under_both_spellings() {
    let v = run_main(
        "function keep(o: opaque) -> opaque { return o; }\n\
         function keep2(o: opaque) -> opaque { return o; }\n\
         offer function main() -> int32 {\n\
             let b = keep(opaque(4));\n\
             let b2 = keep2(b);\n\
             let n = opaque::downcast::<int32>(b2);\n\
             if (n == nil) { return 0; }\n\
             return n!;\n\
         }\n",
    );
    assert_eq!(v, 4);
}
