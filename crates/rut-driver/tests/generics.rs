//! Generic user types: one concrete type and
//! one set of methods per instantiation.

mod common;
/// One source pkg over the auto core — the chain's graph. Closure and
/// shape refusals come back as one span-0 diagnostic. These tests
/// exercise generic monomorphization, not use discipline — the
/// prelude is used, never ambient.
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

#[test]
fn generic_struct_monomorphizes_per_instantiation() {
    let out = compile(
        "struct Box<T> {\n             value: T;\n         \n\n             function new(v: T) -> Self { return Self { value: v }; }\n             function get(self) -> T { return self.value; }\n         }\n         offer function main() -> int32 {\n             let b: Box<int32> = Box::new(41);\n             return b.get() + 1;\n         }\n",
    );
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let _p = out.program.expect("program");
}

#[test]
fn two_instantiations_are_distinct() {
    let out = compile(
        "struct Pair<T> {\n             a: T;\n             b: T;\n         \n\n             function new(a: T, b: T) -> Self { return Self { a: a, b: b }; }\n             function fst(self) -> T { return self.a; }\n         }\n         offer function main() -> int32 {\n             let x: Pair<int32> = Pair::new(1, 2);\n             let y: Pair<int64> = Pair::new(3, 4);\n             return x.fst();\n         }\n",
    );
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let _p = out.program.expect("program");
}

#[test]
fn recursive_generic_terminates() {
    // Node<T> { next: ?Node<T> } (v1.1: the recursive edge is a nullable,
    // nil = end) — the cache must break the cycle
    let out = compile(
        "struct Node<T> {\n             value: T;\n             next: ?Node<T>;\n         \n\n             function new(v: T) -> Self { return Self { value: v, next: nil }; }\n         }\n         offer function main() -> int32 { let n: Node<int32> = Node::new(1); return n.value; }\n",
    );
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let _p = out.program.expect("program");
}

#[test]
fn explicit_generic_static_path() {
    let out = compile(
        "struct Box<T> {\n             value: T;\n         \n\n             function new(v: T) -> Self { return Self { value: v }; }\n             function get(self) -> T { return self.value; }\n         }\n         offer function main() -> int32 {\n             let b = Box::<int32>::new(7);\n             return b.get();\n         }\n",
    );
    assert!(out.diags.is_empty(), "{:?}", out.diags);
}

#[test]
fn generic_box_over_pointer_array_compiles() {
    // generic-struct coverage: a `Box<T>` over a nullable-array backing —
    // `[nil; cap]` is the only generic zero; stores share `v`, and the
    // fused array-field loads deref. This is a struct, not a sequence:
    // the struct itself is never indexed.
    let out = compile(
        "struct Box<T> {\n             buf: [?T];\n             len: int32;\n         \n\n             function new() -> Self { return Box::with_capacity(0); }\n             function with_capacity(cap: int32) -> Self { return Self { buf: [nil; cap], len: 0 }; }\n             function len(self) -> int32 { return self.len; }\n             function push(self, v: T) -> nil {\n                 if (self.len == self.buf.length()) {\n                     let cap = self.buf.length() * 2;\n                     if (cap == 0) { cap = 4; }\n                     let next: [?T] = [nil; cap];\n                     for (let i = 0; i < self.len; i += 1) { next[i] = self.buf[i]; }\n                     self.buf = next;\n                 }\n                 self.buf[self.len] = v;\n                 self.len += 1;\n             }\n             function pop(self) -> T {\n                 self.len -= 1;\n                 return self.buf[self.len];\n             }\n         }\n         offer function main() -> int32 {\n             let v: Box<int32> = Box::new();\n             v.push(1);\n             v.push(2);\n             return v.len();\n         }\n",
    );
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let _p = out.program.expect("program");
}
