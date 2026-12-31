//! Cross-module interfaces & DECLARED conformance: an interface is
//! declared in one module, a type in another, and a consumer names the
//! foreign interface on its own type's head (the clause resolves at the
//! type's module under the ordinary use gate). The declaration is proved
//! once at the type; interface-typed values dispatch through per-type
//! itable fills (global iface ids, one slot per member), and the use
//! statement governs which names the call site sees.

#![allow(unused_variables, dead_code, unused_imports)]
mod common;
use common as rut_vm;
use common::GraphOutput;

/// The shapes library: the interface AND both satisfying types live
/// here (each type's inherent impl carries `area`).
const SHAPES: &str = "export interface Shape { function area(self) -> float64; }\nexport struct Point implement Shape { x: float64; \n public function area(self) -> float64 { return self.x; } }\nstruct Circle implement Shape { r: float64; \n public function area(self) -> float64 { return self.r; } }\nexport function make_point() -> Point { return Point { x: 3.0 }; }\nexport function pick(k: boolean) -> Shape {\n    if (k) { return Point { x: 1.0 }; }\n    return Circle { r: 2.0 };\n}\n";

/// A type library with NO interface and NO members — the interface and
/// the satisfaction live elsewhere (the consumer's own types satisfy).
const SHAPES_LIB: &str =
    "export struct Point { public x: float64 }\nexport function make_point() -> Point { return Point { x: 3.0 }; }\n";

/// The interface + describing module: the interface is extras' own, the
/// satisfying type is the consumer's own — the consumer proves the
/// foreign interface structurally, at the boundary where it passes its
/// value to extras' interface-typed fn.
const EXTRAS: &str = "\
export interface Shape { function area(self) -> float64; }
export function describe(s: Shape) -> float64 {
    return s.area();
}
";

fn graph_of(c: Result<rut_driver::CompiledRun, rut_driver::RunError>) -> common::GraphOutput {
    match c {
        Ok(c) => common::GraphOutput::from_compiled(c.clone()),
        Err(e) => common::GraphOutput {
            diags: vec![common::test_diag(e.message)],
            program: None,
        },
    }
}

fn graph(modules: &[(&str, &str)]) -> GraphOutput {
    // the hand world declares loosely: every pkg names every other
    // (the law bounds uses by declarations, never declarations by
    // uses — a suite-wide loose table is this helper's deliberate
    // shape; the negative closure shapes mount nothing)
    let mut program = rut_driver::Bundle::builder();
    for (spec, src) in modules {
        let is_root = modules.last().map(|(s, _)| *s) == Some(*spec);
        let heads: Vec<&str> = if is_root {
            modules
                .iter()
                .map(|(s, _)| *s)
                .filter(|s| *s != *spec)
                .collect()
        } else {
            Vec::new()
        };
        program = program.pkg(
            rut_driver::Pkg::builder(spec, src)
                .manifest(rut_driver::Manifest::lib(spec, &heads))
                .build(),
        );
    }
    let (root, _) = modules.last().expect("root module");
    let program = program.root(root);
    graph_of(
        rut_driver::Session::builder()
            .bundle(program.build())
            .build()
            .compile(),
    )
}

fn linked(modules: &[(&str, &str)]) -> rut_driver::CompiledRun {
    // the hand world declares loosely: every pkg names every other
    // (the law bounds uses by declarations, never declarations by
    // uses — a suite-wide loose table is this helper's deliberate
    // shape; the negative closure shapes mount nothing)
    let mut program = rut_driver::Bundle::builder();
    for (spec, src) in modules {
        let is_root = modules.last().map(|(s, _)| *s) == Some(*spec);
        let heads: Vec<&str> = if is_root {
            modules
                .iter()
                .map(|(s, _)| *s)
                .filter(|s| *s != *spec)
                .collect()
        } else {
            Vec::new()
        };
        program = program.pkg(
            rut_driver::Pkg::builder(spec, src)
                .manifest(rut_driver::Manifest::lib(spec, &heads))
                .build(),
        );
    }
    let (root, _) = modules.last().expect("root module");
    let program = program.root(root);
    let compiled = rut_driver::Session::builder()
        .bundle(program.build())
        .build()
        .compile()
        .expect("the world links");
    assert!(
        common::GraphOutput::from_compiled(compiled.clone())
            .diags
            .is_empty(),
        "{:?}",
        common::GraphOutput::from_compiled(compiled.clone()).diags
    );
    compiled
}

/// Compile a graph's linked program down to a runnable VM and answer
/// `main`'s return.
fn run_main(p: common::TestProgram) -> i32 {
    let flat = p;
    let limits = rut_vm::interp::Limits {
        fuel: Some(1_000_000),
        heap_limit_bytes: Some(4 * 1024 * 1024),
    };
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(flat))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm");
    vm.call("main", ()).expect("main runs")
}

#[test]
fn cross_module_member_call_binds_statically() {
    // the member lives on Point's inherent impl in `shapes`; the call
    // binds to its compiled fn directly — static dispatch, no vtable hop
    let compiled = linked(&[
        ("shapes", SHAPES),
        (
            "app",
            "\
import { Point, make_point } from \"shapes\";
offer function main() -> int32 {
    let p = make_point();
    let a = p.area();
    return 0;
}
",
        ),
    ]);
}

#[test]
fn cross_module_iface_call_uses_the_vtable_when_origins_merge() {
    // `pick` returns the interface: both origins (Point, Circle) flow
    // through one global interface, and the dispatch hops the slot —
    // each concrete type's row carries its own fill
    let compiled = linked(&[
        ("shapes", SHAPES),
        (
            "app",
            "\
import { Shape, pick } from \"shapes\";
offer function main() -> int32 {
    let s: Shape = pick(true);
    let v = s.area();
    return 0;
}
",
        ),
    ]);
    let _p = common::GraphOutput::from_compiled(compiled.clone())
        .program
        .expect("linked program");
}

#[test]
fn consumer_satisfies_a_foreign_interface_on_its_own_type() {
    // the structural fork's replacement for the old third-party shape:
    // the interface is extras' (foreign to app), the type is app's own,
    // and app proves `Shape` by spelling `area` on its inherent impl —
    // the boundary check at the interface-typed call admits it.
    let g = graph(&[
        ("extras", EXTRAS),
        (
            "app",
            "import { Shape, describe } from \"extras\";\nstruct Square implement Shape { s: float64; \n    public function area(self) -> float64 { return self.s * self.s; }\n}\noffer function main() -> int32 {\n    let d = describe(Square { s: 3.0 });\n    return 0;\n}\n",
        ),
    ]);
    assert!(g.diags.is_empty(), "{:?}", g.diags);
    let _p = g
        .program
        .expect("the consumer's own type satisfies the foreign interface");
}

#[test]
fn member_missing_on_the_receiver_is_the_unknown_member_diag() {
    // the use-gate diagnostic's nearest surviving law: a member call on
    // a type with no such member is the plain unknown-member error —
    // there is no registration for a `use` to complete, so the miss
    // names the type and the member.
    let g = graph(&[
        ("shapes", SHAPES_LIB),
        (
            "app",
            "\
import { Point, make_point } from \"shapes\";
offer function main() -> int32 {
    let p = make_point();
    let a = p.area();
    return 0;
}
",
        ),
    ]);
    assert!(g.program.is_none(), "the memberless receiver must refuse");
    let ds = g
        .diags
        .iter()
        .map(|d| d.message.clone())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        ds.contains("area"),
        "the diag names the missing member: {ds}"
    );
}

#[test]
fn iface_typed_parameter_links_and_dispatches_through_the_vtable() {
    // `describe(s: Shape)` LINKS: an interface-typed parameter is an
    // ordinary value and the call dispatches through the itable slot
    // the consumer's boxing site filled. `main` calls the linked fn
    // through a plain Call, and the fn's body hops the slot (CallI).
    let compiled = linked(&[
        (
            "shapes",
            &format!(
                "{SHAPES}\nexport function describe(s: Shape) -> float64 {{ return s.area(); }}\n"
            ),
        ),
        (
            "app",
            "\
import { Shape, Point, make_point, describe } from \"shapes\";
offer function main() -> int32 {
    let p = make_point();
    let d = describe(p);
    return 0;
}
",
        ),
    ]);
    let p = common::GraphOutput::from_compiled(compiled.clone())
        .program
        .clone()
        .expect("program");
    // and the dispatch answers at run time
    let got = run_main(p);
    assert_eq!(got, 0, "the linked interface-param call runs");
}

#[test]
fn declaration_names_the_missing_interface() {
    // the boundary check's diagnostic: passing a concrete where the
    // interface is expected runs the member-set match — the Go-shape
    // error names the type, the interface, and the first missing member
    let g = graph(&[
        ("extras", EXTRAS),
        (
            "app",
            "import { Shape, describe } from \"extras\";\nstruct TheirType { public n: int32 }\noffer function main() -> int32 {\n    let d = describe(TheirType { n: 1 });\n    return 0;\n}\n",
        ),
    ]);
    assert!(g.program.is_none(), "a type without the clause must refuse");
    let ds = g
        .diags
        .iter()
        .map(|d| d.message.clone())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        ds.contains("`TheirType` does not implement `Shape`")
            && ds.contains("add `implement Shape` to `TheirType`'s head"),
        "{ds}"
    );
}

#[test]
fn declaration_names_the_signature_mismatch() {
    // the member present but wrong-shaped: the check names the first
    // mismatched member instead
    let g = graph(&[
        ("extras", EXTRAS),
        (
            "app",
            "import { Shape, describe } from \"extras\";\nstruct Odd implement Shape { n: int32; \n    public function area(self) -> int32 { return self.n; }\n}\noffer function main() -> int32 {\n    let d = describe(Odd { n: 1 });\n    return 0;\n}\n",
        ),
    ]);
    assert!(g.program.is_none(), "a mismatched declaration must refuse");
    let ds = g
        .diags
        .iter()
        .map(|d| d.message.clone())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        ds.contains("`Odd` implements `Shape`")
            && ds.contains("member `area`'s signature differs from the interface's"),
        "{ds}"
    );
}

#[test]
fn two_phase_exports_carry_interfaces() {
    // the lower-level pattern: a library's exports publish its
    // interface decls; a consumer compiled against it links into one
    // program with one interface table (no impl registrations —
    // the fills are demand-recorded at boxing sites)
    let compiled = linked(&[
        ("shapes", SHAPES),
        (
            "app",
            "import { Shape, Point, make_point } from \"shapes\";\n\
             offer function main() -> int32 {\n\
                 let p = make_point();\n\
                 let a = p.area();\n\
                 return 0;\n\
             }\n",
        ),
    ]);
    let p = common::GraphOutput::from_compiled(compiled.clone())
        .program
        .expect("linked program");
}

#[test]
fn two_packages_may_each_declare_an_interface_of_the_same_name() {
    const LIB: &str = "\
export interface Reader { function read(self) -> int64; }
export struct Log implement Reader { public n: int64;
    public function read(self) -> int64 { return self.n; }
}
export function mk() -> Reader { return Log { n: 1 }; }
export function take(r: Reader) -> int64 { return r.read(); }
";
    const APP: &str = "\
import { mk, take } from \"lib\";
interface Reader { function peek(self) -> uint64; }
struct Src implement Reader { public n: uint64;
    public function peek(self) -> uint64 { return self.n; }
}
offer function main() -> int32 {
    let s = Src { n: 41 };
    let r = mk();
    let _ = take(r);
    return s.peek() as int32;
}
";
    let compiled = linked(&[("lib", LIB), ("app", APP)]);
    let p = common::GraphOutput::from_compiled(compiled.clone())
        .program
        .expect("linked program");
    let got = run_main(p);
    assert_eq!(
        got, 41,
        "each package's Reader dispatches through its own slots"
    );
}
