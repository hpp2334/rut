//! Cross-module structural satisfaction — the orphan rule's replacement
//! law set. The orphan gate itself is GONE (nothing registers, so there
//! is nothing to gate; `impl Trait for Type` is unparseable), and the
//! laws that replace it are about WHERE MEMBERS LIVE:
//!
//! - a consumer proves a FOREIGN interface by spelling the members on
//!   its OWN type — the boundary check at the interface-typed call
//!   admits it (the old "foreign trait + local type" shape, without any
//!   registration);
//! - a used type takes no consumer impl blocks — its members live where
//!   the type was declared (the inherent-placement law);
//! - a primitive takes no impl blocks — capability on a value type is
//!   manufactured by a wrapper (a one-field struct) whose inherent impl
//!   carries the members;
//! - `?T`/`[T]` heads are exactly the same law — composites never carry
//!   members, and the wrapper manufacture is the only door;
//! - a unit compiled with no origin map has no registration machinery
//!   to consult at all — a local type's members compile untouched
//!   through the bare single-module run chain (the no-map inertness,
//!   in its modern form).

use rut_driver::GraphOutput;
use rut_driver::Mode;

/// An interface pkg — LINKED into its users (its names bind as used
/// decls carrying the exporter's spec).
const IFACE: &str = "pub interface Mark { fn mark(self) -> i32; }\n";

/// A generic-exporting pkg — SPLICED into its users: its text becomes
/// leaves of the consumer's unit. The concrete box exports the wrapped
/// manufacture (a one-field wrapper over the generic, minted where the
/// generic is local — a consumer wrapping a USED generic instantiation
/// is the one shape the fork does not spell).
const BOX: &str = "pub struct Box<T> {\n    v: T;\n\n    pub fn new(v: T) -> Self {\n        return Self { v: v };\n    }\n    pub fn get(self) -> T { return self.v; }\n}\npub struct IntBox {\n    inner: Box<i32>;\n\n    pub fn new(v: i32) -> Self { return IntBox { inner: Box<i32>::new(v) }; }\n    pub fn get(self) -> i32 { return self.inner.get(); }\n}\n";

/// One source pkg over the auto core — the chain's graph. Closure and
/// shape refusals come back as one span-0 diagnostic.
fn compiled(spec: &str, src: &str) -> rut_driver::GraphOutput {
    graph_of(
        rut_driver::Session::builder()
            .bundle(rut_driver::BundleBuilder::module(spec, src, Mode::Impl).build())
            .build()
            .compile(),
    )
}

/// [`compiled`] with the host surface offered: core auto-rides, the
/// surface is an ordinary pkg).
#[allow(dead_code)]
fn compiled_std(spec: &str, src: &str) -> rut_driver::GraphOutput {
    graph_of(
        rut_driver::Session::builder()
            // the root DECLARES its host-surface use (the structural form; the
            // offer stays the walked tree pkg)
            .bundle(
                rut_driver::BundleBuilder::module(spec, src, Mode::Impl)
                    .manifest(rut_driver::Manifest::lib(spec, &["strbuild_host"]))
                    .pkg(
                        rut_native::tree_pkg("strbuild_host")
                            .expect("the toolchain tree's rut/strbuild_host"),
                    )
                    .build(),
            )
            .build()
            .compile(),
    )
}

#[allow(dead_code)]
fn graph_of(c: Result<rut_driver::Compiled, rut_driver::RunError>) -> rut_driver::GraphOutput {
    match c {
        Ok(c) => c.graph,
        Err(e) => rut_driver::GraphOutput {
            diags: vec![rut_lexer::diag::Diag::new(
                rut_lexer::span::Span::new(0, 0),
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
    graph_of(
        rut_driver::Session::builder()
            .bundle(program.build())
            .entrypoint(root)
            .build()
            .compile(),
    )
}

fn diags_of(g: &GraphOutput) -> String {
    g.diags
        .iter()
        .map(|d| d.msg.clone())
        .collect::<Vec<_>>()
        .join("\n")
}

// ---- the legal shapes ------------------------------------------------

#[test]
fn consumer_proves_a_foreign_interface_on_its_own_type() {
    // the digest shape: the interface links from `fmt` (origin fmt),
    // the type and its members are the consumer's own — the boundary
    // check at the interface-typed call runs the member-set match
    let g = graph(&[
        ("fmt", IFACE),
        (
            "app",
            "use fmt::{Mark};\npub fn prove(x: Mark) -> i32 { return x.mark(); }\nstruct Thing impl Mark { n: i32; \n\n    pub fn mark(self) -> i32 { return self.n; }\n}\nentry fn main() -> i32 {\n    let t = Thing { n: 7 };\n    return prove(t);\n}\n",
        ),
    ]);
    assert!(g.diags.is_empty(), "{}", diags_of(&g));
    assert!(g.program.is_some());
}

#[test]
fn the_owning_pkg_proves_its_interface_on_its_own_type() {
    // the trivially-legal shape every program relies on: interface and
    // type in one module, the members on the type's inherent impl
    let g = graph(&[(
        "app",
        "interface Mark { fn mark(self) -> i32; }\nstruct Thing impl Mark { n: i32; \n\n    pub fn mark(self) -> i32 { return self.n; }\n}\nentry fn main() -> i32 { let t = Thing { n: 7 }; return t.mark(); }\n",
    )]);
    assert!(g.diags.is_empty(), "{}", diags_of(&g));
}

#[test]
fn a_consumer_wraps_a_foreign_type_to_prove_the_interface() {
    // the structural fork's third-party shape: the consumer cannot grow
    // members on a used type, so it spells a WRAPPER (a one-field struct)
    // over the foreign value and carries the members there — the
    // boundary check admits the wrapper, never the bare type
    let g = graph(&[
        ("mark", IFACE),
        ("box", BOX),
        (
            "app",
            "use mark::{Mark};\nuse box::{IntBox};\nstruct MarkedBox impl Mark {\n    inner: IntBox;\n\n    pub fn new(v: IntBox) -> Self { return Self { inner: v }; }\n    pub fn mark(self) -> i32 { return self.inner.get(); }\n}\nentry fn main() -> i32 {\n    let m: MarkedBox = MarkedBox::new(IntBox::new(7));\n    return m.mark();\n}\n",
        ),
    ]);
    assert!(g.diags.is_empty(), "{}", diags_of(&g));
    assert!(g.program.is_some());
}

// ---- the placement errors (the orphan gate's replacements) -----------

#[test]
fn impl_is_not_an_item() {
    // the grammar law: `impl` is an ordinary identifier — a module item
    // spelled `impl ..` dies at the item dispatcher
    let g = graph(&[(
        "app",
        "use mark::{Mark};\nstruct Thing { pub n: i32 }\nimpl Mark for Thing {\n    fn mark(self) -> i32 { return self.n; }\n}\nentry fn main() -> i32 { return 0; }\n",
    )]);
    assert!(g.program.is_none(), "`impl` is no item any more");
    let ds = diags_of(&g);
    assert!(ds.contains("expected a declaration, found `impl`"), "{ds}");
}

// ---- the real std pkgs ------------------------------------------------

#[test]
fn consumer_proves_jsonserialize_on_its_own_type() {
    // the survey probe B's modern replacement: json's interface, the
    // consumer's own type, the members on the consumer's inherent impl
    // — the boundary check at the encode_json entry admits it and the
    // document comes back
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut program = rut_driver::Bundle::builder();
    for dir in ["rut/strbuild", "rut/json"] {
        for p in rut_native::dir_pkgs(&root.join(dir))
            .expect("mount tree pkg")
            .pkgs()
        {
            program = program.pkg(p.clone());
        }
    }
    let program = program
        .pkg(rut_native::tree_pkg("strbuild_host").expect("the toolchain tree's rut/strbuild_host"))
        .pkg(
            rut_driver::Pkg::builder(
                "main",
                "use json::{ encode_json, JsonSerialize, JsonWriter };\n\nstruct Todo impl JsonSerialize { name: str; n: i64; \n\n    pub fn encode(self, w: JsonWriter) -> nil {\n        w.begin_object();\n        w.key(\"name\");\n        w.string(self.name);\n        w.key(\"n\");\n        w.number(f\"{self.n}\");\n        w.end_object();\n    }\n}\n\nentry fn main() -> ?str {\n    let (doc, e) = encode_json(Todo { name: \"a\", n: 1 });\n    if (e != nil) { return nil; }\n    return doc;\n}\n",
                Mode::Impl,
            )
            // the root declares the tree pkgs it names (the
            // nameability law — mounted-but-undeclared is D5)
            .manifest(rut_driver::Manifest::lib("main", &["json"]))
            .build(),
        )
        .build();
    let g = graph_of(
        rut_driver::Session::builder()
            .bundle(program)
            .entrypoint("main")
            .build()
            .compile(),
    );
    let ds = diags_of(&g);
    assert!(g.program.is_some(), "{ds}");
}

// ---- the no-map inertness ---------------------------------------------

#[test]
fn no_map_unit_is_inert() {
    // the single-file law (the survey §2.3's fallback, in its modern
    // form): a unit compiled with no origin map has no registration
    // machinery at all — a local type's inherent members compile
    // untouched through the bare single-module run chain
    let out = compiled(
        "app",
        "interface Mark { fn mark(self) -> i32; }\nstruct Thing impl Mark { n: i32; \n\n    pub fn mark(self) -> i32 { return self.n; }\n}\nentry fn main() -> i32 { let t = Thing { n: 7 }; return t.mark(); }\n",
    );
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    assert!(out.program.is_some());
}
