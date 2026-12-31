//! The full-name surface law through the public driver: full primitive
//! names and suffixes, `length`/`column`, `string(x)`, the renamed reflect
//! API, ordinary identifiers named old short words, old spellings refused,
//! and the full boundary variants/handles.

mod common;
use common as rut_vm;
use rut_host::{HostValue, RutStringHandle};
use rut_vm::interp::Limits;

fn compile(src: &str) -> rut_driver::CompiledRun {
    rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("app", src).build())
        .build()
        .compile()
        .expect("composes")
}

fn diags_of(src: &str) -> Vec<String> {
    compile(src)
        .diags()
        .iter()
        .map(|d| d.message.clone())
        .collect()
}

fn run_str(src: &str) -> String {
    let program = rut_driver::BundleBuilder::module("app", src).build();
    let mut vm = common::boot_program(program, Limits::default(), None);
    vm.call::<_, RutStringHandle>("main", ())
        .expect("run")
        .to_string()
}

#[test]
fn full_names_suffixes_members_and_conversions_run() {
    let src = r#"
import { StackTrace } from "builtin";
offer function main() -> string {
    let text: string = "abc";
    let flag: boolean = true;
    let i8v: int8 = -128int8;
    let i16v: int16 = -32768int16;
    let i32v: int32 = 42;
    let i64v: int64 = 1234567890123int64;
    let u8v: uint8 = 10uint8;
    let u16v: uint16 = 65535uint16;
    let u32v: uint32 = 0xFF_uint32;
    let u64v: uint64 = 18446744073709551615uint64;
    let f32v: float32 = 3.14float32;
    let f64v: float64 = 1.0e300float64;
    let f32ok = f32v == 3.14float32;
    let f64ok = f64v == 1.0e300float64;
    let m: map<string, int32> = map::<string, int32>{ "k": 7 };
    let bm: map<boolean, int32> = map::<boolean, int32>{ true: 1 };
    let joined: string = string::join([text, string::from_code(65), string(i32v)]);
    let st = StackTrace::capture();
    let line = st.line(0);
    let column = st.column(0);
    let len = joined.length();
    let mlen = m.length();
    let bmlen = bm.length();
    let line_ok = line > 0;
    let column_ok = column > 0;
    return f"{flag}|{i8v}|{i16v}|{i32v}|{i64v}|{u8v}|{u16v}|{u32v}|{u64v}|{f32ok}|{f64ok}|{mlen}|{bmlen}|{joined}|{len}|{line_ok}|{column_ok}";
}
"#;
    assert_eq!(
        run_str(src),
        "true|-128|-32768|42|1234567890123|10|65535|255|18446744073709551615|true|true|1|1|abcA42|6|true|true"
    );
}

#[test]
fn old_short_words_are_ordinary_identifiers() {
    let src = r#"
offer function main() -> int32 {
    let str = 1;
    let bool = 2;
    let i32 = 3;
    let f64 = 4.0;
    let len = 5;
    let col = 6;
    let msg = "m";
    if (f64 > 0.0) {
        return str + bool + i32 + len + col + msg.length();
    }
    return -1;
}
"#;
    let program = rut_driver::BundleBuilder::module("app", src).build();
    let mut vm = common::boot_program(program, Limits::default(), None);
    let got: i32 = vm.call("main", ()).expect("run");
    assert_eq!(got, 18);
}

#[test]
fn old_type_names_are_refused() {
    for ty in [
        "str", "bool", "i8", "i16", "i32", "i64", "u8", "u16", "u32", "u64", "f32", "f64",
    ] {
        let src = format!("function f(x: {ty}) -> nil {{}}\noffer function main() -> nil {{}}\n");
        let diags = diags_of(&src);
        assert!(
            !diags.is_empty(),
            "old type `{ty}` must be refused: {diags:?}"
        );
    }
}

#[test]
fn old_suffixes_are_refused() {
    for lit in ["10u8", "3.14f32", "-128i8", "0xFFu32"] {
        let src = format!("offer function main() -> nil {{ let x = {lit}; }}\n");
        let diags = diags_of(&src);
        assert!(
            diags.iter().any(|m| m.contains("invalid numeric suffix")),
            "old suffix `{lit}` must be an invalid numeric suffix: {diags:?}"
        );
    }
}

#[test]
fn old_primitive_members_are_refused() {
    let len_diags = diags_of("offer function main() -> int32 { let s = \"x\"; return s.len(); }\n");
    assert!(
        !len_diags.is_empty(),
        "old `.len()` member must be refused: {len_diags:?}"
    );
    let col_diags = diags_of(
        "import { StackTrace } from \"builtin\";\n\
         offer function main() -> int32 {\n\
             let t = StackTrace::capture();\n\
             return t.col(0);\n\
         }\n",
    );
    assert!(
        !col_diags.is_empty(),
        "old `.col()` member must be refused: {col_diags:?}"
    );
}

#[test]
fn renamed_reflect_api_compiles_and_runs() {
    let src = r#"
import { reflect } from "builtin";
function twice(x: int32) -> int32 { return x * 2; }
offer function main() -> int32 {
    let b = reflect::Value::of::<boolean>(true);
    let bt = b.type_of();
    let eq = bt.equals(reflect::type_of::<boolean>());
    let kb = b.kind() == reflect::Kind::Boolean;
    let sv = reflect::Value::of::<string>("hi");
    let ks = sv.kind() == reflect::Kind::String;
    let fv = reflect::Value::of::<function(int32) -> int32>(twice);
    let kf = fv.kind() == reflect::Kind::Function;
    let av = reflect::Value::of::<[int32]>([1, 2]);
    let at = av.type_of();
    let has_elem = at.element() != nil;
    let has_val = reflect::type_of::<map<string, int32>>().value_type() != nil;
    let len = av.length()!;
    let opt = reflect::Value::of_option(
        reflect::type_of::<?int32>(),
        reflect::Value::of::<int32>(5),
    );
    let has_opt = opt != nil;
    let eq_arr = at.equals(reflect::type_of::<[int32]>());
    if (eq && kb && ks && kf && has_elem && has_val && len == 2 && has_opt && eq_arr) {
        return 0;
    }
    return 1;
}
"#;
    let manifest = rut_driver::Manifest {
        builtin: rut_driver::Builtin { reflect: true },
        ..rut_driver::Manifest::lib("app", &[])
    };
    let program = rut_driver::BundleBuilder::module("app", src)
        .manifest(manifest)
        .build();
    let mut vm = common::boot_program(program, Limits::default(), None);
    let got: i32 = vm.call("main", ()).expect("run");
    assert_eq!(got, 0, "the renamed reflect surface answered clean");
}

#[test]
fn full_boundary_types_cross_with_full_variants_and_handle() {
    let src = r#"
offer function main() -> (string, boolean, int32, uint8, float64) {
    return ("ok", true, 7, 200uint8, 1.5float64);
}
"#;
    let program = rut_driver::Bundle::builder()
        .pkg(rut_driver::Pkg::builder("app", src).build())
        .root("app")
        .build();
    let mut vm = common::boot_program(program, Limits::default(), None);
    let value: HostValue = vm.call_value("main", &[]).expect("cross");
    match value {
        HostValue::Tuple(parts) => {
            assert_eq!(parts.len(), 5);
            assert!(
                matches!(&parts[0], HostValue::String(s) if s.as_str() == "ok"),
                "string slot: {:?}",
                parts[0]
            );
            assert!(matches!(parts[1], HostValue::Boolean(true)), "boolean slot");
            assert!(matches!(parts[2], HostValue::Int32(7)), "int32 slot");
            assert!(matches!(parts[3], HostValue::Uint8(200)), "uint8 slot");
            assert!(
                matches!(parts[4], HostValue::Float64(x) if x == 1.5),
                "float64 slot"
            );
        }
        other => panic!("expected the tuple crossing, got {other:?}"),
    }
}
