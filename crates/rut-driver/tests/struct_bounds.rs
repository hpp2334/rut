//! Generic struct bounds — `struct Box<K requires Hash, V>`
//!: the recorded bounds gate every instantiation
//! (union- and alias-aware, via the same `admit_bounds` helper the
//! fn/method grammar uses), and the bound is what proves the
//! parameter-value → interface-slot widening inside the struct body. The
//! bound is admission-only — static dispatch on the bare parameter
//! stays deferred; frames compile per-instantiation, so body
//! calls on a parameter-typed value are the substituted concrete type's
//! own calls. Interface bounds admit by the structural member-set
//! match; an interface-typed instantiation satisfies nothing.

mod common;
/// One source pkg over the auto core — the chain's graph. Closure and
/// shape refusals come back as one span-0 diagnostic.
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
fn bound_admits_and_rejects_at_the_struct_instantiation() {
    let shape = "interface Hash { function hash(self) -> uint64; }\nstruct Token implement Hash { v: int32 ;\n public function hash(self) -> uint64 { return 9; } }\nstruct Box<K requires Hash, V> {\n    k: K;\n    v: V;\n\n    public function new(k: K, v: V) -> Self {\n        return Self { k: k, v: v };\n    }\n    public function key(self) -> K { return self.k; }\n    public function val(self) -> V { return self.v; }\n}\n";
    // Token has the member — the instantiation compiles end to end
    let out = compile(&format!(
        "{shape}\
         offer function main() -> int32 {{\n\
         \x20   let b: Box<Token, int32> = Box::new(Token {{ v: 1 }}, 2);\n\
         \x20   return b.val() + b.key().v;\n\
         }}\n"
    ));
    assert!(
        out.diags.is_empty(),
        "Token satisfies `K requires Hash`: {:?}",
        out.diags
    );

    // str has no members — the instantiation diagnoses, naming the member
    let ds = diags_of(&format!(
        "{shape}\
         offer function main() -> int32 {{\n\
         \x20   let b: Box<string, int32> = Box::new(\"k\", 2);\n\
         \x20   return 0;\n\
         }}\n"
    ));
    assert!(
        ds.iter()
            .any(|d| d.contains("`string` does not implement `Hash`")),
        "admission names the missing declaration: {ds:?}"
    );
}

#[test]
fn bound_proves_the_widening_inside_the_struct_body() {
    // `let hk: Hash = self.k;` — the recorded bound admits the K-value →
    // interface-slot widening (Token is a ref-repr struct, the only shape
    // that boxes); the call then dispatches through the slot
    let out = compile(
        "interface Hash { function hash(self) -> uint64; }\n         struct Token implement Hash { v: int32 ;\n\n         \x20   public function new() -> Self { return Self { v: 1 }; }\n         \x20   public function hash(self) -> uint64 { return 9; }\n         }\n                  struct Box<K requires Hash, V> {\n         \x20   k: K;\n         \x20   v: V;\n         \n\n         \x20   public function new(k: K, v: V) -> Self {\n         \x20       return Self { k: k, v: v };\n         \x20   }\n         \x20   public function key_slot(self) -> Hash {\n         \x20       let hk: Hash = self.k;\n         \x20       return hk;\n         \x20   }\n         }\n                  offer function main() -> int32 {\n         \x20   let b: Box<Token, int32> = Box::new(Token::new(), 2);\n         \x20   return b.key_slot().hash() as int32;\n         }\n",
    );
    assert!(
        out.diags.is_empty(),
        "widening inside the body: {:?}",
        out.diags
    );
}

#[test]
fn struct_bound_expands_through_an_alias() {
    // `type Key = Hash;` — the bound member expands before interface-vs-
    // concrete detection, so the alias-spelled bound
    // admits the member-carrying key and rejects the rest
    let shape = "interface Hash { function hash(self) -> uint64; }\ntype Key = Hash;\nstruct Token implement Hash { v: int32 ;\n public function hash(self) -> uint64 { return 9; } }\nstruct Box<K requires Key, V> {\n    k: K;\n    v: V;\n\n    public function new(k: K, v: V) -> Self {\n        return Self { k: k, v: v };\n    }\n}\n";
    let out = compile(&format!(
        "{shape}\
         offer function main() -> int32 {{\n\
         \x20   let b: Box<Token, int32> = Box::new(Token {{ v: 1 }}, 2);\n\
         \x20   return b.v;\n\
         }}\n"
    ));
    assert!(
        out.diags.is_empty(),
        "the alias bound admits Token: {:?}",
        out.diags
    );

    let ds = diags_of(&format!(
        "{shape}\
         offer function main() -> int32 {{\n\
         \x20   let b: Box<boolean, int32> = Box::new(true, 2);\n\
         \x20   return 0;\n\
         }}\n"
    ));
    assert!(
        ds.iter()
            .any(|d| d.contains("`boolean` does not implement")),
        "the alias-expanded bound still gates: {ds:?}"
    );
}

#[test]
fn struct_union_bound_admits_each_member() {
    // a union bound spans members — either instantiates, the rest don't
    let shape = "interface Hash { function hash(self) -> uint64; }\nstruct Token implement Hash { v: int32 ;\n public function hash(self) -> uint64 { return 9; } }\nstruct Box<K requires int32 | Token, V> {\n    k: K;\n    v: V;\n\n    public function new(k: K, v: V) -> Self {\n        return Self { k: k, v: v };\n    }\n}\n";
    let out = compile(&format!(
        "{shape}\
         offer function main() -> int32 {{\n\
         \x20   let a: Box<int32, string> = Box::new(1, \"x\");\n\
         \x20   let b: Box<Token, string> = Box::new(Token {{ v: 2 }}, \"y\");\n\
         \x20   return a.k + b.k.v;\n\
         }}\n"
    ));
    assert!(
        out.diags.is_empty(),
        "both union members satisfy: {:?}",
        out.diags
    );

    let ds = diags_of(&format!(
        "{shape}\
         offer function main() -> int32 {{\n\
         \x20   let b: Box<boolean, string> = Box::new(true, \"x\");\n\
         \x20   return 0;\n\
         }}\n"
    ));
    assert!(
        ds.iter()
            .any(|d| d.contains("does not satisfy `K` requires `int32 | Token`")),
        "the failure names the union: {ds:?}"
    );
}

// NOTE: the full cross-module shape (bounded struct in a lib module, key
// spelled in the consumer) is out of A5 scope — used (imported) types
// take no type arguments in this build (resolve.rs, pre-existing v1
// rule). The bound gates through the same structural member-set match
// either way.
