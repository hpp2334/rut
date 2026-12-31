//! A6 surface migrations: the `[v; n]` repeat construction,
//! the `&x` address-of (the `make_ptr` spelling is gone), and the purge of
//! the `Array` name — the type is `[T]`, and a retired name is an
//! ordinary unknown name now.

mod common;
/// One source pkg over the auto core — the chain's graph. Closure and
/// shape refusals come back as one span-0 diagnostic. These tests
/// exercise the migrated surface, not use discipline.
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

fn diags_of(src: &str) -> Vec<String> {
    compile(src)
        .diags
        .iter()
        .map(|d| d.message.clone())
        .collect()
}

#[test]
fn repeat_compiles_scalar_nil_and_ref_fills() {
    // a scalar fill, a nil fill over a nullable array, and a ref fill
    // (the cell handle shared by every slot)
    let out = compile(
        "struct P { public x: int32 = 0 }\n         offer function main() -> int32 {\n             let a: [int32] = [0; 8];\n             let b: [?int32] = [nil; 4];\n             let p = P { x: 1 };\n             let c: [?P] = [p; 3];\n             let n: int32 = 5;\n             let d: [float64] = [1.5; n * 2];\n             return a.length() + b.length() + c.length() + d.length();\n         }\n",
    );
    assert!(out.diags.is_empty(), "{:?}", out.diags);
}

#[test]
fn bracket_types_need_no_use_statement() {
    // `[T]` is grammar — a module that never named `Array` still spells it.
    // `str::join` is the primitive's type-method — ambient vocabulary,
    // no `use` needed (the fns are action; a primitive member is not).
    let out = compile(
        "export function join_all(parts: [string]) -> string { return string::join(parts); }\n\
         offer function main() -> int32 { return 0; }\n",
    );
    assert!(
        out.diags.is_empty(),
        "the ambient `string::join` compiles with no use: {:?}",
        out.diags
    );
    let out = compile(
        "function len3(xs: [?int32]) -> int32 { return xs.length(); }\n\
         offer function main() -> int32 {\n\
             let a: [int32] = [0; 3];\n\
             return a.length() + len3([nil; 1]);\n\
         }\n",
    );
    assert!(out.diags.is_empty(), "{:?}", out.diags);
}

#[test]
fn record_shape_is_not_a_sequence() {
    // the one-sequence law: a record does NOT become indexable by having
    // `buf` + `len`. The old DataBuf shape is gone — indexing a struct is
    // the new index diagnostic, and no `b[0]` lowering happens.
    let body = "struct Box2<T> {\n             buf: [?T];\n             len: int32;\n         \n\n             function new() -> Self { return Self { buf: [nil; 4], len: 0 }; }\n             function push(self, v: T) -> nil { self.buf[self.len] = v; self.len += 1; }\n             function get(self, i: int32) -> T { return self.buf[i]!; }\n         }\n         offer function main() -> int32 {\n             let b: Box2<int32> = Box2::new();\n             b.push(5);\n             b.push(7);\n             ";
    let set = diags_of(&format!(
        "{body}b[0] = 6;\n             return 0;\n         }}\n"
    ));
    assert!(
        set.iter()
            .any(|d| d.contains("index assignment needs a sequence ([T]) — found `Box2<int32>`")),
        "the shape no longer lowers an index assignment: {set:?}"
    );
    let get = diags_of(&format!("{body}return b[0]! + b[1]!;\n         }}\n"));
    assert!(
        get.iter().any(|d| d
            .contains("indexing needs a sequence ([T], string, or bytes) — found `Box2<int32>`")),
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
        "struct P { public x: int32 = 0 }\n         offer function main() -> int32 {\n             let q: ?int32 = nil;\n             let n: int32 = q;\n             return n;\n         }\n",
    );
    assert!(
        ds.iter()
            .any(|d| d.contains("`?int32` derefs only through `!`")),
        "the un-asserted payload let demands the assert: {ds:?}"
    );

    // `[?i32]` is NOT itself nullable — nil against it is a mismatch
    let ds = diags_of(
        "offer function main() -> int32 {\n\
             let bad: [?int32] = nil;\n\
             return 0;\n\
         }\n",
    );
    assert!(
        ds.iter()
            .any(|d| d.contains("`nil`")
                && (d.contains("`[?int32]`") || d.contains("`Array<?int32>`"))),
        "nil against `[?int32]` must diagnose — the array itself is not nullable: {ds:?}"
    );
    // an element of `[?i32]` is `?i32`, never `?[i32]`
    let ds = diags_of(
        "offer function main() -> int32 {\n\
             let a: [?int32] = [7; 3];\n\
             let wrong: ?[int32] = a[0];\n\
             return wrong.length();\n\
         }\n",
    );
    assert!(
        !ds.is_empty(),
        "an element of `[?int32]` must not check as `?[int32]`: {ds:?}"
    );
}
