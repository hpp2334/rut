//! Text/bytes laws: strict UTF-8 failure names the octet, `str::from_code`
//! accepts only Unicode scalar values and faults naming the rejected value,
//! and index/range/length faults carry the failing operand and length.

mod common;
use common as rut_vm;
use std::rc::Rc;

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

fn vm_for(src: &str) -> rut_vm::interp::Vm {
    let out = compile(src);
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let prog = out.program.expect("program");
    let limits = rut_vm::interp::Limits {
        fuel: Some(2_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
    };
    rut_vm::interp::Vm::builder()
        .program(Rc::new(prog))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm")
}

fn run_main_i32(src: &str) -> i32 {
    vm_for(src).call::<_, i32>("main", ()).expect("run")
}

fn run_main_trap(src: &str) -> rut_vm::Trap {
    let mut vm = vm_for(src);
    match vm.call::<_, i32>("main", ()) {
        Ok(_) => panic!("expected a trap:\n{src}"),
        Err(t) => t,
    }
}

#[test]
fn from_code_accepts_scalar_boundaries_and_rejects_surrogates() {
    let ok = r#"
offer function main() -> int32 {
    if (string::from_code(0uint32).length() != 1) { return 1; }
    if (string::from_code(0xD7FFuint32).code_at(0) != 0xD7FFuint32) { return 2; }
    if (string::from_code(0xE000uint32).code_at(0) != 0xE000uint32) { return 3; }
    if (string::from_code(0x10FFFFuint32).code_at(0) != 0x10FFFFuint32) { return 4; }
    if (string::from_code(72uint32) != "H") { return 5; }
    return 0;
}
"#;
    assert_eq!(run_main_i32(ok), 0);

    let surrogate = r#"
offer function main() -> int32 {
    let s = string::from_code(0xD800uint32);
    return s.length();
}
"#;
    let t = run_main_trap(surrogate);
    assert_eq!(t.kind, rut_vm::TrapKind::Invalid);
    assert_eq!(
        t.message,
        "string::from_code: not a Unicode scalar value: 0xd800"
    );

    let too_high = r#"
offer function main() -> int32 {
    let s = string::from_code(0x110000uint32);
    return s.length();
}
"#;
    let t = run_main_trap(too_high);
    assert_eq!(t.kind, rut_vm::TrapKind::Invalid);
    assert_eq!(
        t.message,
        "string::from_code: not a Unicode scalar value: 0x110000"
    );
}

#[test]
fn strict_utf8_failure_names_the_octet() {
    let src = r#"
import { decode_utf8 } from "builtin";
offer function main() -> int32 {
    let (s, e) = decode_utf8(bytes::from([104, 255, 108]));
    if (s != nil) { return 1; }
    if (e! != "invalid UTF-8 at octet 1") { return 2; }
    return 0;
}
"#;
    assert_eq!(run_main_i32(src), 0);
}

#[test]
fn str_and_bytes_bounds_messages_carry_operands_and_lengths() {
    let cases = [
        (
            "offer function main() -> int32 { let s = \"hello\"; return s.code_at(-1) as int32; }",
            "string.code_at: index -1 is negative",
        ),
        (
            "offer function main() -> int32 { let s = \"hello\"; return s.code_at(5) as int32; }",
            "string.code_at: index 5 out of bounds (len 5)",
        ),
        (
            "offer function main() -> int32 { let s = \"hello\"; let w = s.slice(2, 9); return w.length(); }",
            "string.slice: range 2..9 out of bounds (len 5 codepoints)",
        ),
        (
            "offer function main() -> int32 { let s = \"hello\"; let w = s.slice(-1, 2); return w.length(); }",
            "string.slice: range -1..2 out of bounds (len 5 codepoints)",
        ),
        (
            "offer function main() -> int32 { let b = bytes::from([1uint8, 2uint8, 3uint8]); let w = b.slice(1, 4); return w.length(); }",
            "bytes.slice: range 1..4 out of bounds (len 3)",
        ),
    ];
    for (src, want) in cases {
        let t = run_main_trap(src);
        assert_eq!(t.kind, rut_vm::TrapKind::IndexOutOfBounds, "{src}");
        assert_eq!(t.message, want, "{src}");
    }

    let src = "offer function main() -> int32 { let b = bytes::zeroed(-1); return b.length(); }";
    let t = run_main_trap(src);
    assert_eq!(t.kind, rut_vm::TrapKind::Invalid);
    assert_eq!(t.message, "bytes.zeroed: negative length (-1)");
}
