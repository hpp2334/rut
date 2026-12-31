//! The full-name surface law pins: `string`, `boolean`, the fixed-width
//! `int*`/`uint*`/`float*` spellings and suffixes, the `length`/`column`
//! members, `panic(message)`, and the renamed reflect vocabulary compile
//! through the public `Compiler` door; the abbreviated spellings name
//! nothing.

mod common;
use common::{compile, TestPkg};
use rut_abi::shape::{self, Shape};
use rut_compiler::{Compilation, Spec};

fn spec(name: &str) -> Spec {
    Spec::new(name, 0)
}

fn compile_app(src: &str) -> Compilation {
    compile(&[TestPkg::new("test", 0, src)], &spec("test"))
}

fn builtin_pkg() -> TestPkg {
    TestPkg::new(
        "builtin",
        1,
        include_str!("../../rut-driver/builtin/src/index.rut"),
    )
    .with_file(
        "primitives.rut",
        include_str!("../../rut-driver/builtin/src/primitives.rut"),
    )
    .with_file(
        "stacktrace.rut",
        include_str!("../../rut-driver/builtin/src/stacktrace.rut"),
    )
    .with_file(
        "weak.rut",
        include_str!("../../rut-driver/builtin/src/weak.rut"),
    )
    .with_file(
        "future.rut",
        include_str!("../../rut-driver/builtin/src/future.rut"),
    )
    .with_file(
        "codec.rut",
        include_str!("../../rut-driver/builtin/src/codec.rut"),
    )
    .with_file(
        "math.rut",
        include_str!("../../rut-driver/builtin/src/math.rut"),
    )
    .with_file(
        "ty.rut",
        include_str!("../../rut-driver/builtin/src/ty.rut"),
    )
    .with_file(
        "reflect.rut",
        include_str!("../../rut-driver/builtin/src/reflect.rut"),
    )
    .with_file(
        "async.rut",
        include_str!("../../rut-driver/builtin/src/async.rut"),
    )
    .with_file(
        "launcher.rut",
        include_str!("../../rut-driver/builtin/src/launcher.rut"),
    )
    .with_engine(true)
}

fn compile_with_builtin(src: &str, reflect: bool) -> Compilation {
    let mut app = TestPkg::new("test", 0, src);
    if reflect {
        app.capabilities.push("reflect".to_string());
    }
    compile(&[builtin_pkg(), app], &spec("test"))
}

fn diag_messages(out: &Compilation) -> Vec<String> {
    out.diags().iter().map(|d| d.message.clone()).collect()
}

fn wasm_contains(module: &[u8], needle: &str) -> bool {
    module.windows(needle.len()).any(|w| w == needle.as_bytes())
}

#[test]
fn offer_main_returns_the_full_name_boolean() {
    let out = compile_app("offer function main() -> boolean { return true; }\n");
    assert!(
        out.diags().is_empty(),
        "the boolean offer compiles: {:?}",
        diag_messages(&out)
    );
    let emitted = out.emit_wasm().expect("the boolean offer emits");
    assert_eq!(
        emitted.offers[0].ret,
        Shape::elem(shape::TY_BOOLEAN),
        "offer main crosses as () -> boolean"
    );
}

#[test]
fn full_types_and_full_suffixes_compile_and_emit() {
    let src = "\
struct Rec {
    public s: string;
    public flag: boolean;
    public n: int32;
    public b: uint8;
    public f: float64;
    public m: map<string, int32>;
    public bm: map<boolean, int32>;
}

offer function main() -> int32 {
    let s: string = \"hi\";
    let flag: boolean = true;
    let n: int32 = 10uint8 as int32;
    let b: uint8 = 10uint8;
    let f: float64 = 3.14float32 as float64;
    let m: map<string, int32> = map::<string, int32>{ \"a\": 1 };
    let bm: map<boolean, int32> = map::<boolean, int32>{ true: 2 };
    let rec = Rec { s: s, flag: flag, n: n, b: b, f: f, m: m, bm: bm };
    if (rec.flag) {
        return rec.n + rec.b as int32 + rec.s.length() + rec.m.length() + rec.bm.length();
    }
    return (rec.f as int32) + 0;
}
";
    let out = compile_app(src);
    assert!(
        out.diags().is_empty(),
        "full types and suffixes compile: {:?}",
        diag_messages(&out)
    );
    let emitted = out.emit_wasm().expect("the full-name program emits");
    assert_eq!(emitted.offers.len(), 1);
    assert_eq!(emitted.offers[0].ret, Shape::elem(shape::TY_INT32));
}

#[test]
fn short_type_spellings_name_nothing_without_user_types() {
    for src in [
        "offer function main() { let s: str = \"x\"; }\n",
        "offer function main() { let b: bool = true; }\n",
        "offer function main() { let n: i32 = 1; }\n",
    ] {
        let out = compile_app(src);
        assert!(
            !out.diags().is_empty(),
            "`{src}` must not resolve `str`/`bool`/`i32`: {:?}",
            out.diags()
        );
    }
}

#[test]
fn old_short_words_are_ordinary_identifiers() {
    let src = "\
offer function main() -> int32 {
    let str = 1;
    let bool = true;
    let i32 = 3;
    let f64 = 4.0;
    if (bool) {
        return str + i32 + (f64 as int32);
    }
    return 0;
}
";
    let out = compile_app(src);
    assert!(
        out.diags().is_empty(),
        "the old words are ordinary locals: {:?}",
        diag_messages(&out)
    );
    assert!(out.emit_wasm().is_ok(), "the local-named program emits");
}

#[test]
fn the_builtin_primitive_member_sets_validate_against_lowering() {
    let out = compile_with_builtin("offer function main() -> boolean { return true; }\n", false);
    assert!(
        out.diags().is_empty(),
        "the shipped builtin declarations match the lowering table: {:?}",
        diag_messages(&out)
    );
    assert!(out.emit_wasm().is_ok(), "the builtin package emits");
}

#[test]
fn full_member_names_compile_and_old_member_names_do_not() {
    let ok = "\
import { StackTrace } from \"builtin\";

offer function main() -> int32 {
    let s = \"hi\";
    let t = StackTrace::capture();
    return s.length() + t.length() + t.column(0);
}
";
    let out = compile_with_builtin(ok, false);
    assert!(
        out.diags().is_empty(),
        "string.length()/StackTrace.column() compile: {:?}",
        diag_messages(&out)
    );
    assert!(out.emit_wasm().is_ok(), "the full-member program emits");

    for bad in [
        "offer function main() -> int32 { let s = \"hi\"; return s.len(); }\n",
        "import { StackTrace } from \"builtin\";\noffer function main() -> int32 { let t = StackTrace::capture(); return t.col(0); }\n",
    ] {
        let out = compile_with_builtin(bad, false);
        assert!(
            !out.diags().is_empty(),
            "the retired member spelling must not lower: `{bad}`"
        );
    }
}

#[test]
fn old_numeric_suffixes_are_invalid_numeric_suffix_diagnostics() {
    for src in [
        "offer function main() -> int32 { let x = 10u8; return 0; }\n",
        "offer function main() -> int32 { let x = 3.14f32; return 0; }\n",
    ] {
        let out = compile_app(src);
        let msgs = diag_messages(&out);
        assert!(
            msgs.iter().any(|m| m.contains("invalid numeric suffix")),
            "`{src}` must diagnose an invalid numeric suffix: {msgs:?}"
        );
    }
}

#[test]
fn reflect_surface_uses_the_full_names_and_lowers_to_the_renamed_rows() {
    let src = "\
import { reflect } from \"builtin\";

struct Pair {
    public a: int32;
    public b: string;
}

offer function main() -> boolean {
    let v = reflect::Value::of::<Pair>(Pair { a: 1, b: \"x\" });
    let t = v.type_of();
    let same = t.equals(reflect::type_of::<Pair>());
    let elem = reflect::type_of::<[int32]>().element();
    let val = reflect::type_of::<map<string, int32>>().value_type();
    let len = v.length();
    let opt = reflect::Value::of_option(
        reflect::type_of::<?int32>(),
        reflect::Value::of::<int32>(3),
    );
    let k = t.kind();
    let kind_known = when (k) {
        reflect::Kind::Boolean -> true,
        reflect::Kind::String -> true,
        reflect::Kind::Function -> true,
        else -> false,
    };
    return same && kind_known && len != nil && elem == nil && val == nil && opt != nil;
}
";
    let out = compile_with_builtin(src, true);
    assert!(
        out.diags().is_empty(),
        "the renamed reflect surface compiles: {:?}",
        diag_messages(&out)
    );
    let emitted = out.emit_wasm().expect("the reflect program emits");
    for export in [
        "rut_runtime_reflect_value_type",
        "rut_runtime_reflect_value_length",
        "rut_runtime_reflect_type_element",
        "rut_runtime_reflect_type_value_type",
        "rut_runtime_reflect_option",
    ] {
        assert!(
            wasm_contains(&emitted.module, export),
            "the reflect surface lowers through `{export}`"
        );
    }
}
