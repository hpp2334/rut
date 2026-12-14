//! Cross-module interfaces & DECLARED conformance: an interface is
//! declared in one module, a type in another, and a consumer names the
//! foreign interface on its own type's head (the clause resolves at the
//! type's module under the ordinary use gate). The declaration is proved
//! once at the type; interface-typed values dispatch through per-type
//! itable fills (global iface ids, one slot per member), and the use
//! statement governs which names the call site sees.

use rut_compiler::GraphOutput;
use rut_driver::Mode;

/// The shapes library: the interface AND both satisfying types live
/// here (each type's inherent impl carries `area`).
const SHAPES: &str = "pub interface Shape { fn area(self) -> f64; }\nstruct Point impl Shape { x: f64; \n pub fn area(self) -> f64 { return self.x; } }\nstruct Circle impl Shape { r: f64; \n pub fn area(self) -> f64 { return self.r; } }\npub fn make_point() -> Point { return Point { x: 3.0 }; }\npub fn pick(k: bool) -> Shape {\n    if (k) { return Point { x: 1.0 }; }\n    return Circle { r: 2.0 };\n}\n";

/// A type library with NO interface and NO members — the interface and
/// the satisfaction live elsewhere (the consumer's own types satisfy).
const SHAPES_LIB: &str =
    "struct Point { pub x: f64 }\npub fn make_point() -> Point { return Point { x: 3.0 }; }\n";

/// The interface + describing module: the interface is extras' own, the
/// satisfying type is the consumer's own — the consumer proves the
/// foreign interface structurally, at the boundary where it passes its
/// value to extras' interface-typed fn.
const EXTRAS: &str = "\
pub interface Shape { fn area(self) -> f64; }
pub fn describe(s: Shape) -> f64 {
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
            rut_driver::Pkg::builder(spec, src, Mode::Impl)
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
            rut_driver::Pkg::builder(spec, src, Mode::Impl)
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
    let flat = rut_compiler::link::flatten(p);
    let limits = rut_vm::interp::Limits {
        fuel: Some(1_000_000),
        heap_limit_bytes: Some(4 * 1024 * 1024),
        interrupt_every: 1024,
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
        .find(|(_, t)| p.name_of(t.name) == name)
        .map(|(i, t)| (i as u32, t))
}

fn type_of(p: &rut_ir::program::Program, name: &str) -> Option<rut_ir::types::TypeId> {
    // the `(scope, block) → (local, row)` walk; a row's id IS its
    // `TypeId::pack(scope, local)` pair
    p.types.blocks.iter().enumerate().find_map(|(s, b)| {
        let block = b.as_ref()?;
        block
            .rows
            .iter()
            .enumerate()
            .find(|(_, row)| p.interner.name(row.name) == name)
            .map(move |(l, _)| rut_ir::types::TypeId::pack(s as u16, l as u32))
    })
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
use shapes::{Point, make_point};
offer fn main() -> i32 {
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
use shapes::{Shape, pick};
offer fn main() -> i32 {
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
                .map(|t| p.name_of(t.name))
                .collect::<Vec<_>>()
        );
    };
    assert_eq!(tdesc.methods.len(), 1);
    let slot = p.slot_of(gid, 0).expect("global slot");
    for ty in ["Point", "Circle"] {
        let t = type_of(&p, ty).unwrap_or_else(|| panic!("{ty} in the global table"));
        let row = &p.vtables[t.scope_id() as usize][t.local_id() as usize];
        let f = row.get(slot as usize).and_then(|f| *f);
        assert!(f.is_some(), "{ty} fills Shape's slot: row {row:?}");
    }
    // and the two rows name DIFFERENT impl fns
    let point_t = type_of(&p, "Point").unwrap();
    let circle_t = type_of(&p, "Circle").unwrap();
    let point = p.vtables[point_t.scope_id() as usize][point_t.local_id() as usize][slot as usize];
    let circle =
        p.vtables[circle_t.scope_id() as usize][circle_t.local_id() as usize][slot as usize];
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
            "use extras::{Shape, describe};\nstruct Square impl Shape { s: f64; \n    pub fn area(self) -> f64 { return self.s * self.s; }\n}\noffer fn main() -> i32 {\n    let d = describe(Square { s: 3.0 });\n    return 0;\n}\n",
        ),
    ]);
    assert!(g.diags.is_empty(), "{:?}", g.diags);
    let p = g
        .program
        .expect("the consumer's own type satisfies the foreign interface");
    // the consumer's boxing site filled the GLOBAL row of its own type
    // under extras' interface (link merges used-interface ids)
    let Some((gid, _)) = iface_of(&p, "Shape") else {
        panic!(
            "Shape in the global interface table: {:?}",
            p.ifaces
                .iter()
                .map(|t| p.name_of(t.name))
                .collect::<Vec<_>>()
        )
    };
    let slot = p.slot_of(gid, 0).expect("global slot");
    let square = type_of(&p, "Square").expect("one global Square");
    let (s, l) = (square.scope_id() as usize, square.local_id() as usize);
    let f = p.vtables[s][l][slot as usize];
    assert!(
        f.is_some(),
        "the boxing site fills Square's row: {:?}",
        p.vtables[s][l]
    );
    let fname = p.name_of(p.funcs[f.unwrap() as usize].name);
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
use shapes::{Point, make_point};
offer fn main() -> i32 {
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
            &format!("{SHAPES}\npub fn describe(s: Shape) -> f64 {{ return s.area(); }}\n"),
        ),
        (
            "app",
            "\
use shapes::{Shape, Point, make_point, describe};
offer fn main() -> i32 {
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
    let didx = p.funcs.iter().position(|f| p.name_of(f.name) == "describe");
    let didx = didx.unwrap_or_else(|| panic!("describe linked:\n{}", compiled.ir_dump()));
    let main = p
        .funcs
        .iter()
        .find(|f| p.name_of(f.name) == "main")
        .unwrap();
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
            "use extras::{Shape, describe};\nstruct TheirType { pub n: i32 }\noffer fn main() -> i32 {\n    let d = describe(TheirType { n: 1 });\n    return 0;\n}\n",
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
            && ds.contains("add `impl Shape` to `TheirType`'s head"),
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
            "use extras::{Shape, describe};\nstruct Odd impl Shape { n: i32; \n    pub fn area(self) -> i32 { return self.n; }\n}\noffer fn main() -> i32 {\n    let d = describe(Odd { n: 1 });\n    return 0;\n}\n",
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
    // program with one merged interface table (no impl registrations —
    // the fills are demand-recorded at boxing sites)
    let compiled = linked(&[
        ("shapes", SHAPES),
        (
            "app",
            "use shapes::{Shape, Point, make_point};\n\
             offer fn main() -> i32 {\n\
                 let p = make_point();\n\
                 let a = p.area();\n\
                 return 0;\n\
             }\n",
        ),
    ]);
    let dump = compiled.ir_dump();
    let p = compiled.graph.program.expect("linked program");
    assert!(iface_of(&p, "Shape").is_some(), "one merged Shape");
    assert!(
        dump.contains("call f") && !dump.contains("calli"),
        "\n{dump}"
    );
}
