//! The codec family's gate: `encode_utf8` / `decode_utf8` /
//! `decode_utf8_lossy` — the str↔bytes conversions as free fns (the
//! ambient-vocabulary law: the retired `str.encode`/`bytes.decode`
//! members' named, import-gated replacements; the members are GONE,
//! pinned at the foot of this file). The strict
//! decode's law: an error channel, `(str, nil)` on success and
//! `(nil, "invalid UTF-8 at octet {i}")` on failure — exactly one leg
//! non-nil; the lossy decode is U+FFFD substitution (the old
//! `bytes.decode` behavior under an explicit name).

fn compiled(spec: &str, src: &str) -> rut_compiler::GraphOutput {
    graph_of(
        rut_driver::Session::builder()
            .bundle(rut_driver::BundleBuilder::module(spec, src).build())
            .build()
            .compile(),
    )
}

#[allow(dead_code)]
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

/// Compile-only harness: keeps the IR dump for the lowering assertions.
fn compile_program(src: &str) -> rut_driver::Compiled {
    rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("test", src).build())
        .build()
        .compile()
        .expect("the module composes")
}

/// Compile, flatten, verify, and build the VM — entries answer strings.
fn make_vm(src: &str) -> rut_vm::interp::Vm {
    let out = compiled("app_main", src);
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let prog = out.program.expect("linked program");
    let flat = prog;
    let limits = rut_vm::interp::Limits {
        fuel: Some(2_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
    };
    rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(flat))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm")
}

fn run_main(src: &str) -> String {
    make_vm(src).call::<_, String>("main", ()).expect("run")
}

fn run_main_i32(src: &str) -> i32 {
    make_vm(src).call::<_, i32>("main", ()).expect("run")
}

// ---- encode_utf8 ----

/// The roundtrip: `encode_utf8("héllo")` is 6 octets (é encodes as a
/// pair), equals the member's octets, and decodes back — through both
/// decoders — to the input.
#[test]
fn encode_utf8_roundtrips() {
    let v = run_main(
        "import { encode_utf8, decode_utf8, decode_utf8_lossy } from \"builtin\";\n\
         offer function main() -> str {\n\
             let s = \"héllo\";\n\
             let b = encode_utf8(s);\n\
             let (back, e) = decode_utf8(b);\n\
             if (e != nil) { return \"err\"; }\n\
             if (back == nil) { return \"nil\"; }\n\
             let lossy = decode_utf8_lossy(b);\n\
             let empty = encode_utf8(\"\");\n\
             return f\"{b.len()}:{b == encode_utf8(s)}:{back!}:{lossy}:{empty.len()}\";\n\
         }\n",
    );
    assert_eq!(
        v, "6:true:héllo:héllo:0",
        "the octet count, the same walker's bytes, and both decodes agree"
    );
}

// ---- decode_utf8: the strict law ----

/// Success pin: `("héllo", nil)` — exactly one leg non-nil, the str leg
/// the whole input. A WINDOW input reads through (the view law — the
/// same `is_bytes_cell` shape the bytes natives run), and the empty
/// input is `(Some "", nil)` — zero octets are VALID UTF-8.
#[test]
fn decode_utf8_success_pin() {
    let v = run_main(
        "import { decode_utf8, encode_utf8 } from \"builtin\";\n\
         offer function main() -> str {\n\
             let (s, e) = decode_utf8(encode_utf8(\"héllo\"));\n\
             if (e != nil) { return \"unexpected-err\"; }\n\
             if (s == nil) { return \"unexpected-nil\"; }\n\
             let (w, we) = decode_utf8(encode_utf8(\"abcd\").slice(1, 3));\n\
             if (we != nil) { return \"win-err\"; }\n\
             if (w == nil) { return \"win-nil\"; }\n\
             let (m, me) = decode_utf8(bytes::from([]));\n\
             if (me != nil) { return \"empty-err\"; }\n\
             if (m == nil) { return \"empty-nil\"; }\n\
             return f\"{s!}|{w!}|{m!}\";\n\
         }\n",
    );
    assert_eq!(v, "héllo|bc|", "the success leg is the decoded str");
}

/// Failure pins: the EXACT message, the 0-based index of the first
/// offending octet (`valid_up_to`). A lone 0xFF after one valid octet
/// names octet 1; a truncated 4-octet lead names octet 0.
#[test]
fn decode_utf8_failure_pins_the_exact_octet() {
    let v = run_main(
        "import { decode_utf8 } from \"builtin\";\n\
         offer function main() -> str {\n\
             let (s, e) = decode_utf8(bytes::from([104, 255, 108]));\n\
             if (s != nil) { return \"unexpected-str\"; }\n\
             if (e == nil) { return \"unexpected-nil\"; }\n\
             return e!;\n\
         }\n",
    );
    assert_eq!(
        v, "invalid UTF-8 at octet 1",
        "the error leg names the first offending octet"
    );

    let v = run_main(
        "import { decode_utf8 } from \"builtin\";\n\
         offer function main() -> str {\n\
             let (s, e) = decode_utf8(bytes::from([240, 159]));\n\
             if (s != nil) { return \"unexpected-str\"; }\n\
             return e!;\n\
         }\n",
    );
    assert_eq!(
        v, "invalid UTF-8 at octet 0",
        "a bad LEAD octet names its own index"
    );
}

/// The exactly-one-leg law: on success the str leg is non-nil AND the
/// err leg is nil; on failure the reverse. Never both, never neither.
#[test]
fn decode_utf8_exactly_one_leg() {
    let v = run_main_i32(
        "import { decode_utf8 } from \"builtin\";\n\
         offer function main() -> i32 {\n\
             let (s1, e1) = decode_utf8(bytes::from([104, 105]));\n\
             if (s1 == nil) { return 1; }      // success must carry a str\n\
             if (e1 != nil) { return 2; }      // success carries no error\n\
             let (s2, e2) = decode_utf8(bytes::from([255]));\n\
             if (s2 != nil) { return 3; }      // failure carries no str\n\
             if (e2 == nil) { return 4; }      // failure must carry the error\n\
             return 0;\n\
         }\n",
    );
    assert_eq!(v, 0, "both sides answer exactly one non-nil leg");
}

// ---- decode_utf8_lossy: the U+FFFD law ----

/// Invalid octets substitute U+FFFD, one per bad position — the old
/// `bytes.decode` behavior under the explicit name; valid UTF-8
/// decodes unchanged.
#[test]
fn decode_utf8_lossy_substitutes_fffd() {
    let v = run_main(
        "import { decode_utf8_lossy, encode_utf8 } from \"builtin\";\n\
         offer function main() -> str {\n\
             let a = decode_utf8_lossy(bytes::from([97, 255, 98]));\n\
             let b = decode_utf8_lossy(bytes::from([240, 159]));\n\
             let ok = decode_utf8_lossy(encode_utf8(\"héllo\"));\n\
             return f\"{a}|{b}|{ok}\";\n\
         }\n",
    );
    assert_eq!(
        v, "a\u{FFFD}b|\u{FFFD}|héllo",
        "invalid octets substitute U+FFFD (one replacement per maximal
         invalid subsequence — `String::from_utf8_lossy`'s law); valid
         bytes pass through"
    );
}

// ---- the lowering pins ----

/// Encode lowers as the inline two-pass walker (the module's one
/// encode lowering — no nat), strict decode as the `DecodeUtf8` op,
/// lossy decode as the `DecodeUtf8Lossy` nat.
#[test]
fn codec_lowers_to_the_walker_the_op_and_the_nat() {
    let out = compile_program(
        "import { encode_utf8, decode_utf8, decode_utf8_lossy } from \"builtin\";\n\
         offer function main() -> i32 {\n\
             let b = encode_utf8(\"abcd\");\n\
             let (s, e) = decode_utf8(b);\n\
             let l = decode_utf8_lossy(b);\n\
             return b.len() + l.len();\n\
         }\n",
    );
    assert!(out.graph.diags.is_empty(), "{:?}", out.graph.diags);
    assert!(
        out.ir_dump().contains("strcodeat"),
        "encode_utf8 reuses the inline two-pass walker (StrCodeAt loop): {}",
        out.ir_dump()
    );
    assert!(
        out.ir_dump().contains("decodeutf8"),
        "the strict decode lowers to the Op::DecodeUtf8 op: {}",
        out.ir_dump()
    );
    assert!(
        out.ir_dump().contains("callnat DecodeUtf8Lossy"),
        "the lossy decode lowers to the DecodeUtf8Lossy nat: {}",
        out.ir_dump()
    );
}

// ---- the import gate ----

/// A bare codec call (no use) is the not-in-scope miss with the exact
/// `use builtin::{ .. }` fix; the imported spelling compiles and runs.
#[test]
fn codec_fns_are_import_gated() {
    for name in ["encode_utf8", "decode_utf8", "decode_utf8_lossy"] {
        let out = compiled(
            "app_main",
            &format!("offer function main() -> i32 {{ let x = {name}(nil); return 0; }}\n"),
        );
        assert!(
            out.diags.iter().any(|d| d.msg.contains(&format!(
                "`{name}` is not in scope — `import {{ {name} }} from \"builtin\"`"
            ))),
            "the bare `{name}` miss names the use fix: {:?}",
            out.diags
        );
        assert!(out.program.is_none(), "the bare `{name}` must not compile");
    }

    let v = run_main_i32(
        "import { encode_utf8, decode_utf8_lossy } from \"builtin\";\n\
         offer function main() -> i32 {\n\
             let b = encode_utf8(\"abc\");\n\
             return b.len() + decode_utf8_lossy(b).len();\n\
         }\n",
    );
    assert_eq!(v, 6, "the imported codecs compile and run");
}

// The decode-success pin's window read-through comment named the
// retired clone native's shape — the read-through law itself is
// unchanged (the same `is_bytes_cell` check beside the bytes natives).

// ---- the flip pins ----

/// The flip landed: the members are GONE — `.encode()`/`.decode()` are
/// ordinary member misses naming the gated replacements — and `panic`
/// gates with the rest of the fn family (the ambient-vocabulary law).
#[test]
fn the_members_are_gone_and_panic_gates() {
    // `.encode()` — the miss names the free fn
    let ds: Vec<String> = compiled(
        "app_main",
        "offer function main() -> i32 { let b = \"\".encode(); return b.len(); }\n",
    )
    .diags
    .iter()
    .map(|d| d.msg.clone())
    .collect();
    assert!(
        ds.iter()
            .any(|d| d.contains("`str` has no method `encode`")),
        "the encode member is gone: {ds:?}"
    );
    // `.decode()` — the miss names the free fns
    let ds: Vec<String> = compiled(
        "app_main",
        "offer function main() -> i32 { let b = bytes::from([1u8]); return b.decode().len(); }\n",
    )
    .diags
    .iter()
    .map(|d| d.msg.clone())
    .collect();
    assert!(
        ds.iter()
            .any(|d| d.contains("`bytes` has no method `decode`")),
        "the decode member is gone: {ds:?}"
    );
    // the bare `panic` names the exact use fix; the imported spelling
    // compiles and the trap IS the observable
    let out = compiled(
        "app_main",
        "offer function main() -> i32 { panic(\"boom\"); return 0; }\n",
    );
    assert!(
        out.diags.iter().any(|d| d
            .msg
            .contains("`panic` is not in scope — `import { panic } from \"builtin\"`")),
        "the bare panic miss names the fix: {:?}",
        out.diags
    );
    let err = make_vm(
        "import { panic } from \"builtin\";\n\
         offer function main() -> i32 {\n\
             panic(\"boom\");\n\
             return 0;\n\
         }\n",
    )
    .call::<_, i32>("main", ())
    .expect_err("the imported panic still traps");
    assert_eq!(err.msg, "boom");
    assert_eq!(err.kind, rut_vm::TrapKind::Panic);
}
