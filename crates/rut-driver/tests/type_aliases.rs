//! Type aliases, union bounds, and inline `requires` end to end
//!: transparency through params/fields/chains, the
//! recursion and bound-only diagnostics, admission at the call site
//! (concrete by id, interfaces by their declared conformance,
//! interface objects implement nothing), and cross-module `pub type`
//! export.

mod common;
/// One source pkg over the auto core — the chain's graph. Closure and
/// shape refusals come back as one span-0 diagnostic.
fn compiled(spec: &str, src: &str) -> common::GraphOutput {
    graph_of(
        rut_driver::Session::builder()
            .bundle(rut_driver::BundleBuilder::module(spec, src).build())
            .build()
            .compile(),
    )
}

#[allow(dead_code)]
fn graph_of(c: Result<rut_driver::CompiledRun, rut_driver::RunError>) -> common::GraphOutput {
    match c {
        Ok(c) => common::GraphOutput::from_compiled(c.clone()),
        Err(e) => common::GraphOutput {
            diags: vec![common::test_diag(e.message)],
            program: None,
        },
    }
}

/// One source pkg over the auto core — the chain's graph. Closure and
/// shape refusals come back as one span-0 diagnostic. These tests
/// exercise alias and bound semantics, not use discipline.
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

/// One world: `root` plus its declared deps, each dep a source pkg —
/// the root's manifest names the heads it uses (the nameability law)
/// and the graph builds each dep's surface from its source, linking
/// internally.
fn world(root: &str, src: &str, deps: &[(&str, &str)]) -> common::GraphOutput {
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
    compile(src)
        .diags
        .iter()
        .map(|d| d.message.clone())
        .collect()
}

#[test]
fn alias_is_transparent_in_params_fields_and_lets() {
    let out = compile(
        "type Meters = int64;\n         struct Trip { public dist: Meters }\n         function walk(m: Meters) -> Meters { return m; }\n         offer function main() -> int32 {\n             let d: Meters = 42;\n             let t: Trip = Trip { dist: d };\n             let n = walk(t.dist);\n             return n as int32;\n         }\n",
    );
    assert!(out.diags.is_empty(), "{:?}", out.diags);
}

fn run_main(src: &str) -> i32 {
    let compiled = rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("test", src).build())
        .build()
        .compile()
        .expect("compile");
    let out = common::GraphOutput::from_compiled(compiled.clone());
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let mut vm = common::TestVm::new_from_compiled(compiled)
        .expect("compiled")
        .build()
        .expect("vm");
    vm.call::<_, i32>("main", ()).expect("run")
}

fn alias_chain_source(n: usize) -> String {
    let mut src = String::new();
    for i in 0..n - 1 {
        src.push_str(&format!("type T{i} = T{};\n", i + 1));
    }
    src.push_str(&format!("type T{} = int32;\n", n - 1));
    src.push_str("offer function main() -> int32 { let v: T0 = 42; return v; }\n");
    src
}

#[test]
fn alias_chains_expand() {
    let out = compile(
        "type A = B;\n\
         type B = C;\n\
         type C = int64;\n\
         function f(x: A) -> C { return x; }\n\
         offer function main() -> int32 { let v: A = 7; return f(v) as int32; }\n",
    );
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    for n in [800usize, 1000] {
        assert_eq!(run_main(&alias_chain_source(n)), 42, "n={n}");
    }
}

#[test]
fn forward_referenced_alias_is_legal() {
    // pass 1b validates targets after pass 1a declared every name
    let out = compile(
        "function f(x: Later) -> Later { return x; }\n\
         type Later = int64;\n\
         offer function main() -> int32 { let v: Later = 3; return f(v) as int32; }\n",
    );
    assert!(out.diags.is_empty(), "{:?}", out.diags);
}

#[test]
fn recursive_alias_diagnoses() {
    let ds = diags_of(
        "type A = B;\n\
         type B = A;\n\
         offer function main() -> int32 { return 0; }\n",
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
         offer function main() -> int32 { return 0; }\n",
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
        "type Num = int32 | string;\n\
         export function f(x: Num) -> int32 { return 0; }\n\
         offer function main() -> int32 { return 0; }\n",
    );
    assert!(
        ds.iter().any(|d| d.contains("bound-only")),
        "union alias in a value position must diagnose: {ds:?}"
    );
    // so does an inline union type — a param list is a value position,
    // so `|` is not even valid type syntax there
    let ds = diags_of(
        "export function g(x: int32 | string) -> int32 { return 0; }\n\
         offer function main() -> int32 { return 0; }\n",
    );
    assert!(
        !ds.is_empty(),
        "an inline union in a value position is a compile error: {ds:?}"
    );
}

#[test]
fn bound_admits_each_union_member_and_fails_outside() {
    let src = "\
function tag<T requires int32 | string>(x: T) -> int32 { return 0; }\n\
offer function main() -> int32 {\n\
    let a = tag(5);\n\
    let b = tag(\"s\");\n\
    return a + b;\n\
}\n\
";
    let out = compile(src);
    assert!(
        out.diags.is_empty(),
        "int32 and string both satisfy: {:?}",
        out.diags
    );

    let ds = diags_of(
        "function tag<T requires int32 | string>(x: T) -> int32 { return 0; }\n\
         offer function main() -> int32 { return tag(true); }\n",
    );
    assert!(
        ds.iter()
            .any(|d| d.contains("does not satisfy") && d.contains("int32 | string")),
        "the failure names the bound: {ds:?}"
    );
}

#[test]
fn iface_member_bound_via_declared_conformance() {
    let src = "interface Enc { function enc(self) -> bytes; }\nstruct Token implement Enc { v: int32; \n    public function new() -> Self { return Token { v: 1 }; }\n    public function enc(self) -> bytes { return bytes(0); }\n}\nfunction seal<T requires Enc>(x: T) -> int32 {\n    let e: Enc = x;\n    return e.enc().length();\n}\noffer function main() -> int32 { let t: Token = Token::new(); return seal(t); }\n";
    let out = compile(src);
    assert!(
        out.diags.is_empty(),
        "Token implements Enc: {:?}",
        out.diags
    );

    // str has no members — the bound names it
    let ds = diags_of(
        "interface Enc { function enc(self) -> bytes; }\n         struct Token implement Enc { v: int32; \n\n             public function new() -> Self { return Token { v: 1 }; }\n             public function enc(self) -> bytes { return bytes(0); }\n         }\n         function seal<T requires Enc>(x: T) -> int32 { return 0; }\n         offer function main() -> int32 { return seal(\"nope\"); }\n",
    );
    assert!(
        ds.iter()
            .any(|d| d.contains("`string` does not implement") && d.contains("Enc")),
        "no satisfaction for str: {ds:?}"
    );
}

#[test]
fn iface_object_implements_nothing() {
    // an interface-object value satisfies no bound —
    // only a concrete type with the members does
    let ds = diags_of(
        "interface Enc { function enc(self) -> bytes; }\n         struct Token implement Enc { v: int32; \n\n             public function new() -> Self { return Token { v: 1 }; }\n             public function enc(self) -> bytes { return bytes(0); }\n         }\n         function seal<T requires Enc>(x: T) -> int32 { return 0; }\n         offer function main() -> int32 {\n             let w: Enc = Token::new();\n             return seal(w);\n         }\n",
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
        "         function hold<T, U requires [T]>(x: U) -> int32 { return 0; }\n\
         offer function main() -> int32 {\n\
             let a = [0; 2];\n\
             return hold::<int32, [int32]>(a);\n\
         }\n",
    );
    assert!(out.diags.is_empty(), "{:?}", out.diags);

    // U = [str] does not satisfy `U requires [i32]`
    let ds = diags_of(
        "         function hold<T, U requires [T]>(x: U) -> int32 { return 0; }\n\
         offer function main() -> int32 {\n\
             let s = [\"\", \"\"];\n\
             return hold::<int32, [string]>(s);\n\
         }\n",
    );
    assert!(
        ds.iter().any(|d| d.contains("does not satisfy")),
        "[string] ≠ [int32]: {ds:?}"
    );
}

#[test]
fn method_bounds_parse_and_collect() {
    // a bounded method parses, collects, and compiles when uncalled —
    // the bound rides the method declaration
    let out = compile(
        "interface Enc { function enc(self) -> bytes; }\n         struct Token implement Enc { v: int32; \n public function enc(self) -> bytes { return bytes(0); } }\n         struct W { v: int32; \n\n             function new() -> Self { return Self { v: 0 }; }\n             function wrap<T requires Enc>(self, x: T) -> int32 { return 0; }\n         }\n         offer function main() -> int32 { let w: W = W::new(); return w.v; }\n",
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
        "export type Meters = int64;\n\
         type Mix = int32 | string;\n\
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
         offer function main() -> int32 {\n\
             let d: Meters = 9;\n\
             return m(d) as int32;\n\
         }\n",
        &[(
            "units",
            "export type Meters = int64;\n\
             type Mix = int32 | string;\n\
             export function m(v: Meters) -> Meters { return v; }\n",
        )],
    );
    assert!(
        out.diags.is_empty(),
        "cross-module transparency: {:?}",
        out.diags
    );
    let _linked = out.program.expect("linked program");
    // ... but the union alias's name never crossed — using it diagnoses
    let ds = world(
        "app",
        "import { Mix } from \"units\";\noffer function main() -> int32 { let x: Mix = 0; return 0; }\n",
        &[(
            "units",
            "type Mix = int32 | string;\noffer function main() -> int32 { return 0; }\n",
        )],
    )
    .diags
    .iter()
    .map(|d| d.message.clone())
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
        "struct S { public v: int32 }\n         type S = int64;\n         offer function main() -> int32 { return 0; }\n",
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
        "type HashMap<K, int64> = int64;\n\
         offer function main() -> int32 { return 0; }\n",
    );
    assert!(
        ds.iter()
            .any(|d| d.contains("expected `=`") && d.contains("found `<`")),
        "a generic alias head is a parse error again: {ds:?}"
    );
    // the empty head died with the same seam
    let ds = diags_of(
        "type Foo<> = int64;\n\
         offer function main() -> int32 { return 0; }\n",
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
        "struct C { }\n type C = int64;\n offer function main() -> int32 { return 0; }\n",
        "type C = int64;\n struct C { }\n offer function main() -> int32 { return 0; }\n",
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
        "struct W<T> { public v: T }\n type W = int64;\n offer function main() -> int32 { return 0; }\n",
        "type W = int64;\n struct W<T> { public v: T }\n offer function main() -> int32 { return 0; }\n",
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
    let ds = diags_of(
        "type A = int64;\n type A = string;\n offer function main() -> int32 { return 0; }\n",
    );
    assert!(
        ds.iter().any(
            |d| d.contains("duplicate name `A`") && d.contains("the alias already declares it")
        ),
        "two aliases, one name: {ds:?}"
    );
    // alias-vs-enum and alias-vs-interface (the legs that never had a lift)
    let ds =
        diags_of("enum E { M }\n type E = int64;\n offer function main() -> int32 { return 0; }\n");
    assert!(
        ds.iter().any(
            |d| d.contains("duplicate name `E`") && d.contains("the enum already declares it")
        ),
        "{ds:?}"
    );
    let ds = diags_of(
        "interface T { }\n type T = int64;\n offer function main() -> int32 { return 0; }\n",
    );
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
         offer function main() -> int32 { return 0; }\n",
    );
    assert!(
        ds.iter().any(|d| d.contains("unknown type `NotAType`")),
        "an unused nonsense alias target must diagnose at the decl: {ds:?}"
    );
    // and the arity of a parameterized target is checked at the decl
    // too (a plain alias takes no arguments)
    let ds = diags_of(
        "type Bar = Missing<int64>;\n\
         offer function main() -> int32 { return 0; }\n",
    );
    assert!(
        ds.iter().any(|d| d.contains("unknown type `Missing`")),
        "an unknown parameterized target head diagnoses at the decl: {ds:?}"
    );
}
