//! A6 surface migrations: the `[v; n]` repeat construction,
//! the `&x` address-of (the `make_ptr` spelling is gone), and the purge of
//! the `Array` name — the type is `[T]`, and a retired name is an
//! ordinary unknown name now.

/// One source pkg over the auto core — the chain's graph. Closure and
/// shape refusals come back as one span-0 diagnostic. These tests
/// exercise the migrated surface, not use discipline.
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

/// The linked run's IR dump — the record's own door over the linked
/// program (the lowering pins).
fn ir_dump(src: &str) -> String {
    let compiled = rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("test", src).build())
        .build()
        .compile()
        .expect("compose");
    assert!(
        compiled.graph.diags.is_empty(),
        "{:?}",
        compiled.graph.diags
    );
    compiled.ir_dump()
}

fn diags_of(src: &str) -> Vec<String> {
    compile(src).diags.iter().map(|d| d.msg.clone()).collect()
}

#[test]
fn repeat_compiles_scalar_nil_and_ref_fills() {
    // a scalar fill, a nil fill over a nullable array, and a ref fill
    // (the cell handle shared by every slot)
    let out = compile(
        "struct P { public x: i32 = 0 }\n         offer function main() -> i32 {\n             let a: [i32] = [0; 8];\n             let b: [?i32] = [nil; 4];\n             let p = P { x: 1 };\n             let c: [?P] = [p; 3];\n             let n: i32 = 5;\n             let d: [f64] = [1.5; n * 2];\n             return a.len() + b.len() + c.len() + d.len();\n         }\n",
    );
    assert!(out.diags.is_empty(), "{:?}", out.diags);
}

#[test]
fn nil_fill_lowers_to_arrnew_alone() {
    // the nil fill IS the zero-fill: the memset-struct op needs no loop
    let ir = ir_dump(
        "offer function main() -> i32 {\n\
             let b: [?i32] = [nil; 4];\n\
             return b.len();\n\
         }\n",
    );
    let arrnews = ir.matches("arrnew").count();
    let arrsets = ir.matches("arrset").count();
    assert_eq!(arrnews, 1, "one ArrNew: {ir}");
    assert_eq!(arrsets, 0, "a nil fill must not emit a fill loop: {ir}");
}

#[test]
fn address_of_boxes_the_operand() {
    // a `T` widening into `?T` boxes (the old `make_ptr(v)`):
    // the box the deref-position read consumes
    let ir = ir_dump(
        "struct P { public x: i32 = 0 }\n         function poke(p: ?P) -> i32 { return p!.x; }\n         offer function main() -> i32 {\n             let v = P { x: 9 };\n             let p: ?P = v;\n             let q: ?i32 = 7;\n             return poke(p) + q!;\n         }\n",
    );
    assert!(ir.contains("makeopt"), "the box op must be there: {ir}");
}

#[test]
fn bracket_types_need_no_use_statement() {
    // `[T]` is grammar — a module that never named `Array` still spells it.
    // `str::join` is the primitive's type-method — ambient vocabulary,
    // no `use` needed (the fns are action; a primitive member is not).
    let out = compile(
        "export function join_all(parts: [str]) -> str { return str::join(parts); }\n\
         offer function main() -> i32 { return 0; }\n",
    );
    assert!(
        out.diags.is_empty(),
        "the ambient `str::join` compiles with no use: {:?}",
        out.diags
    );
    let out = compile(
        "function len3(xs: [?i32]) -> i32 { return xs.len(); }\n\
         offer function main() -> i32 {\n\
             let a: [i32] = [0; 3];\n\
             return a.len() + len3([nil; 1]);\n\
         }\n",
    );
    assert!(out.diags.is_empty(), "{:?}", out.diags);
}

#[test]
fn record_shape_is_not_a_sequence() {
    // the one-sequence law: a record does NOT become indexable by having
    // `buf` + `len`. The old DataBuf shape is gone — indexing a struct is
    // the new index diagnostic, and no `b[0]` lowering happens.
    let body = "struct Box2<T> {\n             buf: [?T];\n             len: i32;\n         \n\n             function new() -> Self { return Self { buf: [nil; 4], len: 0 }; }\n             function push(self, v: T) -> nil { self.buf[self.len] = v; self.len += 1; }\n             function get(self, i: i32) -> T { return self.buf[i]!; }\n         }\n         offer function main() -> i32 {\n             let b: Box2<i32> = Box2::new();\n             b.push(5);\n             b.push(7);\n             ";
    let set = diags_of(&format!(
        "{body}b[0] = 6;\n             return 0;\n         }}\n"
    ));
    assert!(
        set.iter()
            .any(|d| d.contains("index assignment needs a sequence ([T]) — found `Box2<i32>`")),
        "the shape no longer lowers an index assignment: {set:?}"
    );
    let get = diags_of(&format!("{body}return b[0]! + b[1]!;\n         }}\n"));
    assert!(
        get.iter()
            .any(|d| d
                .contains("indexing needs a sequence ([T], str, or bytes) — found `Box2<i32>`")),
        "the shape no longer lowers an index read: {get:?}"
    );
}

#[test]
fn nullable_widen_narrow_and_nil_typing() {
    // coercions: `T → ?T` boxes (implicit, cannot fail) — at let,
    // argument, and return positions; `?T → T` is the ASSERT (`e!`) —
    // the let peel demands it (one diagnostic); `nil` types as the
    // expected `?T`, and a nil-vs-primitive let is the mismatch
    // diagnostic. The `== nil` compare stays the guard.
    let ds = diags_of(
        "struct P { public x: i32 = 0 }\n         offer function main() -> i32 {\n             let q: ?i32 = nil;\n             let n: i32 = q;\n             return n;\n         }\n",
    );
    assert!(
        ds.iter()
            .any(|d| d.contains("`?i32` derefs only through `!`")),
        "the un-asserted payload let demands the assert: {ds:?}"
    );
    let ir = ir_dump(
        "struct P { public x: i32 = 0 }\n         function poke(p: ?P) -> i32 { return p!.x; }\n         offer function main() -> i32 {\n             let v = P { x: 8 };\n             let p: ?P = v;\n             let q: ?i32 = nil;\n             let n: i32 = q!;\n             return poke(v) + n * 0 + p!.x * 0 + (q == nil) as i32;\n         }\n",
    );
    assert!(ir.contains("makeopt"), "the T → ?T widen must box: {ir}");
    // a nil literal against a primitive annotation is a type mismatch
    let ds = diags_of(
        "offer function main() -> i32 {\n\
             let x: i32 = nil;\n\
             return x;\n\
         }\n",
    );
    assert!(
        ds.iter()
            .any(|d| d.contains("`i32`") && d.contains("`nil`")),
        "nil against `i32` must diagnose: {ds:?}"
    );
}

#[test]
fn prefix_question_binds_the_following_type_term() {
    // pin (user ruling): `?` applies to the following type
    // TERM — `[?i32]` is `[i32 | nil]` (the ELEMENT is nullable) while
    // `?[i32]` is `[i32] | nil` (the ARRAY is). The checker agrees with
    // the parser shapes: a nil ELEMENT stores into `[?i32]`, nil itself
    // types as `?[i32]`, `T → ?T` boxes the plain array, and the two
    // shapes are not interchangeable.
    let ir = ir_dump(
        "function count(xs: [?i32]) -> i32 { return xs.len(); }\n\
         offer function main() -> i32 {\n\
             let a: [?i32] = [7; 3];\n\
             a[1] = nil;\n\
             let e: ?i32 = a[0];\n\
             let plain: [i32] = [1; 2];\n\
             let b: ?[i32] = plain;\n\
             let n: ?[i32] = nil;\n\
             return count(a) + (b == nil) as i32 + (n == nil) as i32 + e!;\n\
         }\n",
    );
    assert!(
        ir.contains("makeopt"),
        "the `[i32] -> ?[i32]` widen must box: {ir}"
    );

    // `[?i32]` is NOT itself nullable — nil against it is a mismatch
    let ds = diags_of(
        "offer function main() -> i32 {\n\
             let bad: [?i32] = nil;\n\
             return 0;\n\
         }\n",
    );
    assert!(
        ds.iter().any(|d| d.contains("`nil`") && (d.contains("`[?i32]`") || d.contains("`Array<?i32>`"))),
        "nil against `[?i32]` must diagnose — the array itself is not nullable: {ds:?}"
    );
    // an element of `[?i32]` is `?i32`, never `?[i32]`
    let ds = diags_of(
        "offer function main() -> i32 {\n\
             let a: [?i32] = [7; 3];\n\
             let wrong: ?[i32] = a[0];\n\
             return wrong.len();\n\
         }\n",
    );
    assert!(
        !ds.is_empty(),
        "an element of `[?i32]` must not check as `?[i32]`: {ds:?}"
    );
}
