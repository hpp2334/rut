//! Module loading: compile a library, use one of its functions, link
//!.

mod common;
use common::empty;

use rut_ast::parser::Mode;

/// One source pkg over the auto core — the chain's graph. Closure and
/// shape refusals come back as one span-0 diagnostic.
fn compiled(spec: &str, src: &str) -> rut_compiler::GraphOutput {
    graph_of(
        rut_driver::Session::builder()
            .bundle(rut_driver::BundleBuilder::module(spec, src, Mode::Impl).build())
            .build()
            .compile(),
    )
}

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

/// One world: `root` plus its declared deps, each dep a source pkg —
/// the root's manifest names the heads it uses (the nameability law)
/// and the graph builds each dep's exports from its source, linking
/// internally.
fn world(root: &str, src: &str, deps: &[(&str, &str)]) -> rut_compiler::GraphOutput {
    let names: Vec<&str> = deps.iter().map(|(n, _)| *n).collect();
    let mut program = rut_driver::BundleBuilder::module(root, src, Mode::Impl)
        .manifest(rut_driver::Manifest::lib(root, &names));
    for (name, dep_src) in deps {
        program = program.pkg(rut_driver::Pkg::builder(name, dep_src, Mode::Impl).build());
    }
    graph_of(
        rut_driver::Session::builder()
            .bundle(program.build())
            .build()
            .compile(),
    )
}

#[test]
fn uses_and_links_a_function() {
    // dep "math" exports `add`; the root uses the name and the LINKED
    // program carries both units — the graph builds the dep's exports
    // from its source and links internally
    let out = world(
        "app",
        "use math::{add};\nentry fn main() -> i32 { return add(2, 3); }\n",
        &[(
            "math",
            "pub fn add(a: i32, b: i32) -> i32 { return a + b; }\n\
             entry fn main() -> i32 { return add(1, 2); }\n",
        )],
    );
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let linked = out.program.expect("linked program");
    // core is a real source package now (its functions ride the link),
    // so find the units by name rather than by index
    let add = linked
        .funcs
        .iter()
        .position(|f| linked.interner.name(f.name) == "add")
        .expect("math::add");
    let calls_add = linked.funcs.iter().any(|f| {
        f.code
            .iter()
            .any(|op| matches!(op, rut_ir::ops::Op::Call { func, .. } if *func as usize == add))
    });
    assert!(calls_add, "app calls math::add");

    // binary round-trips
    let bytes = rut_ir::binary::encode(&linked);
    let back = rut_ir::binary::decode(&bytes).expect("decode");
    assert_eq!(back.funcs.len(), linked.funcs.len());
}

#[test]
fn uses_of_an_unmounted_module_error() {
    // the run chain mounts core and the optional packages, but
    // resolution is exact: a name nothing answers to is a load error,
    // never a silent binding
    let out = compiled(
        "app",
        "use math::{add};\nentry fn main() -> i32 { return add(1, 2); }\n",
    );
    assert!(
        out.diags
            .iter()
            .any(|d| d.msg.contains("`rut.jsonc` `deps`") || d.msg.contains("`math`")),
        "{:?}",
        out.diags
    );
}

#[test]
fn uses_and_links_a_type() {
    // dep "geo" exports a record + a fn returning it; the root
    // constructs the used type and reads its fields. The constructed
    // Point escapes through `sink` — a recursive fn is never inlined,
    // so the record is a real call argument and keeps its mint (the
    // err-channel phase-1 return-position fusion elides an inlined
    // construct-then-read; an escaping construction must still mint,
    // and this test pins the linked-type id on that mint).
    let out = world(
        "app",
        "use geo::{Point, origin};\n\
         fn mk() -> Point { return Point { x: 1, y: 2 }; }\n\
         fn sink(p: Point, n: i32) -> i32 {\n\
             if (n <= 0) { return p.y; }\n\
             return sink(p, n - 1);\n\
         }\n\
         entry fn main() -> i32 {\n\
             let p: Point = mk();\n\
             let q: Point = origin();\n\
             return sink(p, 1) + q.y;\n\
         }\n",
        &[(
            "geo",
            "struct Point { pub x: i32; pub y: i32; }\n             pub fn origin() -> Point { return Point { x: 0, y: 0 }; }\n             entry fn main() -> i32 { return 0; }\n",
        )],
    );
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let linked = out.program.expect("linked program");
    // the used type made it into the global table once — the
    // `(scope, block) → (local, row)` walk, ids minted as
    // `TypeId::pack(scope, local)` pairs
    let point_ids: Vec<rut_ir::types::TypeId> = linked
        .types
        .blocks
        .iter()
        .enumerate()
        .filter_map(|(s, b)| {
            let block = b.as_ref()?;
            Some(
                block
                    .rows
                    .iter()
                    .enumerate()
                    .filter(|(_, row)| linked.interner.name(row.name) == "Point")
                    .map(move |(l, _)| rut_ir::types::TypeId::pack(s as u16, l as u32)),
            )
        })
        .flatten()
        .collect();
    assert_eq!(point_ids.len(), 1, "Point appears exactly once");
    let point = point_ids[0];
    // app's own funcs are appended after geo's (main, origin)
    let app: Vec<&rut_ir::program::FuncCode> = linked.funcs.iter().skip(2).collect();
    let made = app.iter().flat_map(|f| &f.code).any(|op| {
        matches!(
            op,
            rut_ir::ops::Op::MakeRecord { ty, .. } if *ty == point
        )
    });
    let read = app
        .iter()
        .flat_map(|f| &f.code)
        .any(|op| matches!(op, rut_ir::ops::Op::GetF { .. }));
    assert!(made, "app constructs the used Point");
    assert!(read, "app reads a used field");
}

#[test]
fn binary_round_trips_the_whole_exports() {
    // the linked program rides the wire row-for-row: its fns, type
    // descriptors, and exports survive decode(encode(p)) exactly — a
    // consumer reads back what the graph linked. (The unit exports
    // section's own row-level wire law is pinned in rut-ir —
    // `binary.rs`'s `exports_round_trip_row_for_row`; the graph's
    // unit records are internal staging, and the linked record's
    // `.exports` carries the merge — populated at link.)
    let out = world(
        "app",
        "use geo::{Point, origin};\n\
         entry fn main() -> i32 { let p: Point = origin(); return p.x; }\n",
        &[(
            "geo",
            "pub struct Point { pub x: i32; pub y: i32; \n pub fn area(self) -> i32 { return self.x * self.y; } }\n             pub fn origin() -> Point { return Point { x: 0, y: 0 }; }\n             entry fn main() -> i32 { return 0; }\n",
        )],
    );
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let p = out.program.expect("linked program");
    assert!(
        p.funcs.iter().any(|f| p.name_of(f.name) == "area")
            && p.types
                .blocks
                .iter()
                .flatten()
                .flat_map(|b| b.rows.iter())
                .any(|row| p.interner.name(row.name) == "Point"),
        "the linked world carries geo's members"
    );
    let back = rut_ir::binary::decode(&rut_ir::binary::encode(&p)).expect("decode");
    assert_eq!(back.funcs.len(), p.funcs.len(), "every fn rides");
    assert_eq!(
        back.types
            .blocks
            .iter()
            .flatten()
            .map(|b| b.rows.len())
            .sum::<usize>(),
        p.types
            .blocks
            .iter()
            .flatten()
            .map(|b| b.rows.len())
            .sum::<usize>(),
        "every type row rides"
    );
}

#[test]
fn graph_compiles_and_links_uses_in_order() {
    let out = graph_of(
        rut_driver::Session::builder()
            .bundle(
                rut_driver::Bundle::builder()
                    .pkg(
                        rut_driver::Pkg::builder(
                            "math",
                            "pub fn seven() -> i32 { return 7; }\n\
                             entry fn main() -> i32 { return seven(); }\n",
                            Mode::Impl,
                        )
                        .build(),
                    )
                    // the consumer declares the head it names (the nameability
                    // law — mounted-but-undeclared is D5)
                    .pkg(
                        rut_driver::Pkg::builder(
                            "app_main",
                            "use math::{ seven };\n\
                             entry fn main() -> i32 { return seven(); }\n",
                            Mode::Impl,
                        )
                        .manifest(rut_driver::Manifest::lib("app_main", &["math"]))
                        .build(),
                    )
                    .root("app_main")
                    .build(),
            )
            .build()
            .compile(),
    );
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let p = out.program.expect("linked program");
    // core is a source package now; find the units by name
    let seven = p
        .funcs
        .iter()
        .position(|f| p.interner.name(f.name) == "seven")
        .expect("math::seven");
    let calls_seven = p.funcs.iter().any(|f| {
        f.code
            .iter()
            .any(|op| matches!(op, rut_ir::ops::Op::Call { func, .. } if *func as usize == seven))
    });
    assert!(calls_seven);
    let bytes = rut_ir::binary::encode(&p);
    assert!(rut_ir::binary::decode(&bytes).is_ok());
}

#[test]
fn graph_threads_a_type_through_a_chain() {
    let out = graph_of(
        rut_driver::Session::builder()
            .bundle(
                rut_driver::Bundle::builder()
                    .pkg(
                        rut_driver::Pkg::builder(
                            "geo_base",
                            "struct Point { pub x: i32; pub y: i32; }\n                             pub fn origin() -> Point { return Point { x: 0, y: 0 }; }\n                             entry fn main() -> i32 { return 0; }\n",
                            Mode::Impl,
                        )
                        .build(),
                    )
                    // the chain's consumers declare the heads they name (the
                    // nameability law — mounted-but-undeclared is D5)
                    .pkg(
                        rut_driver::Pkg::builder(
                            "geo_mid",
                            "use geo_base::{Point, origin};\n\
                             pub fn shifted() -> Point { return origin(); }\n\
                             entry fn main() -> i32 { return 0; }\n",
                            Mode::Impl,
                        )
                        .manifest(rut_driver::Manifest::lib("geo_mid", &["geo_base"]))
                        .build(),
                    )
                    .pkg(
                        rut_driver::Pkg::builder(
                            "app_main",
                            "use geo_base::{Point};\n\
                             use geo_mid::{shifted};\n\
                             entry fn main() -> i32 { let p: Point = shifted(); return p.x; }\n",
                            Mode::Impl,
                        )
                        .manifest(rut_driver::Manifest::lib(
                            "app_main",
                            &["geo_base", "geo_mid"],
                        ))
                        .build(),
                    )
                    .root("app_main")
                    .build(),
            )
            .build()
            .compile(),
    );
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let p = out.program.expect("linked program");
    let points = p
        .types
        .blocks
        .iter()
        .flatten()
        .flat_map(|b| b.rows.iter())
        .filter(|row| p.interner.name(row.name) == "Point")
        .count();
    assert_eq!(
        points, 1,
        "Point is shared across the chain, not duplicated"
    );
}

#[test]
fn gen_module_source_compiles() {
    // the hermetic gen fixture — one file, one module unit
    let gen =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/sibs/gen/src/mod.rut");
    let base =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/sibs/base/src/mod.rut");
    let merged = std::fs::read_to_string(&gen).expect("read");
    assert!(merged.contains("struct Box<T>"), "Box is here");
    let base_src = std::fs::read_to_string(&base).expect("read base");
    let src = format!(
        "{merged}\nentry fn main() -> i32 {{\n\
             let v: Box<i32> = Box::new();\n\
             v.push(1);\n\
             v.push(2);\n\
             return v.len();\n\
         }}\n"
    );
    let out = world("gen", &src, &[("base", &base_src)]);
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let p = out.program.expect("program");
    assert_eq!(
        p.types
            .blocks
            .iter()
            .flatten()
            .flat_map(|b| b.rows.iter())
            .filter(|t| p.name_of(t.name) == "Box<i32>")
            .count(),
        1
    );
}

#[test]
fn loads_a_directory_graph() {
    let base = rut_testkit::Scratch::new("load-test");
    let app = base.join("app");
    let lib = base.join("lib");
    std::fs::create_dir_all(&app).unwrap();
    std::fs::create_dir_all(&lib).unwrap();
    std::fs::write(
        app.join("rut.jsonc"),
        r#"{"name": "app_main", "deps": {"math": {"path": "../lib"}}}"#,
    )
    .unwrap();

    std::fs::create_dir_all(app.join("src")).unwrap();
    std::fs::write(
        app.join("src/mod.rut"),
        "use math::{seven};\nentry fn main() -> i32 { return seven(); }\n",
    )
    .unwrap();
    std::fs::write(lib.join("rut.jsonc"), r#"{"name": "math"}"#).unwrap();
    std::fs::create_dir_all(lib.join("src")).unwrap();
    std::fs::write(
        lib.join("src/mod.rut"),
        "pub fn seven() -> i32 { return 7; }\n",
    )
    .unwrap();

    let loaded = common::load(&app, &empty()).expect("load_dir");
    let program = loaded
        .pkgs()
        .iter()
        .cloned()
        .fold(
            rut_driver::Bundle::builder().root(loaded.pkg_name()),
            |b, p| b.pkg(p),
        )
        .build();
    let out = rut_driver::Session::builder()
        .bundle(program)
        .build()
        .compile()
        .expect("compile_dir");
    assert!(out.graph.diags.is_empty(), "{:?}", out.graph.diags);
    let p = out.graph.program.expect("linked program");
    // math::seven called from app_main
    let call = p
        .funcs
        .iter()
        .flat_map(|f| &f.code)
        .find_map(|op| match op {
            rut_ir::ops::Op::Call { func, .. } => Some(*func),
            _ => None,
        });
    assert!(call.is_some(), "cross-module call present");
}

#[test]
fn consumer_uses_gen_box() {
    // gen LINKS (the linkable-classes phase): the consumer's
    // `Box<i32>` instantiates as a mirror row and requests the bodies
    // from gen's unit (owner-anchored generics); the methods bind
    // through the exports' inherent rows
    let gen =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/sibs/gen/src/mod.rut");
    let base =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/sibs/base/src/mod.rut");
    let coll_src = std::fs::read_to_string(&gen).expect("read");
    let base_src = std::fs::read_to_string(&base).expect("read base");
    let out = graph_of(
        rut_driver::Session::builder()
            .bundle(
                rut_driver::Bundle::builder()
                    // base first: the gen source uses its base import
                    .pkg(rut_driver::Pkg::builder("base", base_src.as_str(), Mode::Impl).build())
                    .pkg(
                        rut_driver::Pkg::builder("gen", coll_src.as_str(), Mode::Impl)
                            .manifest(rut_driver::Manifest::lib("gen", &["base"]))
                            .build(),
                    )
                    .pkg(
                        rut_driver::Pkg::builder(
                            "app_main",
                            "use gen::{ Box };\n\
                             entry fn main() -> i32 {\n\
                                 let v: Box<i32> = Box::new();\n\
                                 v.push(1);\n\
                                 v.push(2);\n\
                                 return v.len();\n\
                             }\n",
                            Mode::Impl,
                        )
                        // the consumer declares the head it names (the
                        // nameability law — mounted-but-undeclared is D5)
                        .manifest(rut_driver::Manifest::lib("app_main", &["gen"]))
                        .build(),
                    )
                    .root("app_main")
                    .build(),
            )
            .build()
            .compile(),
    );
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let p = out.program.expect("program");
    assert_eq!(
        p.funcs
            .iter()
            .filter(|f| p.name_of(f.name) == "main")
            .count(),
        1
    );
    // the consumer's `Box<i32>` and gen's own row unify through the
    // ledger: ONE program-wide instantiation (dead mirrors may sit in
    // the merged table, but every ledger row maps to one id)
    let mut tys: Vec<u32> = p
        .inst_types
        .iter()
        .filter(|r| {
            p.interner.name(r.owner) == "gen"
                && p.interner.name(r.decl) == "Box"
                && r.args.iter().all(|&a| p.type_name(a) == "i32")
        })
        .map(|r| r.ty.as_bits())
        .collect();
    tys.sort();
    tys.dedup();
    assert_eq!(tys.len(), 1, "one program-wide Box<i32> row: {tys:?}");
}

#[test]
fn graph_reports_a_missing_dependency() {
    let out = compiled(
        "app_main",
        "use missing::{nope};\n\
                 entry fn main() -> i32 { return 0; }\n",
    );
    assert!(out.program.is_none());
    assert!(
        out.diags
            .iter()
            .any(|d| d.msg.contains("`rut.jsonc` `deps`")),
        "{:?}",
        out.diags
    );
}

/// A tuple cannot forge a DEPENDENCY's record either: the same
/// tuple-widening gate runs across the bound exports, so the forged
/// initializer diagnoses instead of compiling and running.
#[test]
fn a_tuple_does_not_forge_a_dependency_record() {
    let out = world(
        "app",
        "use lib::{ Secret };\n\
         entry fn main() -> i32 {\n\
             let s: Secret = (\"forged\", 9);\n\
             s.show();\n\
             return 0;\n\
         }\n",
        &[(
            "lib",
            "pub struct Secret {\n\
             \x20   tag: str;\n\
             \x20   n: i32;\n\
             \x20   pub fn show(self) -> i32 { return self.n; }\n\
             }\n",
        )],
    );
    assert!(
        out.diags
            .iter()
            .any(|d| d.msg.contains("Secret") && d.msg.contains("initializer")),
        "a tuple must not initialize a used record: {:?}",
        out.diags
    );
}

/// A tuple is not a record in the CURRENT module either: the
/// tuple-widening arm must require BOTH sides to be tuple-named. The
/// round-3 guard checked only the value's name, so `(1u32, "x")` forged
/// any record with the same field order.
#[test]
fn a_tuple_does_not_forge_a_record() {
    let ds = compiled(
        "test",
        "struct P { a: u32; s: str; }\n\
         entry fn main() -> i32 {\n\
             let p: P = (1u32, \"x\");\n\
             return 0;\n\
         }\n",
    )
    .diags
    .iter()
    .map(|d| d.msg.clone())
    .collect::<Vec<_>>();
    assert!(
        ds.iter()
            .any(|d| d.contains("let `p` is `P`") && d.contains("initializer")),
        "a tuple must not initialize a record: {ds:?}"
    );
}

/// The widening lane carries no committed debug probe: a non-widening
/// tuple assignment prints the real diagnostic only (the round-3 probe
/// dumped raw type ids to user stderr).
#[test]
fn the_widening_lane_carries_no_debug_probe() {
    let src = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../rut-compiler/src/lir/call/mod.rs"
    ))
    .expect("the lir widening source is readable");
    assert!(
        !src.contains("TW-MISS"),
        "the widening lane must not print a debug probe"
    );
}

/// Tuple widening has no implicit optional step: tuple fields are raw
/// cells and the slot-coercion lane emits no element-wise `MakeOpt`, so
/// a non-optional tuple must not flow into an optional-element tuple (or
/// an outer optional tuple). Equal-shape tuple widening still works.
#[test]
fn tuple_widening_does_not_add_optionals() {
    let msgs = |src: &str| -> Vec<String> {
        compiled("test", src)
            .diags
            .iter()
            .map(|d| d.msg.clone())
            .collect()
    };
    let ds = msgs(
        "entry fn main() -> i32 {\n\
                   let t: (u32, str) = (1u32, \"a\");\n\
                   let x: (u32, ?str) = t;\n\
                   return 0;\n\
                   }\n",
    );
    assert!(
        ds.iter()
            .any(|d| d.contains("let `x` is `(u32, ?str)`") && d.contains("initializer")),
        "a non-optional tuple element must not widen to optional: {ds:?}"
    );

    let ds = msgs(
        "entry fn main() -> i32 {\n\
                   let t: (u32, str) = (1u32, \"a\");\n\
                   let a: ?(u32, ?str) = t;\n\
                   return 0;\n\
                   }\n",
    );
    assert!(
        ds.iter()
            .any(|d| d.contains("let `a` is `?(u32, ?str)`") && d.contains("initializer")),
        "a tuple must not implicitly become an outer optional: {ds:?}"
    );

    // the identical spelling still widens (the equal-shape lane)
    let ds = msgs(
        "entry fn main() -> i32 {\n\
                   let t: (u32, str) = (1u32, \"a\");\n\
                   let x: (u32, str) = t;\n\
                   return 0;\n\
                   }\n",
    );
    assert!(
        ds.is_empty(),
        "equal-shape tuple widening stays legal: {ds:?}"
    );
}
