//! Cross-module interfaces & DECLARED conformance: an interface is
//! declared in one module, a type in another, and a consumer names the
//! foreign interface on its own type's head (the clause resolves at the
//! type's module under the ordinary use gate). The declaration is proved
//! once at the type; interface-typed values dispatch through per-type
//! itable fills (global iface ids, one slot per member), and the use
//! statement governs which names the call site sees.

use rut_compiler::GraphOutput;

/// The shapes library: the interface AND both satisfying types live
/// here (each type's inherent impl carries `area`).
const SHAPES: &str = "export interface Shape { function area(self) -> f64; }\nstruct Point implement Shape { x: f64; \n public function area(self) -> f64 { return self.x; } }\nstruct Circle implement Shape { r: f64; \n public function area(self) -> f64 { return self.r; } }\nexport function make_point() -> Point { return Point { x: 3.0 }; }\nexport function pick(k: bool) -> Shape {\n    if (k) { return Point { x: 1.0 }; }\n    return Circle { r: 2.0 };\n}\n";

/// A type library with NO interface and NO members — the interface and
/// the satisfaction live elsewhere (the consumer's own types satisfy).
const SHAPES_LIB: &str =
    "struct Point { public x: f64 }\nexport function make_point() -> Point { return Point { x: 3.0 }; }\n";

/// The interface + describing module: the interface is extras' own, the
/// satisfying type is the consumer's own — the consumer proves the
/// foreign interface structurally, at the boundary where it passes its
/// value to extras' interface-typed fn.
const EXTRAS: &str = "\
export interface Shape { function area(self) -> f64; }
export function describe(s: Shape) -> f64 {
    return s.area();
}
";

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

fn graph(modules: &[(&str, &str)]) -> GraphOutput {
    // the hand world declares loosely: every pkg names every other
    // (the law bounds uses by declarations, never declarations by
    // uses — a suite-wide loose table is this helper's deliberate
    // shape; the negative closure shapes mount nothing)
    let mut program = rut_driver::Bundle::builder();
    for (spec, src) in modules {
        let heads: Vec<&str> = modules
            .iter()
            .map(|(s, _)| *s)
            .filter(|s| *s != *spec)
            .collect();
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

fn linked(modules: &[(&str, &str)]) -> rut_driver::Compiled {
    // the hand world declares loosely: every pkg names every other
    // (the law bounds uses by declarations, never declarations by
    // uses — a suite-wide loose table is this helper's deliberate
    // shape; the negative closure shapes mount nothing)
    let mut program = rut_driver::Bundle::builder();
    for (spec, src) in modules {
        let heads: Vec<&str> = modules
            .iter()
            .map(|(s, _)| *s)
            .filter(|s| *s != *spec)
            .collect();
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
        compiled.graph.diags.is_empty(),
        "{:?}",
        compiled.graph.diags
    );
    compiled
}

/// Compile a graph's linked program down to a runnable VM and answer
/// `main`'s return.
fn run_main(p: rut_ir::program::Program) -> i32 {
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

fn iface_of<'p>(
    p: &'p rut_ir::program::Program,
    name: &str,
) -> Option<(u32, &'p rut_ir::program::IfaceDesc)> {
    p.ifaces
        .iter()
        .enumerate()
        .find(|(_, t)| t.name.text.as_ref() == name)
        .map(|(i, t)| (i as u32, t))
}

fn type_of(p: &rut_ir::program::Program, name: &str) -> Option<rut_ir::types::TypeId> {
    // the one table's row walk; a row's id IS its index
    // (`rows[id.as_bits()]`)
    p.types
        .rows
        .iter()
        .enumerate()
        .find(|(_, row)| row.name.text.as_ref() == name)
        .map(|(i, _)| rut_ir::types::TypeId::from_bits(i as u32))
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
offer function main() -> i32 {
    let p = make_point();
    let a = p.area();
    return 0;
}
",
        ),
    ]);
    let dump = compiled.ir_dump();
    assert!(
        dump.contains("call f"),
        "static bind through the foreign impl:\n{dump}"
    );
    assert!(
        !dump.contains("calli"),
        "no vtable hop for a single concrete origin:\n{dump}"
    );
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
offer function main() -> i32 {
    let s: Shape = pick(true);
    let v = s.area();
    return 0;
}
",
        ),
    ]);
    let dump = compiled.ir_dump();
    assert!(
        dump.contains("calli"),
        "merged origins dispatch through the vtable:\n{dump}"
    );
    let p = compiled.graph.program.expect("linked program");
    let Some((gid, tdesc)) = iface_of(&p, "Shape") else {
        panic!(
            "one global Shape interface: {:?}",
            p.ifaces
                .iter()
                .map(|t| t.name.text.as_ref())
                .collect::<Vec<_>>()
        );
    };
    assert_eq!(tdesc.methods.len(), 1);
    let slot = p.slot_of(gid, 0).expect("global slot");
    for ty in ["Point", "Circle"] {
        let t = type_of(&p, ty).unwrap_or_else(|| panic!("{ty} in the global table"));
        let row = &p.vtables[t.as_bits() as usize];
        let f = row.get(slot as usize).and_then(|f| *f);
        assert!(f.is_some(), "{ty} fills Shape's slot: row {row:?}");
    }
    // and the two rows name DIFFERENT impl fns
    let point_t = type_of(&p, "Point").unwrap();
    let circle_t = type_of(&p, "Circle").unwrap();
    let point = p.vtables[point_t.as_bits() as usize][slot as usize];
    let circle = p.vtables[circle_t.as_bits() as usize][slot as usize];
    assert_ne!(point, circle, "each type carries its own impl");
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
            "import { Shape, describe } from \"extras\";\nstruct Square implement Shape { s: f64; \n    public function area(self) -> f64 { return self.s * self.s; }\n}\noffer function main() -> i32 {\n    let d = describe(Square { s: 3.0 });\n    return 0;\n}\n",
        ),
    ]);
    assert!(g.diags.is_empty(), "{:?}", g.diags);
    let p = g
        .program
        .expect("the consumer's own type satisfies the foreign interface");
    // the consumer's boxing site filled its own type's row under
    // extras' interface (the declared pair and the boxing fill land on
    // the one program's rows)
    let Some((gid, _)) = iface_of(&p, "Shape") else {
        panic!(
            "Shape in the interface table: {:?}",
            p.ifaces
                .iter()
                .map(|t| t.name.text.as_ref())
                .collect::<Vec<_>>()
        )
    };
    let slot = p.slot_of(gid, 0).expect("global slot");
    let square = type_of(&p, "Square").expect("one Square row");
    let f = p.vtables[square.as_bits() as usize][slot as usize];
    assert!(
        f.is_some(),
        "the boxing site fills Square's row: {:?}",
        p.vtables[square.as_bits() as usize]
    );
    let fname = p.funcs[f.unwrap() as usize].name.to_string();
    assert!(
        fname.contains("area"),
        "the fill names the area member: {fname}"
    );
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
offer function main() -> i32 {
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
        .map(|d| d.msg.clone())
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
                "{SHAPES}\nexport function describe(s: Shape) -> f64 {{ return s.area(); }}\n"
            ),
        ),
        (
            "app",
            "\
import { Shape, Point, make_point, describe } from \"shapes\";
offer function main() -> i32 {
    let p = make_point();
    let d = describe(p);
    return 0;
}
",
        ),
    ]);
    let p = compiled.graph.program.clone().expect("program");
    // `describe` linked as one fn; `main` calls it directly — never
    // through a spliced clone
    let didx = p.funcs.iter().position(|f| f.name.as_ref() == "describe");
    let didx = didx.unwrap_or_else(|| panic!("describe linked:\n{}", compiled.ir_dump()));
    let main = p.funcs.iter().find(|f| f.name.as_ref() == "main").unwrap();
    assert!(
        main.code
            .iter()
            .any(|op| matches!(op, rut_ir::ops::Op::Call { func, .. } if *func as usize == didx)),
        "main calls the linked describe:\n{}",
        compiled.ir_dump()
    );
    // the linked body dispatches through the interface slot — the
    // per-type fill, not a per-argument clone
    assert!(
        p.funcs[didx]
            .code
            .iter()
            .any(|op| matches!(op, rut_ir::ops::Op::CallI { .. })),
        "describe dispatches through the vtable:\n{}",
        compiled.ir_dump()
    );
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
            "import { Shape, describe } from \"extras\";\nstruct TheirType { public n: i32 }\noffer function main() -> i32 {\n    let d = describe(TheirType { n: 1 });\n    return 0;\n}\n",
        ),
    ]);
    assert!(g.program.is_none(), "a type without the clause must refuse");
    let ds = g
        .diags
        .iter()
        .map(|d| d.msg.clone())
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
            "import { Shape, describe } from \"extras\";\nstruct Odd implement Shape { n: i32; \n    public function area(self) -> i32 { return self.n; }\n}\noffer function main() -> i32 {\n    let d = describe(Odd { n: 1 });\n    return 0;\n}\n",
        ),
    ]);
    assert!(g.program.is_none(), "a mismatched declaration must refuse");
    let ds = g
        .diags
        .iter()
        .map(|d| d.msg.clone())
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
             offer function main() -> i32 {\n\
                 let p = make_point();\n\
                 let a = p.area();\n\
                 return 0;\n\
             }\n",
        ),
    ]);
    let dump = compiled.ir_dump();
    let p = compiled.graph.program.expect("linked program");
    assert!(iface_of(&p, "Shape").is_some(), "one Shape");
    assert!(
        dump.contains("call f") && !dump.contains("calli"),
        "\n{dump}"
    );
}

#[test]
fn two_packages_may_each_declare_an_interface_of_the_same_name() {
    // Decision 10's pin: under one table a descriptor's id is its
    // declaration's — two packages' same-named interfaces are TWO
    // interfaces, never merged by name (the old link errored when the
    // members differed). `lib` declares `Reader` with a `read` member
    // and conforms its own type; `app` declares its OWN `Reader` with a
    // `peek` member and implements ITS OWN on its type (reaching lib's
    // through `mk`/`take` — the one-name law forbids importing a name
    // the file also declares). The program compiles and runs; each
    // type's dispatch answers through its OWN declaration's slots.
    const LIB: &str = "\
export interface Reader { function read(self) -> i64; }
export struct Log implement Reader { public n: i64;
    public function read(self) -> i64 { return self.n; }
}
export function mk() -> Reader {
    return Log { n: 1 };
}
export function take(r: Reader) -> i64 {
    return r.read();
}
";
    const APP: &str = "\
import { mk, take } from \"lib\";
interface Reader { function peek(self) -> u64; }
struct Src implement Reader { public n: u64;
    public function peek(self) -> u64 { return self.n; }
}
offer function main() -> i32 {
    let s = Src { n: 41 };
    let r = mk();
    let _ = take(r);
    return s.peek() as i32;
}
";
    let compiled = linked(&[("lib", LIB), ("app", APP)]);
    let p = compiled.graph.program.expect("linked program");

    // two descriptors, both spelled `Reader`
    let readers: Vec<&rut_ir::program::IfaceDesc> = p
        .ifaces
        .iter()
        .filter(|t| t.name.text.as_ref() == "Reader")
        .collect();
    assert_eq!(
        readers.len(),
        2,
        "two same-named interfaces are two descriptors: {:?}",
        p.ifaces
            .iter()
            .map(|t| t.name.text.as_ref())
            .collect::<Vec<_>>()
    );
    // they are DIFFERENT declarations: one carries `read`, the other `peek`
    let member = |t: &rut_ir::program::IfaceDesc, name: &str| {
        t.methods.iter().any(|m| m.name.text.as_ref() == name)
    };
    let peek_idx = readers
        .iter()
        .position(|t| member(t, "peek"))
        .expect("one Reader carries peek");
    let read_idx = readers
        .iter()
        .position(|t| member(t, "read"))
        .expect("the other Reader carries read");
    assert_ne!(peek_idx, read_idx, "the two declarations are distinct");

    // app's type fills ITS OWN interface's slot — the `peek` Reader's
    let slot = p
        .slot_of(peek_idx as u32, 0)
        .expect("the peek Reader's slot");
    let src = type_of(&p, "Src").expect("Src in the table");
    let f = p.vtables[src.as_bits() as usize][slot as usize];
    assert!(f.is_some(), "Src fills its own Reader's slot");
    let fname = p.funcs[f.unwrap() as usize].name.to_string();
    assert!(
        fname.contains("peek"),
        "the fill is the peek member: {fname}"
    );

    // and lib's type fills lib's own — the two dispatch lanes never mix
    let rslot = p
        .slot_of(read_idx as u32, 0)
        .expect("the read Reader's slot");
    let log = type_of(&p, "Log").expect("Log in the table");
    let rf = p.vtables[log.as_bits() as usize][rslot as usize];
    assert!(rf.is_some(), "Log fills lib's own Reader's slot");
    let rname = p.funcs[rf.unwrap() as usize].name.to_string();
    assert!(
        rname.contains("read"),
        "the fill is the read member: {rname}"
    );

    // and both dispatches answer at run time
    let got = run_main(p);
    assert_eq!(
        got, 41,
        "each package's Reader dispatches through its own slots"
    );
}
