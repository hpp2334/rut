//! The alias matrix: own-package and dependency imports bind their local
//! names to the resolved declaration target, so aliases work for types,
//! generic types, enums, enum values, functions, and constants alike.

mod common;
use common as rut_vm;
use std::collections::BTreeMap;

fn child(path: &str, text: &str) -> BTreeMap<String, rut_driver::bundle::ModuleText> {
    BTreeMap::from([(
        path.to_string(),
        rut_driver::bundle::ModuleText {
            text: text.to_string(),
            module_path: path.to_string(),
        },
    )])
}

fn graph_of(pkgs: Vec<rut_driver::Pkg>, root: &str) -> common::GraphOutput {
    let mut program = rut_driver::Bundle::builder().root(root);
    for p in pkgs {
        program = program.pkg(p);
    }
    match rut_driver::Session::builder()
        .bundle(program.build())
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

fn msgs(g: &common::GraphOutput) -> Vec<String> {
    g.diags.iter().map(|d| d.message.clone()).collect()
}

fn run_main(g: common::GraphOutput, expected: i64) {
    assert!(g.diags.is_empty(), "zero diagnostics: {:?}", msgs(&g));
    let flat = g.program.expect("linked program");
    let limits = rut_vm::interp::Limits {
        fuel: Some(2_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
    };
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(flat))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm");
    assert_eq!(vm.call::<_, i64>("main", ()).expect("run"), expected);
}

const LIB_SRC: &str = r#"export struct Point {
    public x: int32;
    public function new(x: int32) -> Self { return Self { x: x }; }
    public function get(self) -> int32 { return self.x; }
}
export struct Pair<T> {
    public first: T;
    public function new(first: T) -> Self { return Self { first: first }; }
}
export enum Color { Red, Blue }
export function plus_one(x: int32) -> int32 { return x + 1; }
export const RATE: float64 = 10.0;
"#;

const OWN_ALIAS_MAIN: &str = r#"import { Point as P, Pair as Pr, Color as C, RATE as R, plus_one as inc } from "@/lib";

offer function main() -> int64 {
    let p = P::new(2);
    let q: P = P { x: 3 };
    let pair: Pr<int32> = Pr::new(4);
    let pair2: Pr<int32> = Pr { first: 5 };
    let c = C::Blue;
    let w = when (c) {
        C::Blue -> 1,
        C::Red -> 0,
    };
    let f: function(int32) -> int32 = inc;
    let v = inc(7);
    let r = if (R == 10.0) { 1 } else { 0 };
    return (p.get() + q.x + pair.first + pair2.first + w + v + f(0) + r) as int64;
}
"#;

#[test]
fn own_package_aliases_type_generic_enum_value_fn_and_const() {
    let app = rut_driver::Pkg::builder("app", OWN_ALIAS_MAIN)
        .children(child("lib.rut", LIB_SRC))
        .build();
    // 2 + 3 + 4 + 5 + 1 + 8 + 1 + 1
    run_main(graph_of(vec![app], "app"), 25);
}

#[test]
fn dep_package_aliases_match_own_alias_parity() {
    let lib = rut_driver::Pkg::builder("lib", LIB_SRC).build();
    let app = rut_driver::Pkg::builder(
        "app",
        OWN_ALIAS_MAIN.replace("\"@/lib\"", "\"lib\"").as_str(),
    )
    .manifest(rut_driver::Manifest::lib("app", &["lib"]))
    .build();
    run_main(graph_of(vec![lib, app], "app"), 25);
}

#[test]
fn own_missing_alias_import_is_the_import_hint() {
    let app = rut_driver::Pkg::builder(
        "app",
        "offer function main() -> int64 { let p = Point::new(1); return 0; }\n",
    )
    .children(child("lib.rut", LIB_SRC))
    .build();
    let g = graph_of(vec![app], "app");
    let ms = msgs(&g);
    assert_eq!(ms.len(), 1, "one import hint: {ms:?}");
    assert!(
        ms[0].contains("`Point` is declared in `lib.rut`")
            && ms[0].contains("import it: `import { Point } from \"@/lib\"`"),
        "the hint names the import fix: {ms:?}"
    );
}

#[test]
fn dep_missing_alias_import_keeps_the_unknown_type_control() {
    let lib = rut_driver::Pkg::builder("lib", LIB_SRC).build();
    let app = rut_driver::Pkg::builder(
        "app",
        "offer function main() -> int64 { let p = Point::new(1); return 0; }\n",
    )
    .manifest(rut_driver::Manifest::lib("app", &["lib"]))
    .build();
    let g = graph_of(vec![lib, app], "app");
    let ms = msgs(&g);
    assert_eq!(ms.len(), 1, "one head miss: {ms:?}");
    assert_eq!(ms[0], "unknown type `Point`", "{ms:?}");
}
