//! Type aliases, union bounds, and inline `requires` end to end
//!: transparency through params/fields/chains, the
//! recursion and bound-only diagnostics, admission at the call site
//! (concrete by id, interfaces by their declared conformance,
//! interface objects implement nothing), and cross-module `pub type`
//! export.

/// One source pkg over the auto core — the chain's graph. Closure and
/// shape refusals come back as one span-0 diagnostic.
fn compiled(spec: &str, src: &str) -> rut_compiler::GraphOutput {
    graph_of(
        rut_driver::Session::builder()
            .bundle(rut_driver::BundleBuilder::module(spec, src).build())
            .build()
            .compile(),
    )
}

/// [`compiled`] with the host surface offered: core auto-rides, the
/// ordinary pkg).
#[allow(dead_code)]
fn compiled_std(spec: &str, src: &str) -> rut_compiler::GraphOutput {
    graph_of(
        rut_driver::Session::builder()
            // the root DECLARES its host-surface use (the structural form; the
            // offer stays the walked tree pkg)
            .bundle(
                rut_driver::BundleBuilder::module(spec, src)
                    .manifest(rut_driver::Manifest::lib(spec, &["strbuild"]))
                    .pkg(
                        rut_native::tree_pkg("strbuild")
                            .expect("the toolchain tree's rut/strbuild"),
                    )
                    .build(),
            )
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

/// One source pkg over the auto core — the chain's graph. Closure and
/// shape refusals come back as one span-0 diagnostic. These tests
/// exercise alias and bound semantics, not use discipline.
fn compile(src: &str) -> rut_compiler::GraphOutput {
    match rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("test", src).build())
        .build()
        .compile()
    {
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
/// and the graph builds each dep's surface from its source, linking
/// internally.
fn world(root: &str, src: &str, deps: &[(&str, &str)]) -> rut_compiler::GraphOutput {
    let names: Vec<&str> = deps.iter().map(|(n, _)| *n).collect();
    let mut program = rut_driver::BundleBuilder::module(root, src)
        .manifest(rut_driver::Manifest::lib(root, &names));
    for (name, dep_src) in deps {
        program = program.pkg(rut_driver::Pkg::builder(name, dep_src).build());
    }
    graph_of(
        rut_driver::Session::builder()
            .bundle(program.build())
            .build()
            .compile(),
    )
}

fn diags_of(src: &str) -> Vec<String> {
    compile(src).diags.iter().map(|d| d.msg.clone()).collect()
}

#[test]
fn alias_is_transparent_in_params_fields_and_lets() {
    let out = compile(
        "type Meters = i64;\n         struct Trip { public dist: Meters }\n         function walk(m: Meters) -> Meters { return m; }\n         offer function main() -> i32 {\n             let d: Meters = 42;\n             let t: Trip = Trip { dist: d };\n             let n = walk(t.dist);\n             return n as i32;\n         }\n",
    );
    assert!(out.diags.is_empty(), "{:?}", out.diags);
}

#[test]
fn alias_chains_expand() {
    let out = compile(
        "type A = B;\n\
         type B = C;\n\
         type C = i64;\n\
         function f(x: A) -> C { return x; }\n\
         offer function main() -> i32 { let v: A = 7; return f(v) as i32; }\n",
    );
    assert!(out.diags.is_empty(), "{:?}", out.diags);
}

#[test]
fn forward_referenced_alias_is_legal() {
    // pass 1b validates targets after pass 1a declared every name
    let out = compile(
        "function f(x: Later) -> Later { return x; }\n\
         type Later = i64;\n\
         offer function main() -> i32 { let v: Later = 3; return f(v) as i32; }\n",
    );
    assert!(out.diags.is_empty(), "{:?}", out.diags);
}

#[test]
fn recursive_alias_diagnoses() {
    let ds = diags_of(
        "type A = B;\n\
         type B = A;\n\
         offer function main() -> i32 { return 0; }\n",
    );
    assert!(
        ds.iter().any(|d| d.contains("recursive type alias")),
        "the cycle must diagnose: {ds:?}"
    );
}

#[test]
fn self_alias_diagnoses() {
    let ds = diags_of(
        "type A = A;\n\
         offer function main() -> i32 { return 0; }\n",
    );
    assert!(
        ds.iter().any(|d| d.contains("recursive type alias")),
        "the self-cycle must diagnose: {ds:?}"
    );
}

#[test]
fn unions_are_bound_only() {
    // a union alias in a value position errors (`pub` so the signature
    // is compiled — the library surface)
    let ds = diags_of(
        "type Num = i32 | str;\n\
         export function f(x: Num) -> i32 { return 0; }\n\
         offer function main() -> i32 { return 0; }\n",
    );
    assert!(
        ds.iter().any(|d| d.contains("bound-only")),
        "union alias in a value position must diagnose: {ds:?}"
    );
    // so does an inline union type — a param list is a value position,
    // so `|` is not even valid type syntax there
    let ds = diags_of(
        "export function g(x: i32 | str) -> i32 { return 0; }\n\
         offer function main() -> i32 { return 0; }\n",
    );
    assert!(
        !ds.is_empty(),
        "an inline union in a value position is a compile error: {ds:?}"
    );
}

#[test]
fn bound_admits_each_union_member_and_fails_outside() {
    let src = "\
function tag<T requires i32 | str>(x: T) -> i32 { return 0; }\n\
offer function main() -> i32 {\n\
    let a = tag(5);\n\
    let b = tag(\"s\");\n\
    return a + b;\n\
}\n\
";
    let out = compile(src);
    assert!(
        out.diags.is_empty(),
        "i32 and str both satisfy: {:?}",
        out.diags
    );

    let ds = diags_of(
        "function tag<T requires i32 | str>(x: T) -> i32 { return 0; }\n\
         offer function main() -> i32 { return tag(true); }\n",
    );
    assert!(
        ds.iter()
            .any(|d| d.contains("does not satisfy") && d.contains("i32 | str")),
        "the failure names the bound: {ds:?}"
    );
}

#[test]
fn iface_member_bound_via_declared_conformance() {
    let src = "interface Enc { function enc(self) -> bytes; }\nstruct Token implement Enc { v: i32; \n    public function new() -> Self { return Token { v: 1 }; }\n    public function enc(self) -> bytes { return bytes(0); }\n}\nfunction seal<T requires Enc>(x: T) -> i32 {\n    let e: Enc = x;\n    return e.enc().len();\n}\noffer function main() -> i32 { let t: Token = Token::new(); return seal(t); }\n";
    let out = compile(src);
    assert!(
        out.diags.is_empty(),
        "Token implements Enc: {:?}",
        out.diags
    );

    // str has no members — the bound names it
    let ds = diags_of(
        "interface Enc { function enc(self) -> bytes; }\n         struct Token implement Enc { v: i32; \n\n             public function new() -> Self { return Token { v: 1 }; }\n             public function enc(self) -> bytes { return bytes(0); }\n         }\n         function seal<T requires Enc>(x: T) -> i32 { return 0; }\n         offer function main() -> i32 { return seal(\"nope\"); }\n",
    );
    assert!(
        ds.iter()
            .any(|d| d.contains("`str` does not implement") && d.contains("Enc")),
        "no satisfaction for str: {ds:?}"
    );
}

#[test]
fn iface_object_implements_nothing() {
    // an interface-object value satisfies no bound —
    // only a concrete type with the members does
    let ds = diags_of(
        "interface Enc { function enc(self) -> bytes; }\n         struct Token implement Enc { v: i32; \n\n             public function new() -> Self { return Token { v: 1 }; }\n             public function enc(self) -> bytes { return bytes(0); }\n         }\n         function seal<T requires Enc>(x: T) -> i32 { return 0; }\n         offer function main() -> i32 {\n             let w: Enc = Token::new();\n             return seal(w);\n         }\n",
    );
    assert!(
        ds.iter().any(|d| d.contains("does not implement")),
        "an interface object satisfies nothing: {ds:?}"
    );
}

#[test]
fn bound_may_reference_another_generic() {
    // `U requires [T]` — resolved under the call-site substitution
    let out = compile(
        "         function hold<T, U requires [T]>(x: U) -> i32 { return 0; }\n\
         offer function main() -> i32 {\n\
             let a = [0; 2];\n\
             return hold<i32, [i32]>(a);\n\
         }\n",
    );
    assert!(out.diags.is_empty(), "{:?}", out.diags);

    // U = [str] does not satisfy `U requires [i32]`
    let ds = diags_of(
        "         function hold<T, U requires [T]>(x: U) -> i32 { return 0; }\n\
         offer function main() -> i32 {\n\
             let s = [\"\", \"\"];\n\
             return hold<i32, [str]>(s);\n\
         }\n",
    );
    assert!(
        ds.iter().any(|d| d.contains("does not satisfy")),
        "[str] ≠ [i32]: {ds:?}"
    );
}

#[test]
fn method_bounds_parse_and_collect() {
    // a bounded method parses, collects, and compiles when uncalled —
    // the bound rides the method declaration
    let out = compile(
        "interface Enc { function enc(self) -> bytes; }\n         struct Token implement Enc { v: i32; \n public function enc(self) -> bytes { return bytes(0); } }\n         struct W { v: i32; \n\n             function new() -> Self { return Self { v: 0 }; }\n             function wrap<T requires Enc>(self, x: T) -> i32 { return 0; }\n         }\n         offer function main() -> i32 { let w: W = W::new(); return w.v; }\n",
    );
    assert!(out.diags.is_empty(), "{:?}", out.diags);
}

#[test]
fn alias_exports_transparently_across_modules() {
    // dep "units": `pub type Meters = i64;` adds a surface row keyed by
    // i64's id — the root uses the NAME with zero changes. The dep
    // compiles clean as its own root first.
    let units = compiled(
        "units",
        "export type Meters = i64;\n\
         type Mix = i32 | str;\n\
         export function m(v: Meters) -> Meters { return v; }\n",
    );
    assert!(units.diags.is_empty(), "{:?}", units.diags);

    // the root uses the name with zero changes: one world, the use
    // rides the surface the graph builds from the dep's source — and
    // the alias minted NO type row of its own (target-keyed
    // transparency: the row points at i64's boot-table id)
    let out = world(
        "app",
        "import { Meters, m } from \"units\";\n\
         offer function main() -> i32 {\n\
             let d: Meters = 9;\n\
             return m(d) as i32;\n\
         }\n",
        &[(
            "units",
            "export type Meters = i64;\n\
             type Mix = i32 | str;\n\
             export function m(v: Meters) -> Meters { return v; }\n",
        )],
    );
    assert!(
        out.diags.is_empty(),
        "cross-module transparency: {:?}",
        out.diags
    );
    let linked = out.program.expect("linked program");
    assert!(
        !linked
            .types
            .rows
            .iter()
            .any(|t| t.name.text.as_ref() == "Meters"),
        "the alias is transparent — no `Meters` row of its own"
    );

    // ... but the union alias's name never crossed — using it diagnoses
    let ds = world(
        "app",
        "import { Mix } from \"units\";\noffer function main() -> i32 { let x: Mix = 0; return 0; }\n",
        &[(
            "units",
            "type Mix = i32 | str;\noffer function main() -> i32 { return 0; }\n",
        )],
    )
    .diags
    .iter()
    .map(|d| d.msg.clone())
    .collect::<Vec<_>>();
    assert!(
        ds.iter().any(|d| d.contains("Mix")),
        "a cross-module union alias use fails as unknown: {ds:?}"
    );
}

#[test]
fn alias_shadows_nothing_and_duplicate_names_diagnose() {
    // an alias colliding with a declared type is a duplicate name
    // (the one-name law, per file): the second spelling errors,
    // citing the first's kind
    let ds = diags_of(
        "struct S { public v: i32 }\n         type S = i64;\n         offer function main() -> i32 { return 0; }\n",
    );
    assert!(
        ds.iter().any(|d| d.contains("duplicate name `S`")
            && d.contains("the struct already declares it in this file")),
        "{ds:?}"
    );
}

// ---- the type-name-law batch (phase 1) → the one-name law ------------
//
// The alias-row form is repealed: the head admits no members (a
// generic head is a parse error again) and one name is one decl —
// the per-file one-name registry now owns the duplicate diagnostics
// (`duplicate name `X` — the <kind> already declares it in this
// file`, cited at whichever spelling registered second). The probed
// five-kind x both-orders matrix diagnoses uniformly.

#[test]
fn alias_head_params_are_a_parse_error_again() {
    // the row grammar's head seam reverts: `type Name<K, ..>` never
    // reaches the checker — the parser expects `=` after the name
    let ds = diags_of(
        "type HashMap<K, i64> = i64;\n\
         offer function main() -> i32 { return 0; }\n",
    );
    assert!(
        ds.iter()
            .any(|d| d.contains("expected `=`") && d.contains("found `<`")),
        "a generic alias head is a parse error again: {ds:?}"
    );
    // the empty head died with the same seam
    let ds = diags_of(
        "type Foo<> = i64;\n\
         offer function main() -> i32 { return 0; }\n",
    );
    assert!(
        ds.iter().any(|d| d.contains("expected `=`")),
        "`<>` is no special grammar: {ds:?}"
    );
}

#[test]
fn one_name_one_decl_diagnoses_in_both_orders() {
    // alias-vs-struct, both orders — the row-vs-struct shape (silent in
    // the struct-first order under the removed lift) cannot even parse
    // now; a PLAIN alias colliding with a struct diagnoses both ways,
    // each order citing the OTHER decl's kind
    for src in [
        "struct C { }\n type C = i64;\n offer function main() -> i32 { return 0; }\n",
        "type C = i64;\n struct C { }\n offer function main() -> i32 { return 0; }\n",
    ] {
        let ds = diags_of(src);
        assert!(
            ds.iter().any(|d| d.contains("duplicate name `C`")
                && (d.contains("the struct already declares it in this file")
                    || d.contains("the alias already declares it in this file"))),
            "alias x struct must diagnose both orders: {ds:?}"
        );
    }
    // alias-vs-generic-struct, both orders (the lifted leg-2 shape)
    for src in [
        "struct W<T> { public v: T }\n type W = i64;\n offer function main() -> i32 { return 0; }\n",
        "type W = i64;\n struct W<T> { public v: T }\n offer function main() -> i32 { return 0; }\n",
    ] {
        let ds = diags_of(src);
        assert!(
            ds.iter().any(|d| d.contains("duplicate name `W`")
                && (d.contains("the struct already declares it in this file")
                    || d.contains("the alias already declares it in this file"))),
            "alias x generic struct must diagnose both orders: {ds:?}"
        );
    }
    // alias-vs-alias (the row-vs-row family shape — two decls, one name)
    let ds =
        diags_of("type A = i64;\n type A = str;\n offer function main() -> i32 { return 0; }\n");
    assert!(
        ds.iter().any(
            |d| d.contains("duplicate name `A`") && d.contains("the alias already declares it")
        ),
        "two aliases, one name: {ds:?}"
    );
    // alias-vs-enum and alias-vs-interface (the legs that never had a lift)
    let ds =
        diags_of("enum E { M }\n type E = i64;\n offer function main() -> i32 { return 0; }\n");
    assert!(
        ds.iter().any(
            |d| d.contains("duplicate name `E`") && d.contains("the enum already declares it")
        ),
        "{ds:?}"
    );
    let ds =
        diags_of("interface T { }\n type T = i64;\n offer function main() -> i32 { return 0; }\n");
    assert!(
        ds.iter()
            .any(|d| d.contains("duplicate name `T`")
                && d.contains("the interface already declares it")),
        "{ds:?}"
    );
}

#[test]
fn alias_target_resolves_at_declaration_used_or_not() {
    // the RHS hole is closed for good: the target head resolves in
    // pass 1b at the DECL — an unused alias with a nonsense target
    // diagnoses with nothing ever expanding it
    let ds = diags_of(
        "type Foo = NotAType;\n\
         offer function main() -> i32 { return 0; }\n",
    );
    assert!(
        ds.iter().any(|d| d.contains("unknown type `NotAType`")),
        "an unused nonsense alias target must diagnose at the decl: {ds:?}"
    );
    // and the arity of a parameterized target is checked at the decl
    // too (a plain alias takes no arguments)
    let ds = diags_of(
        "type Bar = Missing<i64>;\n\
         offer function main() -> i32 { return 0; }\n",
    );
    assert!(
        ds.iter().any(|d| d.contains("unknown type `Missing`")),
        "an unknown parameterized target head diagnoses at the decl: {ds:?}"
    );
}
