//! Hover's gate — the envelope's markdown + range, driven through the
//! public `Lsp` over stored docs and mounted world files. Pins: the
//! verbatim signature law (the whole modifier prefix rides), the
//! owner/interface/ambiguity answers, the binding pass's inference
//! (annotated lets, loop variables, chained receivers, shadowing),
//! the primitive blurbs, the file-module edges, and the
//! hover-decorates-the-token range law.

mod common;

use common::*;

#[test]
fn method_hover_shows_signature_doc_and_owner() {
    let mut s = S::boot();
    let src = "// a 2D point\nstruct Point {\npublic x: float64;\npublic y: float64;\n}\n\n// euclidean length\nfunction length(p: Point) -> float64 {\nreturn p.x;\n}\n";
    // the use site `p.x`, not the field decl
    let md = markdown(s.hover_in("file:///t/hov.rut", src, "return p.x", 1, 9));
    assert!(md.contains("```rut"), "code block: {md}");
    assert!(md.contains("x: float64"), "field decl: {md}");
    assert!(md.contains("in `Point`"), "owner: {md}");
}

#[test]
fn a_label_hovers_like_an_access() {
    let mut s = S::boot();
    let src = "struct Point { public x: float64; public y: float64; }\nfunction f() -> float64 { let p = Point { x: 1, y: 2 }; return p.x; }\n";
    let uri = "file:///t/hov.rut";
    let label = markdown(s.hover_in(uri, src, "{ x: 1", 1, 2));
    let access = markdown(s.hover_in(uri, src, "p.x", 1, 2));
    assert_eq!(label, access, "the label hovers like the access");
    assert!(label.contains("x: float64"), "field decl: {label}");
}

#[test]
fn struct_hover_shows_struct_definition() {
    let mut s = S::boot();
    let src = "\
// a circle
struct Circle {
public r: float64;
x: float64;
y: float64;
}
";
    let md = markdown(s.hover_at("file:///t/hov.rut", src, "Circle", 1));
    assert!(md.contains("struct Circle {"), "{md}");
    assert!(md.contains("public r: float64"), "{md}");
    assert!(md.contains("x: float64"), "{md}");
    assert!(md.contains("a circle"), "doc: {md}");
}

#[test]
fn method_via_inference_and_self() {
    let mut s = S::boot();
    let src = "\
struct Circle {
r: float64;
function area(self) -> float64 { return 3.14; }
function grow(self, k: float64) -> nil { self.r = self.r * k; }
}
function use_it() -> float64 {
let c = Circle::new(1.0);
return c.area();
}
";
    // the call `c.area()`, receiver inferred from `let c = Circle::new(..)`
    let md = markdown(s.hover_in("file:///t/hov.rut", src, "c.area", 1, 2));
    assert!(md.contains("function area(self) -> float64"), "{md}");
    assert!(md.contains("in `Circle`"), "{md}");
}

#[test]
fn interface_member_resolves_through_the_interface() {
    // an interface-typed receiver sees exactly the interface's declared
    // signatures — satisfaction is structural (a type qualifies by
    // having the members), so no member-sweep lookup rides this path
    let mut s = S::boot();
    let src = "interface Drawable {\nfunction draw(self) -> nil;\n}\nstruct Circle {\nr: float64;\n\npublic function draw(self) -> nil { }\n}\nfunction render(d: Drawable) -> nil {\nd.draw();\n}\n";
    // the call `d.draw()` — param-typed receiver, resolved through the
    // interface itself
    let md = markdown(s.hover_in("file:///t/hov.rut", src, "d.draw", 1, 2));
    assert!(md.contains("function draw(self) -> nil"), "{md}");
    assert!(md.contains("declared in `Drawable`"), "{md}");
}

#[test]
fn body_method_hover_shows_the_modifier_prefix_verbatim() {
    // the decl span starts at the member's FIRST token, so the verbatim
    // signature IS the whole prefix — `public`, `async` ride the slice
    let mut s = S::boot();
    let src = "struct Ctx {\ninternal: opaque;\n\npublic async function open(cap: int32) -> Self { return Self { internal: cap }; }\npublic function close(self) -> nil { return; }\n}\noffer function main() -> nil {\nlet c = Ctx::open(1);\n}\n";
    let md = markdown(s.hover_at("file:///t/hov.rut", src, "open", 1));
    assert!(
        md.contains("public async function open(cap: int32) -> Self"),
        "{md}"
    );
    let md = markdown(s.hover_at("file:///t/hov.rut", src, "close", 1));
    assert!(md.contains("public function close(self) -> nil"), "{md}");
}

#[test]
fn satisfied_member_resolves_to_the_type_body() {
    // the satisfaction shape: an interface + the type body that
    // carries the members — a CONCRETE receiver resolves to the
    // body method, never to the interface's signature
    let mut s = S::boot();
    let src = "interface Get {\nfunction get(self) -> int32;\n}\nstruct A {\nx: int32;\n\npublic function get(self) -> int32 { return self.x; }\n}\nfunction go(a: A) -> int32 {\nreturn a.get();\n}\n";
    // the call `a.get()` — resolved through the body method
    let md = markdown(s.hover_in("file:///t/hov.rut", src, "a.get", 1, 2));
    assert!(md.contains("function get(self) -> int32"), "{md}");
    assert!(md.contains("in `A`"), "{md}");
}

#[test]
fn free_fn_unique_match() {
    let mut s = S::boot();
    let src = "\
// euclidean length
function length(p: int32) -> float64 { return 1.0; }
function main() -> nil { let x = length(3); }
";
    // the decl ident (`length` also names the fn — hover answers on
    // the declaration itself)
    let md = markdown(s.hover_in("file:///t/hov.rut", src, "function length", 1, 9));
    assert!(md.contains("function length(p: int32) -> float64"), "{md}");
    assert!(md.contains("euclidean length"), "doc: {md}");
}

#[test]
fn item_modifier_prefixes_render_verbatim() {
    // span law v3.1 for items: the decl span starts at the item's
    // FIRST token, so the verbatim signature IS the whole prefix —
    // `pub async fn` and `offer fn` render as written
    let mut s = S::boot();
    let src = "\
export async function tick() -> boolean { return true; }
offer function main() -> nil { let b = tick(); }
";
    let md = markdown(s.hover_at("file:///t/hov.rut", src, "tick", 1));
    assert!(
        md.contains("export async function tick() -> boolean"),
        "{md}"
    );
    let src = "\
offer function run() -> int32 { return 7; }
offer function main() -> nil { let n = run(); }
";
    let md = markdown(s.hover_at("file:///t/hov2.rut", src, "run", 1));
    assert!(md.contains("offer function run() -> int32"), "{md}");
}

#[test]
fn pub_type_prefixes_render_verbatim() {
    // the type render slices the item's head (first token → the name):
    // the spelled `pub` rides it
    let mut s = S::boot();
    let src = "\
export struct Stack<T> {
items: [T];
}
offer function main() -> nil { let s: Stack<int32> = nil; }
";
    let md = markdown(s.hover_at("file:///t/hov.rut", src, "Stack", 1));
    assert!(md.contains("export struct Stack<T> {"), "{md}");
}

#[test]
fn generic_heads_render_verbatim_including_bounds() {
    // the head is the verbatim slice through the body's `{` — the
    // admission bound rides it exactly as written
    let mut s = S::boot();
    let src = "\
export struct Map<K requires Hashable, V> {
items: [(K, V)];
}
offer function main() -> nil { let m: Map<int32, int32> = nil; }
";
    let md = markdown(s.hover_at("file:///t/hov.rut", src, "Map", 1));
    assert!(
        md.contains("export struct Map<K requires Hashable, V> {"),
        "{md}"
    );
}

#[test]
fn surface_prefixes_render_verbatim() {
    // the Decl-mode rows render as written — through the door the
    // consumer's CALL sites carry the verbatim signatures (`fetch`,
    // `echo` are import-gated `pub host` rows — the compile binds them
    // only where the `use` names them, the file-scope law), so the
    // doc's use edges ride. A source struct carries its spelled head.
    // The surface mounts at a path whose stem segment spells the pkg
    // head the use edges name.
    let mut s = S::boot();
    let src = "\
export host async function fetch(u: string) -> bytes;
export host function echo(s: string) -> string;
";
    s.index_file("file:///t/surf/surf.d.rut", src);
    let result = "\
export struct Result<T> {
export function is_ok(self) -> boolean { return true; }
}
";
    s.index_file("file:///t/surf/result.rut", result);
    let call = "\
import { echo, fetch } from \"surf\";
async function go() -> bytes {
let x = echo(\"a\");
return fetch(\"u\");
}
";
    let md = markdown(s.hover_at("file:///t/call.rut", call, "fetch", 1));
    assert!(
        md.contains("export host async function fetch(u: string) -> bytes"),
        "{md}"
    );
    let md = markdown(s.hover_at("file:///t/call.rut", call, "echo", 1));
    assert!(
        md.contains("export host function echo(s: string) -> string"),
        "{md}"
    );
    let md = markdown(s.hover_at("file:///t/surf/result.rut", result, "Result", 1));
    assert!(md.contains("export struct Result<T> {"), "{md}");
}

#[test]
fn the_refused_head_answers_no_hover() {
    // the brace-less positional spelling is refused now — the name sits
    // in an ErrorNode fence, so the hover answers null (never a struct
    // block for a decl that does not exist)
    let mut s = S::boot();
    let src = "struct Foo(Bar);\n";
    let h = s.hover_at("file:///t/newty.d.rut", src, "Foo", 1);
    assert!(no_hover(&h), "the refused decl renders no hover: {h}");
}

#[test]
fn ambiguity_lists_the_file_scope_own_ambiguity() {
    // the candidates path survives scoped: the file scope bound the
    // name to TWO of its own fns — a free fn and a body method
    // (methods are type-scoped, the one-name law never meets them) —
    // and the honest answer lists both, never a silent pick. The
    // world's other same-named decls do NOT join the list: a sibling
    // file's twin is not the file scope's ambiguity.
    let mut s = S::boot();
    s.index_file(
        "file:///t/a.rut",
        "function helper() -> int32 { return 1; }\n",
    );
    let src = "struct Box2 {\n    public n: int32;\n\n    function helper(self) -> int32 { return self.n; }\n}\nfunction helper() -> int32 { return 2; }\noffer function main() -> nil { let h = helper(); }\n";
    let md = markdown(s.hover_at("file:///t/main.rut", src, "helper();", 1));
    assert!(md.contains("multiple definitions"), "{md}");
    assert!(md.contains("main.rut"), "the file's own two decls: {md}");
    assert!(!md.contains("a.rut"), "the foreign twin never joins: {md}");
}

#[test]
fn sibling_duplicates_answer_the_file_own_binding() {
    // the one-name law's Act 2 headline: sibling modules may share a
    // name legally (Act 1) — the flat sweep answered for ALL of them
    // (a candidate list, or a foreign decl). The file scope answers
    // the queried file's OWN binding, at the call site and at the
    // decl site alike.
    let mut s = S::boot();
    s.index_file(
        "file:///t/a.rut",
        "function helper() -> int32 { return 1; }\n",
    );
    s.index_file(
        "file:///t/b.rut",
        "function helper() -> int32 { return 2; }\n",
    );
    let src = "// the local helper\nfunction helper() -> int32 { return 3; }\noffer function main() -> nil { let h = helper(); }\n";
    let uri = "file:///t/main.rut";
    // the call site: the file's own fn — no candidate list
    let md = markdown(s.hover_at(uri, src, "helper();", 1));
    assert!(md.contains("function helper() -> int32"), "{md}");
    assert!(
        md.contains("the local helper"),
        "the file's own doc line: {md}"
    );
    assert!(md.contains("main.rut"), "the file's own provenance: {md}");
    assert!(!md.contains("multiple definitions"), "no candidates: {md}");
    assert!(
        !md.contains("a.rut") && !md.contains("b.rut"),
        "no foreign twin: {md}"
    );
    // the decl site answers itself
    let md = markdown(s.hover_in(uri, src, "function helper", 1, 9));
    assert!(md.contains("the local helper"), "{md}");
}

#[test]
fn an_unbound_sibling_name_hovers_nothing() {
    // the honest unbound answer: the file never binds the name (no
    // decl, no use edge) — the siblings' decls are not the file's
    // scope, so the hover is EMPTY, never a foreign decl nor a
    // candidate list (the old flat sweep listed both twins). The
    // binding layer answers doc bindings only; an unbound bare name
    // has no local-binding fallback to give.
    let mut s = S::boot();
    s.index_file(
        "file:///t/a.rut",
        "function helper() -> int32 { return 1; }\n",
    );
    s.index_file(
        "file:///t/b.rut",
        "function helper() -> int32 { return 2; }\n",
    );
    let src = "offer function main() -> nil { let h = helper(); }\n";
    let h = s.hover_at("file:///t/main.rut", src, "helper", 1);
    assert!(no_hover(&h), "an unbound sibling name answers nothing: {h}");
}

#[test]
fn a_use_bound_name_hovers_through_the_import() {
    // the file's use edges bind: the leaf (fn, type, and module const)
    // — each hover answers the EXPORTING file's decl
    let mut s = S::boot();
    s.index_file(
        "file:///t/gadgets.rut",
        "export function tag() -> int32 { return 1; }\nexport struct Cog {\n    public n: int32;\n}\nexport const LIMIT: int32 = 9;\n",
    );
    let uri = "file:///t/main.rut";
    let src = "import { tag, Cog, LIMIT } from \"gadgets\";\noffer function main() -> nil {\n    let n = tag();\n    let c: Cog = nil;\n    let m = LIMIT;\n}\n";
    let md = markdown(s.hover_in(uri, src, "= tag();", 1, 2));
    assert!(md.contains("export function tag() -> int32"), "{md}");
    assert!(
        md.contains("gadgets.rut"),
        "the exporter's provenance: {md}"
    );
    let md = markdown(s.hover_in(uri, src, "let c: Cog", 1, 7));
    assert!(md.contains("struct Cog"), "{md}");
    let md = markdown(s.hover_in(uri, src, "let m = LIMIT", 1, 8));
    assert!(
        md.contains("export const LIMIT"),
        "the use-bound module const: {md}"
    );
}

#[test]
fn host_fn_surface_favors_own_methods() {
    // std-style surface index ahead of the doc — the call site rides
    // its use edge (the file-scope law: a bare `pub host fn` the
    // compile refuses hovers nothing)
    let mut s = S::boot();
    s.index_file(
        "myhost",
        "export host function concat_host(s: [string]) -> int32;\n",
    );
    let src = "import { concat_host } from \"myhost\";\nfunction main() -> int32 { return concat_host([]); }\n";
    let h = s.hover_at("file:///t/hov.rut", src, "concat_host", 1);
    let md = markdown(h);
    assert!(md.contains("function concat_host"), "{md}");
    assert!(md.contains("myhost"), "{md}");
}

#[test]
fn str_join_hovers_as_a_primitive_type_method() {
    // `string::join` is the primitive's type-method — a member of the
    // `string` surface, not a gated free fn
    let mut s = S::boot();
    let src = "offer function main() -> nil {\n    let s = string::join([\"a\", \"b\"]);\n}\n";
    let md = markdown(s.hover_in("file:///t/hov.rut", src, "string::join", 1, 8));
    assert!(
        md.contains("function join(parts: [string]) -> string"),
        "{md}"
    );
    assert!(md.contains("builtin"), "the member's provenance: {md}");
}

#[test]
fn nullable_alias_hover_renders_the_target() {
    // a nullable alias used to hover as `type Maybe = ;` — the target
    // silently vanished
    let mut s = S::boot();
    let src = "\
// maybe an int32
type Maybe = ?int32;
function f(m: Maybe) -> nil { }
";
    let md = markdown(s.hover_at("file:///t/hov.rut", src, "Maybe", 1));
    assert!(md.contains("type Maybe = ?int32;"), "{md}");
}

#[test]
fn nullable_let_binding_resolves_members() {
    let mut s = S::boot();
    let src = "\
struct Circle {
r: float64;
// the area
function area(self) -> float64 { return 3.14; }
}
function go() -> float64 {
let c: ?Circle = Circle::new(1.0);
return c.area();
}
";
    let md = markdown(s.hover_in("file:///t/hov.rut", src, "c.area", 1, 2));
    assert!(md.contains("function area(self) -> float64"), "{md}");
    assert!(md.contains("in `Circle`"), "{md}");
}

#[test]
fn miss_is_none() {
    let mut s = S::boot();
    let src = "function main() -> nil { let z = unknown_thing; }\n";
    let h = s.hover_at("file:///t/hov.rut", src, "unknown_thing", 1);
    assert!(no_hover(&h), "{h}");
}

#[test]
fn body_method_hover() {
    // methods live in the type body — the call resolves through the
    // parent type decl (the owner string IS the type's name)
    let mut s = S::boot();
    let src = "struct Counter {\npublic n: int32;\n\n// add one\nfunction bump(self) -> int32 { self.n += 1; return self.n; }\n}\nfunction use_it(c: Counter) -> int32 {\nreturn c.bump();\n}\n";
    let md = markdown(s.hover_in("file:///t/hov.rut", src, "c.bump", 1, 2));
    assert!(md.contains("function bump(self) -> int32"), "{md}");
    assert!(md.contains("in `Counter`"), "{md}");
    assert!(md.contains("add one"), "doc: {md}");
}

#[test]
fn foreign_interface_member_requires_use() {
    // the use-both gate: the interface lives in another module, so its
    // members resolve only once the document `use`s it
    let mut s = S::boot();
    s.index_file(
        "file:///t/greets.rut",
        "interface Greeter {\nfunction greet(self) -> nil;\n}\n",
    );

    let gated = "function go(g: Greeter) -> nil { g.greet(); }\n";
    let h = s.hover_in("file:///t/main.rut", gated, "g.greet", 1, 2);
    assert!(
        no_hover(&h),
        "unused foreign interface must not resolve: {h}"
    );

    let used =
        "import { Greeter } from \"greets\";\nfunction go(g: Greeter) -> nil { g.greet(); }\n";
    let md = markdown(s.hover_in("file:///t/main.rut", used, "g.greet", 1, 2));
    assert!(md.contains("function greet(self) -> nil"), "{md}");
    assert!(md.contains("declared in `Greeter`"), "{md}");
}

// ---- the binding pass + decl layer + M7 ----

#[test]
fn identifier_hover_shows_the_declared_annotation() {
    // display-side inference — an annotated let renders its annotation
    // as written (`?Circle` survives)
    let mut s = S::boot();
    let src = "\
struct Circle {
r: float64;
}
function go() -> float64 {
let c: ?Circle = nil;
return 3.14;
}
";
    let md = markdown(s.hover_in("file:///t/hov.rut", src, "let c: ?Circle", 1, 4));
    assert!(md.contains("let c: ?Circle"), "{md}");
    assert!(md.contains("let binding"), "{md}");
    assert!(!md.contains("inferred"), "declared, not inferred: {md}");
}

#[test]
fn identifier_hover_shows_the_inferred_type() {
    let mut s = S::boot();
    let src = "\
struct Circle {
r: float64;
}
function go() -> float64 {
let c = Circle::new(1.0);
return c.r;
}
";
    // the use of `c` in `c.r` — inferred from the `Circle::new` init
    let md = markdown(s.hover_in("file:///t/hov.rut", src, "c.r", 1, 0));
    assert!(md.contains("let c: Circle"), "{md}");
    assert!(md.contains("type inferred"), "{md}");
}

#[test]
fn param_hover_shows_the_declared_type() {
    let mut s = S::boot();
    let src =
        "struct Point {\npublic x: float64;\n}\nfunction length(p: Point) -> float64 {\nreturn p.x;\n}\n";
    // the param's USE inside the body
    let md = markdown(s.hover_in("file:///t/hov.rut", src, "p.x", 1, 0));
    assert!(md.contains("p: Point"), "{md}");
    assert!(md.contains("parameter"), "{md}");
}

#[test]
fn field_decl_hover_names_the_owner() {
    // hovering `item` inside the struct was NULL — member lookup needs
    // a dot; the decl layer's exact span answers
    let mut s = S::boot();
    let src = "struct Circle {\nr: float64;\n}\nstruct Slot {\npublic item: ?Circle;\n}\n";
    let md = markdown(s.hover_at("file:///t/hov.rut", src, "item", 1));
    assert!(md.contains("item: ?Circle"), "{md}");
    assert!(md.contains("in `Slot`"), "{md}");
}

#[test]
fn enum_member_decl_hover_shows_the_enum() {
    let mut s = S::boot();
    let src = "enum Color { Red, Green }\nfunction f(c: Color) -> nil { }\n";
    let md = markdown(s.hover_at("file:///t/hov.rut", src, "Red", 1));
    assert!(md.contains("enum Color { Red, Green }"), "{md}");
}

#[test]
fn module_const_decl_and_use_hover() {
    let mut s = S::boot();
    let src = "\
const MAX: int32 = 100;
function f() -> int32 {
return MAX;
}
";
    // the decl site — the verbatim slice carries the annotation
    let md = markdown(s.hover_at("file:///t/hov.rut", src, "MAX", 1));
    assert!(md.contains("const MAX: int32 = 100"), "{md}");
    assert!(md.contains("module const"), "{md}");
    // the use site — the unique module-const match
    let md = markdown(s.hover_at("file:///t/hov.rut", src, "MAX", 2));
    assert!(md.contains("const MAX: int32 = 100"), "{md}");
}

#[test]
fn module_const_initializer_infers() {
    // a module const with no annotation still answers (its head feeds
    // receiver inference)
    let mut s = S::boot();
    let src = "const W = 3.5;\nfunction f() -> float64 { return W; }\n";
    let md = markdown(s.hover_at("file:///t/hov.rut", src, "W", 1));
    assert!(md.contains("const W = 3.5;"), "{md}");
    assert!(md.contains("`float64`"), "{md}");
}

#[test]
fn negated_float_module_const_infers_f64() {
    let mut s = S::boot();
    let src = "const N = -2.5;\nfunction f() -> float64 { return N; }\n";
    let md = markdown(s.hover_at("file:///t/hov.rut", src, "N", 1));
    assert!(md.contains("const N = -2.5;"), "{md}");
    assert!(
        md.contains("`float64`"),
        "a negated float const is float64: {md}"
    );
}

#[test]
fn field_read_receiver_resolves_members() {
    let mut s = S::boot();
    let src = "struct Circle {\nr: float64;\n}\nstruct Wrap {\npublic c: Circle;\n}\nfunction area(wrap: Wrap) -> float64 {\nlet inner = wrap.c;\nreturn inner.r;\n}\n";
    let md = markdown(s.hover_in("file:///t/hov.rut", src, "let inner", 1, 4));
    assert!(md.contains("let inner: Circle"), "{md}");
    let md = markdown(s.hover_in("file:///t/hov.rut", src, "inner.r", 1, 6));
    assert!(md.contains("r: float64"), "{md}");
    assert!(md.contains("in `Circle`"), "{md}");
}

#[test]
fn chained_call_receiver_resolves_members() {
    // `c.grown(2.0).r` — the chain shape in the doc; the field itself
    // answers with its owner (the member the chain resolves to)
    let mut s = S::boot();
    let src = "struct Circle {\nr: float64;\n\nfunction grown(self, k: float64) -> Circle { return self; }\n}\nfunction go(c: Circle) -> float64 {\nreturn c.grown(2.0).r;\n}\n";
    let md = markdown(s.hover_in("file:///t/hov.rut", src, "r: float64", 1, 0));
    assert!(md.contains("r: float64"), "{md}");
    assert!(md.contains("in `Circle`"), "{md}");
}

#[test]
fn fn_result_receiver_resolves_members() {
    // a free fn's declared ret feeds the same chain
    let mut s = S::boot();
    let src = "\
struct Circle {
r: float64;
}
function mk() -> Circle { return Circle::new(1.0); }
function go() -> float64 {
let d = mk();
return d.r;
}
";
    let md = markdown(s.hover_in("file:///t/hov.rut", src, "let d", 1, 4));
    assert!(md.contains("let d: Circle"), "{md}");
    let md = markdown(s.hover_in("file:///t/hov.rut", src, "d.r", 1, 2));
    assert!(md.contains("in `Circle`"), "{md}");
}

#[test]
fn self_ret_chain_types_the_binding() {
    // the `-> Self` rung types the binding through the chain — the
    // builder shape (`Thing::mk(1).m()` answers `Thing`, not the empty
    // display the un-resolved `Self` used to render); construction is
    // the struct method (no call form exists)
    let mut s = S::boot();
    let src = "struct Thing {\n v: int32;\n public function mk(v: int32) -> Self { return Self { v: v }; }\n function m(self) -> Self { return self; }\n}\nfunction go() -> nil {\nlet r = Thing::mk(1).m();\n}\n";
    let md = markdown(s.hover_in("file:///t/hov.rut", src, "let r", 1, 4));
    assert!(md.contains("let r: Thing"), "{md}");
}

#[test]
fn a_member_value_infers_its_unbound_fn_type() {
    // the member-value law's display half: `T::m` is a value whose
    // type is the member's signature with the receiver first
    let mut s = S::boot();
    let src = "struct Bar {\n    n: int32;\n\n    public function mk(n: int32) -> Self { return Self { n: n }; }\n    public function g(self, x: string) -> int32 { return self.n; }\n}\nfunction go(b: Bar) -> int32 {\n    let y = Bar::g;\n    let z = Bar::mk;\n    let v = y(b, \"ab\");\n    let w = Bar::g(b, \"ab\");\n    return v + w;\n}\n";
    let uri = "file:///t/hov.rut";
    let md = markdown(s.hover_in(uri, src, "let y", 1, 4));
    assert!(md.contains("let y: function(Bar, string) -> int32"), "{md}");
    // a struct method's value takes no receiver
    let md = markdown(s.hover_in(uri, src, "let z", 1, 4));
    assert!(md.contains("let z: function(int32) -> Bar"), "{md}");
    // a local of fn type prices its call's ret
    let md = markdown(s.hover_in(uri, src, "let v", 1, 4));
    assert!(md.contains("let v: int32"), "{md}");
    // the unbound call prices through the member lane
    let md = markdown(s.hover_in(uri, src, "let w", 1, 4));
    assert!(md.contains("let w: int32"), "{md}");
}

#[test]
fn a_generic_member_value_is_a_miss() {
    // never wrong text: an unsolved binder is silence (a bare generic
    // member is refused at the value position; the spelling that fixes
    // it is the compiler's own diagnosis)
    let mut s = S::boot();
    let src = "struct Bar {\n    n: int32;\n\n    public function put<T>(self, v: T) -> int32 { return self.n; }\n}\nfunction go(b: Bar) -> nil {\n    let y = Bar::put;\n}\n";
    let md = markdown(s.hover_in("file:///t/hov.rut", src, "let y", 1, 4));
    assert!(
        !md.contains("function(Bar, T)"),
        "never the unsolved binder: {md}"
    );
    assert!(!md.contains("let y:"), "a miss states no type: {md}");
}

#[test]
fn a_member_values_self_params_bind_to_the_owner() {
    // an body member's `Self` names its owner — the compiler resolves
    // it, so the inferred fn value must render the owner, never the
    // residual word (nested under `?` / `[]` too)
    let mut s = S::boot();
    let src = "struct Bar {\n    n: int32;\n\n    public function add(self, o: Self) -> int32 { return self.n + o.n; }\n    public function maybe(self, o: ?Self) -> int32 { return self.n; }\n    public function many(self, xs: [Self]) -> int32 { return self.n; }\n    public function wrap(self, o: Self) -> ?Self { return nil; }\n}\nfunction go(b: Bar) -> nil {\n    let f = Bar::add;\n    let g = Bar::maybe;\n    let h = Bar::many;\n    let w = Bar::wrap(b, b);\n}\n";
    let uri = "file:///t/hov.rut";
    let md = markdown(s.hover_in(uri, src, "let f", 1, 4));
    assert!(md.contains("let f: function(Bar, Bar) -> int32"), "{md}");
    let md = markdown(s.hover_in(uri, src, "let g", 1, 4));
    assert!(md.contains("let g: function(Bar, ?Bar) -> int32"), "{md}");
    let md = markdown(s.hover_in(uri, src, "let h", 1, 4));
    assert!(md.contains("let h: function(Bar, [Bar]) -> int32"), "{md}");
    assert!(!md.contains("Self"), "no residual `Self`: {md}");
    // the unbound call's ret resolves `Self` too (the receiver is not
    // part of the ret's spelling)
    let md = markdown(s.hover_in(uri, src, "let w", 1, 4));
    assert!(md.contains("let w: ?Bar"), "{md}");
}

#[test]
fn an_async_member_has_a_value_and_unbound_call() {
    // an async member is an ordinary function value; its unbound call
    // prices `Future<R>`, as the receiver call does
    let mut s = S::boot();
    let src = "struct Bar {\n    n: int32;\n\n    public async function h(self, x: string) -> int32 { return self.n; }\n}\nfunction go(b: Bar) -> nil {\n    let f = Bar::h;\n    let g = Bar::h(b, \"x\");\n    let k = b.h(\"x\");\n}\n";
    let uri = "file:///t/hov.rut";
    let md = markdown(s.hover_in(uri, src, "let f", 1, 4));
    assert!(
        md.contains("let f: function(Bar, string) -> Future<int32>"),
        "the member's fn type: {md}"
    );
    let md = markdown(s.hover_in(uri, src, "let g", 1, 4));
    assert!(md.contains("let g: Future<int32>"), "{md}");
    let md = markdown(s.hover_in(uri, src, "let k", 1, 4));
    assert!(md.contains("let k: Future<int32>"), "{md}");
}

#[test]
fn a_generic_owners_unbound_member_call_is_a_miss() {
    // the unbound call lane has no struct substitution — a residual
    // binder is silence, never `T` or a half-substituted `Box<int32>`
    let mut s = S::boot();
    let src = "struct Box<T> {\n    v: T;\n\n    public function get(self) -> T { return self.v; }\n    public function put(self, v: T) -> Box<T> { return self; }\n}\nfunction go(b: Box<int32>) -> nil {\n    let c = Box::<int32>::get(b);\n    let e = Box::<int32>::put(b, 2);\n}\n";
    let uri = "file:///t/hov.rut";
    let md = markdown(s.hover_in(uri, src, "let c", 1, 4));
    assert!(!md.contains("let c:"), "a generic owner is a miss: {md}");
    assert!(!md.contains("T"), "never the unresolved binder: {md}");
    let md = markdown(s.hover_in(uri, src, "let e", 1, 4));
    assert!(!md.contains("let e:"), "a generic owner is a miss: {md}");
    assert!(!md.contains("Box<int32>"), "never a wrong spelling: {md}");
}

#[test]
fn a_written_fn_annotation_renders_and_its_member_head_misses() {
    // the WRITTEN fn type renders its parts (`ty_src` no longer spells
    // empty), and its head names no type decl — member lookup stays a
    // miss
    let mut s = S::boot();
    let src = "struct Bar {\n    n: int32;\n\n    public function g(self, x: string) -> int32 { return self.n; }\n}\nfunction go(b: Bar) -> nil {\n    let f: function(Bar, string) -> int32 = Bar::g;\n    let x = f.g;\n}\n";
    let uri = "file:///t/hov.rut";
    let md = markdown(s.hover_in(uri, src, "let f", 1, 4));
    assert!(md.contains("let f: function(Bar, string) -> int32"), "{md}");
    assert!(!md.contains("inferred"), "declared, not inferred: {md}");
    // the fn shape's head (`fn`) names no type decl: the field/member
    // walk misses, so the read types nothing
    let md = markdown(s.hover_in(uri, src, "let x", 1, 4));
    assert!(!md.contains("let x:"), "a fn value has no members: {md}");
}

#[test]
fn for_of_var_resolves_members() {
    // the for-of binding is a receiver today's naive inference misses;
    // `[Point]` → `Point` (the elem rule)
    let mut s = S::boot();
    let src = "struct Point {\npublic x: float64;\npublic y: float64;\n}\nfunction sum(points: [Point]) -> float64 {\nlet total = 0.0;\nfor (let p of points) {\ntotal += p.x;\n}\nreturn total;\n}\n";
    let md = markdown(s.hover_in("file:///t/hov.rut", src, "let p of", 1, 4));
    assert!(md.contains("p: Point"), "{md}");
    assert!(md.contains("loop variable"), "{md}");
    let md = markdown(s.hover_in("file:///t/hov.rut", src, "p.x", 1, 2));
    assert!(md.contains("x: float64"), "{md}");
}

#[test]
fn for_c_counter_binding_resolves() {
    // the default: an unsuffixed `0` is `int32`
    let mut s = S::boot();
    let src = "\
function f(n: int32) -> int32 {
let acc = 0;
for (let i = 0; i < n; i += 1) {
acc += i;
}
return acc;
}
";
    let md = markdown(s.hover_in("file:///t/hov.rut", src, "i < n", 1, 0));
    assert!(md.contains("i: int32"), "{md}");
    // the counter is visible in the update too
    let md = markdown(s.hover_in("file:///t/hov.rut", src, "i += 1", 1, 0));
    assert!(md.contains("i: int32"), "{md}");
}

#[test]
fn loop_header_const_renders_in_the_hover() {
    // the header's `const` rides the binding record — the hover shows
    // the binding as it binds; a plain loop var stays unadorned
    let mut s = S::boot();
    let src = "struct Task {\npublic done: boolean;\n}\nfunction flip(tasks: [Task]) -> nil {\nfor (const t of tasks) {\nt.done = true;\n}\nfor (let u of tasks) {\nu.done = u.done;\n}\n}\n";
    let md = markdown(s.hover_in("file:///t/hov.rut", src, "t.done = true", 1, 0));
    assert!(md.contains("const t: Task"), "{md}");
    assert!(md.contains("loop variable"), "{md}");
    let md = markdown(s.hover_in("file:///t/hov.rut", src, "u.done = u.done", 1, 0));
    assert!(md.contains("u: Task"), "{md}");
    assert!(!md.contains("const"), "no `const` without the flag: {md}");
    // the let binding renders its head keyword too
    let src = "\
function f() -> int32 {
const base = 10;
let acc = 0;
for (let i = 0; i < base; i += 1) {
acc += i;
}
return acc;
}
";
    let md = markdown(s.hover_in("file:///t/hov2.rut", src, "i < base", 1, 4));
    assert!(md.contains("const base: int32"), "{md}");
    let md = markdown(s.hover_in("file:///t/hov2.rut", src, "acc += i", 1, 0));
    assert!(md.contains("let acc: int32"), "{md}");
    let md = markdown(s.hover_in("file:///t/hov2.rut", src, "i += 1", 1, 0));
    assert!(md.contains("i: int32"), "{md}");
    assert!(!md.contains("const i"), "for-c carries no const: {md}");
}

#[test]
fn shadowing_resolves_to_the_nearest_latest() {
    // an inner re-binding wins inside its scope; the outer binding
    // resumes after the block ends
    let mut s = S::boot();
    let src = "struct Circle {\nr: float64;\n}\nstruct Dot {\npublic x: float64;\n}\nfunction go(c: Circle) -> float64 {\nlet x = c;\nif true {\nlet x = Dot { x: 1.0 };\nreturn x.x;\n}\nreturn 0.0;\n}\n";
    // inside the if: the Dot binding (declared later, scope contains)
    let md = markdown(s.hover_in("file:///t/hov.rut", src, "return x.x", 1, 7));
    assert!(md.contains("let x: Dot"), "{md}");
    // the literal's label names the FIELD (the label lane) — never
    // the shadowing binding the old bare-name arm picked
    let md = markdown(s.hover_in("file:///t/hov.rut", src, "x: 1.0", 1, 0));
    assert!(md.contains("x: float64"), "the field decl: {md}");
    assert!(md.contains("in `Dot`"), "the owner: {md}");
}

#[test]
fn scope_exit_restores_the_outer_binding() {
    let mut s = S::boot();
    let src = "struct Circle {\nr: float64;\n}\nstruct Dot {\npublic x: float64;\n}\nfunction go(c: Circle) -> float64 {\nlet x = c;\nif true {\nlet x = Dot { x: 1.0 };\n}\nreturn x.r;\n}\n";
    // after the if block: the inner Dot binding's scope ended — the
    // `x` in `return x.r` is the outer Circle binding again
    let md = markdown(s.hover_in("file:///t/hov.rut", src, "return x.r", 1, 7));
    assert!(md.contains("let x: Circle"), "{md}");
    let md = markdown(s.hover_in("file:///t/hov.rut", src, "x.r", 1, 2));
    assert!(md.contains("r: float64"), "{md}");
}

#[test]
fn hover_at_the_end_of_buffer_still_resolves_the_receiver() {
    // the end-of-buffer scope fix's blast-radius guard: the doc ends
    // at the incomplete statement, the cursor sits ON the block span's
    // hi — the fn body's scope extends through the source end
    let mut s = S::boot();
    let src = "struct List {\n    items: int32;\n\n    function count(self) -> int32 { return 0; }\n}\nfunction go() -> nil {\n    let list = List::new();\n    return list.count;";
    let md = markdown(s.hover_in("file:///t/hov.rut", src, "return list.count", 1, 8));
    assert!(md.contains("let list: List"), "{md}");
    // the member after the dot rides the same resolution
    let md = markdown(s.hover_in("file:///t/hov.rut", src, "return list.count", 1, 12));
    assert!(md.contains("function count(self) -> int32"), "{md}");
}

#[test]
fn binding_decl_span_is_byte_exact() {
    // the span-first law: hovering a use decorates exactly the use
    // token — the envelope's range is the hovered ident's extent
    let mut s = S::boot();
    let src = "function go() -> nil {\n    let total = 1;\n    let u = total;\n}\n";
    let h = s.hover_in("file:///t/hov.rut", src, "let u = total", 1, 8);
    let want = byte_of(src, "total", 2);
    assert_eq!(
        span_of(src, &h),
        (want as usize, want as usize + 5),
        "the hover decorates the use token: {h}"
    );
}

#[test]
fn primitive_type_token_hover() {
    // M7, post re-spell: `int32` in type position renders the rich DECL
    // — the width declares a body now, and a surface decl wins over
    // the static blurb (the same precedence `string` pins below). The
    // body-less primitives (`boolean`) keep the blurb — pinned by
    // primitive_bool_and_float_hover; the floats declare the math
    // surface now, so they ride the rich decl too.
    let mut s = S::boot();
    let src = "function f(x: int32) -> int32 { return x; }\n";
    let md = markdown(s.hover_at("file:///t/hov.rut", src, "int32", 1));
    assert!(md.contains("int32"), "{md}");
    assert!(
        md.contains("primitive int32 {"),
        "the declaring body wins over the static blurb: {md}"
    );
    assert!(
        md.contains("function wrapping_add(self, y: int32) -> int32"),
        "the members render: {md}"
    );
    let md = markdown(s.hover_at("file:///t/hov.rut", src, "int32", 2));
    assert!(
        md.contains("primitive int32 {"),
        "the declaring body wins over the static blurb: {md}"
    );
}

#[test]
fn primitive_bool_and_float_hover() {
    let mut s = S::boot();
    let src = "function f(b: boolean, w: float64) -> float64 { return w; }\n";
    let md = markdown(s.hover_at("file:///t/hov.rut", src, "boolean", 1));
    assert!(md.contains("boolean"), "{md}");
    assert!(md.contains("true` / `false"), "{md}");
    // the floats declare the math surface now — the rich DECL wins
    // (the same precedence int32 pins above); the members render
    let md = markdown(s.hover_at("file:///t/hov.rut", src, "float64", 1));
    assert!(md.contains("primitive float64 {"), "{md}");
    assert!(md.contains("function sqrt(self) -> float64"), "{md}");
    assert!(md.contains("function signum(self) -> float64"), "{md}");
    // the unsigned widths render their full declared labels too
    let src = "function f(u: uint8) -> uint8 { return u; }\n";
    let md = markdown(s.hover_at("file:///t/hov.rut", src, "uint8", 1));
    assert!(md.contains("primitive uint8 {"), "{md}");
    assert!(
        md.contains("function wrapping_add(self, y: uint8) -> uint8"),
        "the members render: {md}"
    );
}

#[test]
fn surface_primitives_keep_their_rich_hover() {
    // `string`/`bytes`/`opaque` have surface decls — those must win over
    // the static blurb (the `primitive string {` law)
    let mut s = S::boot();
    // the embedded core's `primitive string` body supplies the rich head
    let src = "function f(s: string) -> string { return s; }\n";
    let md = markdown(s.hover_at("file:///t/hov.rut", src, "string", 1));
    assert!(md.contains("primitive string {"), "{md}");
}

#[test]
fn lambda_params_scope_to_the_lambda() {
    let mut s = S::boot();
    let src = "\
struct Circle {
r: float64;
}
function go(cs: [Circle]) -> float64 {
let f = function(c: Circle) -> float64 { return c.r; };
return 0.0;
}
";
    let md = markdown(s.hover_in("file:///t/hov.rut", src, "return c.r", 1, 7));
    assert!(md.contains("c: Circle"), "{md}");
    let md = markdown(s.hover_in("file:///t/hov.rut", src, "return c.r", 1, 9));
    assert!(md.contains("r: float64"), "{md}");
}

#[test]
fn self_receiver_field_read_infers() {
    // `self.r` inside a type body — the receiver chain rides the
    // enclosing type
    let mut s = S::boot();
    let src = "struct Circle {\nr: float64;\n\nfunction grown(self, k: float64) -> Circle { return self; }\nfunction twice(self) -> float64 {\nlet rr = self.r;\nreturn rr;\n}\n}\n";
    let md = markdown(s.hover_in("file:///t/hov.rut", src, "let rr", 1, 4));
    assert!(md.contains("let rr: float64"), "{md}");
}

// ---- file modules: the namespace edges ----

/// the gadget dep tree, stamped through the scan lane the way the
/// faces' mount lays it down
fn mount_gadgets(s: &mut S) {
    s.index_file_at(
        "file:///ws/gadgets/index.rut",
        "export * as layout from \"./layout\";\nexport { Column } from \"./layout\";\nexport function tag() -> int32 { return 1; }\n",
        Some("gadgets"),
        "index.rut",
    );
    s.index_file_at(
        "file:///ws/gadgets/layout/index.rut",
        "export * as grid from \"./grid\";\nexport struct Column {\n    public w: int32;\n}\n",
        Some("gadgets"),
        "layout/index.rut",
    );
    s.index_file_at(
        "file:///ws/gadgets/layout/grid/index.rut",
        "export struct Cell {\n    public x: int32;\n}\n",
        Some("gadgets"),
        "layout/grid/index.rut",
    );
    s.index_file_at(
        "file:///ws/gadgets/secret/index.rut",
        "export function open() -> int32 { return 1; }\n",
        Some("gadgets"),
        "secret/index.rut",
    );
}

#[test]
fn qualified_type_positions_render_with_colon2() {
    // `ty_src` joins a type path's segments with `::` — the
    // name-resolution law's spelling (a dotted join would read value
    // access into the annotation)
    let mut s = S::boot();
    let src = "\nimport * as layout from \"@/layout\";\noffer function main() -> nil {\n    let p: layout::Point = nil;\n}\n";
    let md = markdown(s.hover_in("file:///t/hov.rut", src, "let p:", 1, 4));
    assert!(md.contains("let p: layout::Point"), "{md}");
}

both_uri_shapes! {
#[test]
fn mod_decl_hover_shows_kind_mount_and_children() {
    // `pub mod layout;` in the doc — kind, the mounted file, the
    // child count read off the mounted index in the chain
    let mut s = S::boot();
    mount_gadgets(&mut s);
    let doc = "export * as layout from \"./layout\";\noffer function main() -> nil { }\n";
    let uri = "file:///ws/gadgets/main.rut";
    // stamp the uri (the index lane's push) so the own-package edges key
    s.index_file_at(uri, doc, Some("gadgets"), "index.rut");
    let md = markdown(s.hover_at(uri, doc, "layout", 1));
    assert!(md.contains("namespace layout"), "{md}");
    assert!(md.contains("layout/index.rut"), "{md}");
    // the private child row answers its own namespace hover
    let md = markdown(s.hover_at(uri, "export * as secret from \"./secret\";\noffer function main() -> nil { }\n", "secret", 1));
    assert!(md.contains("namespace secret"), "{md}");
    assert!(md.contains("secret/index.rut"), "{md}");
}
}

#[test]
fn use_segment_hover_resolves_through_the_dep_tree() {
    // the dep namespace: its alias, its specifier, its public surface
    let mut s = S::boot();
    mount_gadgets(&mut s);
    let doc = "import * as gadgets from \"gadgets\";\noffer function main() -> nil {\n    let c = gadgets::layout::Column { w: 1 };\n}\n";
    let md = markdown(s.hover_in("file:///t/hov.rut", doc, "Column {", 1, 0));
    assert!(md.contains("export struct Column"), "{md}");
    let md = markdown(s.hover_in("file:///t/hov.rut", doc, "\"gadgets\"", 1, 1));
    assert!(
        md.contains("file module") && md.contains("index.rut"),
        "{md}"
    );
    let md = markdown(s.hover_in("file:///t/hov.rut", doc, "layout::Column", 1, 9));
    assert!(md.contains("export struct Column"), "{md}");
    assert!(md.contains("layout/index.rut"), "{md}");
    // a private namespace row is no namespace child: silent
    let doc3 = "import * as gadgets from \"gadgets\";\noffer function main() -> nil {\n    gadgets::secret::open();\n}\n";
    let h = s.hover_in("file:///t/hov2.rut", doc3, "secret", 1, 2);
    assert!(
        no_hover(&h),
        "a non-exported namespace resolves to no hover: {h}"
    );
}

#[test]
fn use_leaf_through_mods_hovers() {
    // the leaf name still hovers its type through the use graph
    let mut s = S::boot();
    mount_gadgets(&mut s);
    let doc = "import { Column } from \"gadgets\";\noffer function main() -> nil {\n    let c: Column<int32> = Column { w: 1 };\n}\n";
    let md = markdown(s.hover_at("file:///t/hov.rut", doc, "Column", 2));
    assert!(md.contains("struct Column"), "{md}");
}

#[test]
fn host_fn_surface_signature_cuts_at_its_own_semicolon() {
    // a bodiless fn's parser span runs to the NEXT decl's end — the
    // verbatim slice must cut at the item's OWN `;`, or `pub host fn
    // abs(x: float64) -> float64;` rendered `...float64;pub` in the detail
    let mut s = S::boot();
    let src =
        "export host function abs(x: float64) -> float64;\nexport host function ceil(x: float64) -> float64;\n";
    s.index_file("file:///t/surf/surf.d.rut", src);
    let call =
        "import { abs, ceil } from \"surf\";\nfunction go(x: float64) -> float64 {\n    let a = abs(x);\n    let b = ceil(a);\n    return b;\n}\n";
    let md = markdown(s.hover_at("file:///t/call.rut", call, "abs", 1));
    assert!(
        md.contains("export host function abs(x: float64) -> float64"),
        "no `;pub` artifact: {md}"
    );
    assert!(!md.contains(";pub"), "the next-decl artifact leaked: {md}");
    let md = markdown(s.hover_at("file:///t/call.rut", call, "ceil", 1));
    assert!(
        md.contains("export host function ceil(x: float64) -> float64"),
        "each row cuts at its own `;`: {md}"
    );
}

both_uri_shapes! {
#[test]
fn dep_fn_hover_via_the_gadgets_fixture_has_no_next_decl_artifact() {
    // a dep rides the PUBLIC index lane — fixture source mounted
    // (the root shell + the math module beside it), exactly what the
    // walk indexes; the hover markdown carries the clean signature only
    let mut s = S::boot();
    s.index_file_at("rut/gadgets/src/index.rut", "export * as math from \"./math\";\n", Some("gadgets"), "index.rut");
    s.index_file_at("rut/gadgets/src/math.rut", "export function abs<T requires float32 | float64>(x: T) -> T {\n    return x;\n}\nexport function floor(x: float64) -> float64 {\n    return x;\n}\n", Some("gadgets"), "math.rut");
    let src = "import * as gadgets from \"gadgets\";\nfunction go(x: float64) -> float64 {\n    return gadgets::math::abs(x);\n}\n";
    let h = s.hover_at("file:///t/hov.rut", src, "abs", 1);
    let md = markdown(h);
    assert!(
        md.contains("function abs<T requires float32 | float64>(x: T) -> T"),
        "{md}"
    );
    assert!(!md.contains(";pub"), "the next-decl artifact leaked: {md}");
}
}

#[test]
fn decl_site_hovers_decorate_the_name_token() {
    // the round-2 pin: hovering a DECLARED name decorates exactly the
    // name token — the let head, a param, a fn decl, a type decl —
    // never the whole statement/decl extent
    let mut s = S::boot();
    let src =
        "function go(x: int32) -> int32 {\nlet total = x;\nreturn total;\n}\nstruct Point {\npublic x: float64;\n}\n";
    let uri = "file:///t/hov.rut";
    for (needle, occ, off, len) in [
        ("let total", 1, 4, 5),     // the let's declared name
        ("function go(", 1, 9, 2),  // the fn decl's name
        ("function go(", 1, 12, 1), // the param's declared name
        ("struct Point", 1, 7, 5),  // the struct decl's name
        ("x: float64", 1, 0, 1),    // the field decl's name
    ] {
        let h = s.hover_in(uri, src, needle, occ, off);
        let want = byte_of(src, needle, occ) + off;
        assert_eq!(
            span_of(src, &h),
            (want as usize, want as usize + len),
            "`{needle}` must decorate the hovered token: {h}"
        );
    }
}

#[test]
fn member_hovers_decorate_the_member_token() {
    // the round-3 pin: hovering a member USE — a method call, a field
    // read — decorates exactly the member token, never the whole
    // call/field-access node
    let mut s = S::boot();
    let src = "struct Circle {\nr: float64;\n\nfunction area(self) -> float64 { return self.r; }\n}\nfunction go(c: Circle) -> float64 {\nreturn c.area(1.0) + c.r;\n}\n";
    let uri = "file:///t/hov.rut";
    let h = s.hover_in(uri, src, "c.area", 1, 2);
    let want = byte_of(src, "c.area", 1) + 2;
    assert_eq!(span_of(src, &h), (want as usize, want as usize + 4), "{h}");
    let h = s.hover_in(uri, src, "+ c.r", 1, 4);
    let want = byte_of(src, "+ c.r", 1) + 4;
    assert_eq!(span_of(src, &h), (want as usize, want as usize + 1), "{h}");
}

#[test]
fn await_unwrap_hover_agrees_with_the_hint() {
    // the one-source law over the Future family: the hint's `: bytes`
    // IS the hover's binding line (the tooltip renders the markdown)
    let mut s = S::boot();
    let src = "struct Response {\nn: int32;\n\npublic function body(self) -> Future<bytes> { return nil; }\n}\n               async function work(r: Response) -> bytes {\nconst b = await r.body();\nreturn b;\n}\n";
    let uri = "file:///t/hov.rut";
    let md = markdown(s.hover_in(uri, src, "const b = await", 1, 6));
    assert!(md.contains("const b: bytes"), "{md}");
    assert!(md.contains("type inferred"), "{md}");
    // the use site answers the same text
    let md = markdown(s.hover_in(uri, src, "return b;", 1, 7));
    assert!(md.contains("const b: bytes"), "{md}");
}

#[test]
fn the_async_family_hovers_engine_true_texts() {
    // an unawaited async fn call, an async block's returns, and the
    // chained await — each hover types the binding the way the engine
    // values it
    let mut s = S::boot();
    let src = "async function get() -> int32 { return 1; }\noffer function main() -> nil {\nconst f = get();\nconst g = async { return 5; };\nconst v = await f;\n}\n";
    let uri = "file:///t/hov.rut";
    let md = markdown(s.hover_in(uri, src, "const f = get", 1, 6));
    assert!(md.contains("const f: Future<int32>"), "{md}");
    let md = markdown(s.hover_in(uri, src, "const g = async", 1, 6));
    assert!(md.contains("const g: Future<int32>"), "{md}");
    let md = markdown(s.hover_in(uri, src, "const v = await", 1, 6));
    assert!(md.contains("const v: int32"), "{md}");
}

both_uri_shapes! {
#[test]
fn member_hover_gates_the_foreign_privates() {
    // the member-vis law on hover: a foreign struct's private field is
    // a MISS (the compile refuses it — Act 1), the pub body method
    // still renders, and the doc's own private field still hovers
    let mut s = S::boot();
    s.index_file_at(
        "file:///deps/http/index.rut",
        "export struct RequestBuilder {\nheaders: string;\n\npublic function build(self) -> int32 { return 0; }\n}\n                  public function builder() -> RequestBuilder { return nil; }\n",
        Some("http"),
        "index.rut",
    );
    let src = "import { builder } from \"http\";\nfunction go() -> nil {\n    let b = builder();\n    b.headers;\n    b.build();\n}\n";
    let h = s.hover_in("file:///t/main.rut", src, "b.headers", 1, 2);
    assert!(
        no_hover(&h),
        "a private foreign field hovers nothing: {h:?}"
    );
    let md = markdown(s.hover_in("file:///t/main.rut", src, "b.build", 1, 2));
    assert!(md.contains("public function build(self) -> int32"), "{md}");

    // the doc's own private field: the declaring file IS the site —
    // the dial passes and the member hover answers
    let own =
        "struct C {\nhidden: int32;\n\nfunction read(self) -> int32 { return self.hidden; }\n}\n";
    let md = markdown(s.hover_in("file:///t/own.rut", own, "self.hidden", 1, 5));
    assert!(md.contains("hidden"), "own privates still hover: {md}");
}
}

// ---- qualified paths: the module namespace lane ----

/// the layout pkg tree — the driver's mixed-tree shape (compiles with
/// bare `mod` edges and qualified access from the root): the root
/// stamps as the pkg's own, the children ride their mod paths
fn mount_layout_pkg(s: &mut S) {
    s.index_file_at("file:///ws/pkg/src/layout/index.rut", "\nexport * as grid from \"./grid\";\nexport function span() -> int32 { return 1; }\nexport struct Point {\n    public x: int32;\n}\n", Some("pkg"), "layout/index.rut");
    s.index_file_at(
        "file:///ws/pkg/src/layout/grid.rut",
        "export function cell() -> int32 { return 2; }\n",
        Some("pkg"),
        "layout/grid.rut",
    );
}

both_uri_shapes! {
#[test]
fn qualified_path_through_own_mod_edge_hovers() {
    // `layout::span()` with only `mod layout;` — the compiler resolves
    // it (the mixed-tree pin), so the file scope's module namespace
    // lane answers the walked module's own decl: the verbatim
    // signature + the declaring module's provenance
    let mut s = S::boot();
    mount_layout_pkg(&mut s);
    let doc = "\nimport * as layout from \"@/layout\";\noffer function main() -> int32 { return layout::span(); }\n";
    let uri = "file:///ws/pkg/src/index.rut";
    s.index_file_at(uri, doc, Some("pkg"), "index.rut");
    let md = markdown(s.hover_in(uri, doc, "layout::span()", 1, 9));
    assert!(md.contains("export function span() -> int32"), "{md}");
    assert!(
        md.contains("layout/index.rut"),
        "the module's provenance: {md}"
    );
    // the qualified path's own segment is no hover — the leaf is
    let h = s.hover_in(uri, doc, "layout::span()", 1, 3);
    assert!(no_hover(&h), "a namespace path segment is silent: {h}");
}
}

#[test]
fn qualified_path_hovers_from_an_unstamped_doc() {
    // the open scratch-file shape: no stamp laid down — the doc's own
    // `mod layout;` edge reads off the DeclMap and the unnamed-owner
    // law finds the mounted child
    let mut s = S::boot();
    mount_layout_pkg(&mut s);
    let doc = "\nimport * as layout from \"@/layout\";\noffer function main() -> int32 { return layout::span(); }\n";
    let h = s.hover_in("file:///t/scratch.rut", doc, "layout::span()", 1, 9);
    assert!(
        no_hover(&h),
        "an unstamped doc resolves no own package: {h}"
    );
}

#[test]
fn qualified_type_position_answers_through_the_lane() {
    // the grammar admits qualified TYPE paths (`let p: layout::Point`)
    // — the same lane answers type positions
    let mut s = S::boot();
    mount_layout_pkg(&mut s);
    let doc = "\nimport * as layout from \"@/layout\";\noffer function main() -> nil { let p: layout::Point = nil; }\n";
    let uri = "file:///ws/pkg/src/index.rut";
    s.index_file_at(uri, doc, Some("pkg"), "index.rut");
    let md = markdown(s.hover_in(uri, doc, "layout::Point", 1, 12));
    assert!(md.contains("export struct Point"), "{md}");
}

both_uri_shapes! {
#[test]
    fn qualified_path_through_use_bound_module_hovers() {
        // a dep namespace import opens the nested module: the leaf fn
        // and module const both answer
        let mut s = S::boot();
        s.index_file_at("file:///deps/calc/src/index.rut", "export * as math from \"./math\";\n", Some("calc"), "index.rut");
        s.index_file_at("file:///deps/calc/src/math.rut", "export function sqrt(x: float64) -> float64 { return x; }\nexport const PI: float64 = 3.14;\n", Some("calc"), "math.rut");
        let doc = "import * as calc from \"calc\";\nfunction go(x: float64) -> float64 {\n    return calc::math::sqrt(x);\n}\n";
        let md = markdown(s.hover_in("file:///t/main.rut", doc, "calc::math::sqrt", 1, 12));
        assert!(md.contains("export function sqrt(x: float64) -> float64"), "{md}");
        assert!(md.contains("math.rut"), "the module's provenance: {md}");
        let doc2 = "import * as calc from \"calc\";\nfunction go() -> float64 {\n    return calc::math::PI;\n}\n";
        let md = markdown(s.hover_in("file:///t/main2.rut", doc2, "calc::math::PI", 1, 12));
        assert!(md.contains("export const PI: float64 = 3.14"), "{md}");
        assert!(md.contains("module const"), "{md}");
}
}

both_uri_shapes! {
#[test]
fn qualified_path_walks_nested_modules() {
    // `layout::grid::cell()` — the walk crosses both mod edges and
    // answers in the deepest module's file scope
    let mut s = S::boot();
    mount_layout_pkg(&mut s);
    let doc = "\nimport * as layout from \"@/layout\";\noffer function main() -> int32 { return layout::grid::cell(); }\n";
    let uri = "file:///ws/pkg/src/index.rut";
    s.index_file_at(uri, doc, Some("pkg"), "index.rut");
    let md = markdown(s.hover_in(uri, doc, "layout::grid::cell", 1, 15));
    assert!(md.contains("export function cell() -> int32"), "{md}");
    assert!(md.contains("grid.rut"), "{md}");
}
}

both_uri_shapes! {
#[test]
    fn qualified_path_through_the_own_pkg_head_hovers() {
    // the package's own name at a path head is S7 — silent
    let mut s = S::boot();
    mount_layout_pkg(&mut s);
    let doc = "\nimport * as layout from \"@/layout\";\noffer function main() -> int32 { return pkg::layout::span(); }\n";
    let uri = "file:///ws/pkg/src/index.rut";
    s.index_file_at(uri, doc, Some("pkg"), "index.rut");
    let h = s.hover_in(uri, doc, "pkg::layout::span", 1, 15);
    assert!(no_hover(&h), "the package's own name is no path head: {h}");
}
}

both_uri_shapes! {
#[test]
fn qualified_path_without_the_binding_answers_nothing() {
    // scope-true: the file binds no `layout` (no mod edge, no use) —
    // the qualified spelling answers NOTHING, and a same-named fn in
    // an unrelated sibling module never leaks in
    let mut s = S::boot();
    s.index_file_at("file:///ws/pkg/src/layout/index.rut", "export function span() -> int32 { return 1; }\n", Some("pkg"), "layout/index.rut");
    s.index_file(
        "file:///ws/other/lib.rut",
        "export function span() -> int32 { return 9; }\n",
    );
    let doc = "offer function main() -> int32 { return layout::span(); }\n";
    let h = s.hover_in("file:///t/scratch.rut", doc, "layout::span()", 1, 9);
    assert!(
        no_hover(&h),
        "an unbound qualified head answers nothing: {h}"
    );
}
}

both_uri_shapes! {
#[test]
    fn pkg_rooted_dep_name_answers_through_the_lane() {
    // a dep's nested namespace rides an explicit namespace import: the
    // fn, the module const and the type all answer; a bare dep head
    // is S7 (silent); private leaves stay silent
    let mut s = S::boot();
    s.index_file_at("file:///deps/calc/src/index.rut", "export * as math from \"./math\";\nexport const ROOT: int32 = 1;\n", Some("calc"), "index.rut");
    s.index_file_at("file:///deps/calc/src/math.rut", "export function sqrt(x: float64) -> float64 { return x; }\nexport struct Angle {\n    public deg: int32;\n}\nexport const PI2: float64 = 6.28;\nfunction hidden() -> int32 { return 0; }\n", Some("calc"), "math.rut");
    let uri = "file:///t/main.rut";
    let bare = "offer function main() -> float64 {\n    return calc::math::sqrt(4.0);\n}\n";
    let h = s.hover_in(uri, bare, "calc::math::sqrt", 1, 12);
    assert!(no_hover(&h), "a bare dep head is S7: {h}");
    let doc = "import * as calc from \"calc\";\noffer function main() -> float64 {\n    return calc::math::sqrt(4.0);\n}\n";
    let md = markdown(s.hover_in(uri, doc, "calc::math::sqrt", 1, 12));
    assert!(md.contains("export function sqrt(x: float64) -> float64"), "{md}");
    assert!(md.contains("math.rut"), "the module's provenance: {md}");
    // the type cell resolves through the dep namespace
    let doc2 = "import * as calc from \"calc\";\noffer function main() -> int32 {\n    let a: calc::math::Angle = nil;\n    return 0;\n}\n";
    let md = markdown(s.hover_in(uri, doc2, "calc::math::Angle", 1, 12));
    assert!(md.contains("export struct Angle"), "{md}");
    // the non-pub leaf is silent cross-package
    let doc4 = "import * as calc from \"calc\";\noffer function main() -> int32 {\n    return calc::math::hidden();\n}\n";
    let h = s.hover_in(uri, doc4, "calc::math::hidden", 1, 12);
    assert!(no_hover(&h), "a non-pub leaf is silent cross-package: {h}");
    // a flat dep rides its explicit namespace import too
    s.index_file_at("file:///deps/flat/src/lib.rut", "export function top() -> int32 { return 10; }\n", Some("flatdep"), "index.rut");
    let flatdoc = "import * as flatdep from \"flatdep\";\noffer function main() -> int32 {\n    return flatdep::top();\n}\n";
    let md = markdown(s.hover_in("file:///t/flat.rut", flatdoc, "flatdep::top", 1, 10));
    assert!(md.contains("export function top() -> int32"), "{md}");
}
}

both_uri_shapes! {
#[test]
fn qualified_leaves_are_the_module_own_decls_only() {
    // HIGH 2: a CROSS-package qualified leaf is DECLS-ONLY — the
    // target's use edges never open its qualified surface (the
    // compiler: "`two` is not declared in module `layout` — it lives
    // in module `helper`"). A PRIVATE use, a `pub use` of a
    // DEPENDENCY name (the surface row is the USE lane's — the
    // consumer's `use layout::{ two }` binds it; a qualified path
    // never chases it across the boundary), and an ambient/prelude
    // name all answer NOTHING; a non-pub leaf is silent from outside
    // the declaring subtree.
    let mut s = S::boot();
    s.index_file_at("file:///deps/helper/src/index.rut", "export function two() -> int32 { return 20; }\n", Some("helper"), "index.rut");
    const LAYOUT_URI: &str = "file:///ws/pkg/src/layout/index.rut";
    const ROOT_URI: &str = "file:///ws/pkg/src/index.rut";
    let variants = [
        (
            "private use",
            "import { two } from \"helper\";\nexport function span() -> int32 { return 1; }\n",
        ),
        (
            "public use",
            "export { two } from \"helper\";\nexport function span() -> int32 { return 1; }\n",
        ),
    ];
    let doc = "\nimport * as layout from \"@/layout\";\noffer function main() -> int32 { return layout::two(); }\n";
    for (tag, layout_src) in variants {
        s.index_file_at(LAYOUT_URI, layout_src, Some("pkg"), "layout/index.rut");
        let h = s.hover_in(ROOT_URI, doc, "layout::two()", 1, 9);
        assert!(no_hover(&h), "[{tag}] a use-row leaf is silent: {h}");
        let hits = s.def_in(ROOT_URI, doc, "layout::two()", 1, 9);
        assert!(
            hits.is_empty(),
            "[{tag}] no jump through a use row: {hits:?}"
        );
    }
    // the ambient/prelude name of the target: not declared there
    s.index_file_at(LAYOUT_URI, "export function span() -> int32 { return 1; }\nexport const LIMIT: int32 = 5;\nfunction internal() -> int32 { return 2; }\n", Some("pkg"), "layout/index.rut");
    let amb = "\nimport * as layout from \"@/layout\";\noffer function main() -> int32 { return layout::keep(1); }\n";
    let h = s.hover_in(ROOT_URI, amb, "layout::keep", 1, 9);
    assert!(
        no_hover(&h),
        "an ambient name is no leaf of the module: {h}"
    );
    // the non-pub leaf from OUTSIDE the declaring subtree
    let internal = "\nimport * as layout from \"@/layout\";\noffer function main() -> int32 { return layout::internal(); }\n";
    let h = s.hover_in(ROOT_URI, internal, "layout::internal", 1, 9);
    assert!(no_hover(&h), "a private leaf is silent from outside: {h}");
}
}

both_uri_shapes! {
#[test]
    fn qualified_leaf_inside_the_declaring_subtree_answers() {
    // a private fn still hovers in its own file (the file-private
    // visibility law is no barrier to the declaring file)
    let mut s = S::boot();
    let grid_uri = "file:///ws/pkg/src/layout/grid.rut";
    let grid = "function secret() -> int32 { return 1; }\nexport function local() -> int32 { return secret(); }\n";
    s.index_file_at(grid_uri, grid, Some("pkg"), "layout/grid.rut");
    let md = markdown(s.hover_in(grid_uri, grid, "secret()", 1, 0));
    assert!(md.contains("function secret() -> int32"), "{md}");
}
}

both_uri_shapes! {
#[test]
fn qualified_tail_never_falls_through_to_the_file_own_name() {
    // the nastiest scope-false shape: the doc DECLARES its own
    // `fn span` and binds no `layout` — the qualified spelling's tail
    // must answer NOTHING (never the file's own same-named fn: an
    // authoritative null, not a fall-through the bare lanes would
    // turn into the doc's own decl)
    let mut s = S::boot();
    s.index_file_at("file:///ws/pkg/src/layout/index.rut", "export function span() -> int32 { return 1; }\n", Some("pkg"), "layout/index.rut");
    let doc = "function span() -> int32 { return 9; }\noffer function main() -> int32 { return layout::span(); }\n";
    let uri = "file:///t/main.rut";
    let h = s.hover_in(uri, doc, "layout::span()", 1, 9);
    assert!(no_hover(&h), "an unbound head answers nothing: {h}");
    let hits = s.def_in(uri, doc, "layout::span()", 1, 9);
    assert!(
        hits.is_empty(),
        "never the file's own same-named fn: {hits:?}"
    );
}
}

both_uri_shapes! {
#[test]
    fn qualified_path_through_an_ancestor_edge_hovers() {
    // an explicit own namespace import opens a sibling module; its
    // public leaf answers, a private leaf stays silent
    let mut s = S::boot();
    s.index_file_at("file:///ws/app/src/helpers/index.rut", "\nexport * as deep from \"./deep\";\nexport * as other from \"./other\";\n", Some("app"), "helpers/index.rut");
    s.index_file_at("file:///ws/app/src/helpers/other.rut", "export function thing() -> int32 { return 3; }\n", Some("app"), "helpers/other.rut");
    let deep = "import * as other from \"@/helpers/other\";\nexport function dig() -> int32 { return other::thing(); }\n";
    let deep_uri = "file:///ws/app/src/helpers/deep.rut";
    s.index_file_at(deep_uri, deep, Some("app"), "helpers/deep.rut");
    let md = markdown(s.hover_in(deep_uri, deep, "other::thing", 1, 9));
    assert!(md.contains("export function thing() -> int32"), "{md}");
    // the private sibling leaf
    s.index_file_at("file:///ws/app/src/helpers/other.rut", "function thing() -> int32 { return 3; }\n", Some("app"), "helpers/other.rut");
    let h = s.hover_in(deep_uri, deep, "other::thing", 1, 9);
    assert!(no_hover(&h), "a sibling's private leaf is silent: {h}");
}
}

/// the counter module world — the receiver-inference shapes' fixture
/// (the driver's D2 world: the compiler accepts every shape probed)
fn mount_counter_pkg(s: &mut S) {
    s.index_file_at("file:///ws/pkg/src/m.rut", "export struct Counter {\n    public n: int32;\n\n    public function bump(self) -> int32 { return self.n + 1; }\n}\nexport function mk(n: int32) -> Counter { return Counter { n: n }; }\n",
        Some("pkg"),
        "m.rut",
    );
}

both_uri_shapes! {
#[test]
fn qualified_annotation_receiver_resolves_members() {
    // `let c: m::Counter = m::mk(41); c.bump()` — the annotation
    // resolves through the type ladder's qualified lane to the
    // declaring view, the bare name rides the computed-head lane,
    // and the member answers (the compiler compiles the shape)
    let mut s = S::boot();
    mount_counter_pkg(&mut s);
    let doc = "\nimport * as m from \"@/m\";\noffer function main() -> int32 {\n    let c: m::Counter = m::mk(41);\n    return c.bump();\n}\n";
    let uri = "file:///ws/pkg/src/index.rut";
    s.index_file_at(uri, doc, Some("pkg"), "index.rut");
    let md = markdown(s.hover_in(uri, doc, "c.bump();", 1, 2));
    assert!(md.contains("public function bump(self) -> int32"), "{md}");
    assert!(md.contains("in `Counter`"), "the owner: {md}");
}
}

both_uri_shapes! {
#[test]
fn qualified_inferred_receiver_resolves_members() {
    // `let c = m::mk(41); c.bump()` — the qualified callee's written
    // ret types the binding (`Counter`), the member answers
    let mut s = S::boot();
    mount_counter_pkg(&mut s);
    let doc = "\nimport * as m from \"@/m\";\noffer function main() -> int32 {\n    let c = m::mk(41);\n    return c.bump();\n}\n";
    let uri = "file:///ws/pkg/src/index.rut";
    s.index_file_at(uri, doc, Some("pkg"), "index.rut");
    // the binding itself types as Counter
    let md = markdown(s.hover_in(uri, doc, "let c = m::mk", 1, 4));
    assert!(md.contains("let c: Counter"), "{md}");
    assert!(md.contains("type inferred"), "{md}");
    // the member rides the same resolution
    let md = markdown(s.hover_in(uri, doc, "c.bump();", 1, 2));
    assert!(md.contains("public function bump(self) -> int32"), "{md}");
    assert!(md.contains("in `Counter`"), "{md}");
}
}

both_uri_shapes! {
#[test]
fn qualified_chained_receiver_resolves_members() {
    // `m::mk(41).bump()` — the chained callee's ret drives the member
    let mut s = S::boot();
    mount_counter_pkg(&mut s);
    let doc = "\nimport * as m from \"@/m\";\noffer function main() -> int32 {\n    return m::mk(41).bump();\n}\n";
    let uri = "file:///ws/pkg/src/index.rut";
    s.index_file_at(uri, doc, Some("pkg"), "index.rut");
    let md = markdown(s.hover_in(uri, doc, ".bump();", 1, 1));
    assert!(md.contains("public function bump(self) -> int32"), "{md}");
    assert!(md.contains("in `Counter`"), "{md}");
}
}

both_uri_shapes! {
#[test]
fn use_bound_bare_call_receiver_resolves_members() {
    // `use m::{ mk }; let c = mk(41); c.bump()` — the bare callee's
    // ret is a sibling-module type; the member answers through the
    // computed-head lane
    let mut s = S::boot();
    mount_counter_pkg(&mut s);
    let doc = "\nimport { mk } from \"@/m\";\nimport * as m from \"@/m\";\noffer function main() -> int32 {\n    let c = mk(41);\n    return c.bump();\n}\n";
    let uri = "file:///ws/pkg/src/index.rut";
    s.index_file_at(uri, doc, Some("pkg"), "index.rut");
    let md = markdown(s.hover_in(uri, doc, "c.bump();", 1, 2));
    assert!(md.contains("public function bump(self) -> int32"), "{md}");
    assert!(md.contains("in `Counter`"), "{md}");
}
}

both_uri_shapes! {
#[test]
fn unknown_member_on_a_resolved_receiver_stays_silent() {
    // the negative: the receiver resolves, the member does not exist
    // — the member lane's None is FINAL (never the bare-name lanes)
    let mut s = S::boot();
    mount_counter_pkg(&mut s);
    let doc = "\nimport * as m from \"@/m\";\noffer function main() -> int32 {\n    let c: m::Counter = m::mk(41);\n    return c.nonexist();\n}\n";
    let uri = "file:///ws/pkg/src/index.rut";
    s.index_file_at(uri, doc, Some("pkg"), "index.rut");
    let h = s.hover_in(uri, doc, "c.nonexist();", 1, 2);
    assert!(no_hover(&h), "an unknown member is silent: {h}");
    let hits = s.def_in(uri, doc, "c.nonexist();", 1, 2);
    assert!(hits.is_empty(), "no jump: {hits:?}");
}
}

both_uri_shapes! {
#[test]
fn field_typed_receiver_with_a_sibling_module_type_resolves_members() {
    // the field row: a qualified FIELD annotation (`c: m::Counter`)
    // types the field through the type ladder's qualified lane — the
    // compiler compiles the shape, the member answers
    let mut s = S::boot();
    s.index_file_at("file:///ws/pkg/src/m.rut", "export struct Counter {\n    public n: int32;\n\n    public function bump(self) -> int32 { return self.n + 1; }\n}\nexport function mk(n: int32) -> Counter { return Counter { n: n }; }\n",
        Some("pkg"),
        "m.rut",
    );
    let doc = "\nimport * as m from \"@/m\";\nstruct Holder {\n    public c: m::Counter;\n}\noffer function main() -> int32 {\n    let h = Holder { c: m::mk(1) };\n    return h.c.bump();\n}\n";
    let uri = "file:///ws/pkg/src/index.rut";
    s.index_file_at(uri, doc, Some("pkg"), "index.rut");
    let md = markdown(s.hover_in(uri, doc, "h.c.bump();", 1, 4));
    assert!(md.contains("public function bump(self) -> int32"), "{md}");
    assert!(md.contains("in `Counter`"), "{md}");
}
}

both_uri_shapes! {
#[test]
fn declared_receiver_resolves_members() {
    // the annotation row (the annotation's type operand is a SPELLING:
    // the bare `Counter` must be bound — the compiler refuses the
    // unbound shape). The member rides the binding's type.
    let mut s = S::boot();
    mount_counter_pkg(&mut s);
    let doc = "\nimport { Counter } from \"@/m\";\nimport { is_same_type } from \"builtin\";\nimport * as m from \"@/m\";\noffer function main() -> int32 {\n    let q: Counter = m::mk(41);\n    if (is_same_type::<Counter, Counter>()) { return q.bump(); }\n    return 0;\n}\n";
    let uri = "file:///ws/pkg/src/index.rut";
    s.index_file_at(uri, doc, Some("pkg"), "index.rut");
    let md = markdown(s.hover_in(uri, doc, "q.bump();", 1, 2));
    assert!(md.contains("public function bump(self) -> int32"), "{md}");
    assert!(md.contains("in `Counter`"), "{md}");
}
}

both_uri_shapes! {
#[test]
fn generic_qualified_receiver_resolves_members() {
    // the generic row: a qualified generic annotation
    // (`b: m::Box2<int32>`) and a qualified generic call — the member
    // rides the substituted ret
    let mut s = S::boot();
    s.index_file_at("file:///ws/pkg/src/m.rut", "export struct Box2<T> {\n    public v: T;\n\n    public function get(self) -> T { return self.v; }\n}\nexport function mk_box<T>(v: T) -> Box2<T> { return Box2 { v: v }; }\n",
        Some("pkg"),
        "m.rut",
    );
    let doc = "\nimport * as m from \"@/m\";\noffer function main() -> int32 {\n    let b: m::Box2<int32> = m::mk_box(41);\n    return b.get();\n}\n";
    let uri = "file:///ws/pkg/src/index.rut";
    s.index_file_at(uri, doc, Some("pkg"), "index.rut");
    let md = markdown(s.hover_in(uri, doc, "b.get();", 1, 2));
    assert!(md.contains("public function get(self) -> T"), "{md}");
    assert!(md.contains("in `Box2`"), "{md}");
}
}

both_uri_shapes! {
#[test]
    fn intra_package_module_const_answers_through_the_lane() {
    // the LET cell behind an own namespace import: an exported module
    // const answers through the qualified path, intra-package
    let mut s = S::boot();
    let root_uri = "file:///deps/gadgets/src/index.rut";
    let doc = "export * as core_mod from \"./core\";\nimport * as core_mod from \"@/core\";\noffer function main() -> int32 {\n    return core_mod::LIMIT;\n}\n";
    s.index_file_at(root_uri, doc, Some("gadgets"), "index.rut");
    s.index_file_at("file:///deps/gadgets/src/core.rut", "export const LIMIT: int32 = 9;\nexport function tag() -> int32 { return LIMIT; }\n", Some("gadgets"), "core.rut");
    let md = markdown(s.hover_in(root_uri, doc, "core_mod::LIMIT", 1, 13));
    assert!(md.contains("export const LIMIT: int32 = 9"), "{md}");
    let hits = s.def_in(root_uri, doc, "core_mod::LIMIT", 1, 13);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0]["uri"], "file:///deps/gadgets/src/core.rut");
}
}

// ---- round 4: the rut-new layout — the root landing and the
//      intra-package use edge, through the extension's own mounts ----

both_uri_shapes! {
    #[test]
    fn the_own_pkg_head_from_a_child_lands_the_root_module() {
        // the root namespace import names the root module's public
        // surface; its private items and private imports stay home;
        // nested modules ride their own namespace imports
        let (mut s, _io) = rut_new::boot();
        let uri = rut_new::at("src/child/index.rut");
        let root = rut_new::at("src/index.rut");
        let md = markdown(s.hover_in(
            &uri,
            "import * as app from \"@\";\nfunction k() -> int32 { return app::LIMIT; }\n",
            "app::LIMIT",
            1,
            6,
        ));
        assert!(md.contains("export const LIMIT: int32 = 7"), "{md}");
        assert!(
            md.contains(&format!("— {root}:4")),
            "the ROOT's decl, never the open document: {md}"
        );
        let md = markdown(s.hover_in(
            &uri,
            "import * as app from \"@\";\nfunction k() -> int32 { return app::rootfn(); }\n",
            "app::rootfn",
            1,
            6,
        ));
        assert!(md.contains("export function rootfn() -> int32"), "{md}");
        let md = markdown(s.hover_in(
            &uri,
            "import * as app from \"@\";\nfunction k(t: app::RootTy) -> int32 { return 0; }\n",
            "app::RootTy",
            1,
            6,
        ));
        assert!(md.contains("export struct RootTy"), "{md}");
        // the root's private fn and private imports stay silent
        for (src, needle) in [
            ("import * as app from \"@\";\nfunction k() -> int32 { return app::rootpriv(); }\n", "app::rootpriv"),
            ("import * as app from \"@\";\nfunction k() -> int32 { return app::m::mk(41).bump(); }\n", "app::m::mk"),
        ] {
            let h = s.hover_in(&uri, src, needle, 1, 6);
            assert!(no_hover(&h), "[{needle}] stays silent: {h}");
        }
        // the nested module rides its own explicit import
        let md = markdown(s.hover_in(
            &uri,
            "import * as m from \"@/m\";\nfunction k() -> int32 { return m::mk(41).bump(); }\n",
            "m::mk",
            1,
            3,
        ));
        assert!(md.contains("export function mk(n: int32) -> Counter"), "{md}");
        assert!(md.contains(&format!("— {}:13", rut_new::at("src/m/index.rut"))), "{md}");
        // from a grandchild too
        let sub = rut_new::at("src/child/sub/index.rut");
        s.analyze(&uri, rut_new::CHILD_HEAD);
        let md = markdown(s.hover_in(
            &sub,
            "import * as m from \"@/m\";\nfunction k() -> int32 { return m::mk(41).bump(); }\n",
            "m::mk",
            1,
            3,
        ));
        assert!(md.contains("export function mk(n: int32) -> Counter"), "{md}");
        let md = markdown(s.hover_in(&sub, "import * as child from \"@/child\";\nfunction k() -> int32 { return child::kid(); }\n", "child::kid", 1, 8));
        assert!(md.contains("export function kid() -> int32"), "{md}");
}
}

both_uri_shapes! {
    #[test]
    fn a_root_declared_edge_used_from_a_child_hovers() {
        // DEFECT 1: `mod m;` declared by the ROOT, used from a child —
        // the compiler resolves the leaf through the ancestor walk
        // (`unknown name `m::mk`` was the pre-fix silence)
        let (mut s, _io) = rut_new::boot();
        let uri = rut_new::at("src/child/index.rut");
        let m = rut_new::at("src/m/index.rut");
        let md = markdown(s.hover_in(
            &uri,
            "import * as m from \"@/m\";\nfunction k() -> int32 { return m::mk(41).bump(); }\n",
            "m::mk",
            1,
            3,
        ));
        assert!(md.contains("export function mk(n: int32) -> Counter"), "{md}");
        assert!(md.contains(&format!("— {m}:13")), "{md}");
        let md = markdown(s.hover_in(&uri, "import * as m from \"@/m\";\nfunction k() -> int32 { return m::STEP; }\n", "m::STEP", 1, 3));
        assert!(md.contains("export const STEP: int32 = 2"), "{md}");
        let md = markdown(s.hover_in(
            &uri,
            "import * as m from \"@/m\";\nfunction k() -> int32 { return m::pkgfn(); }\n",
            "m::pkgfn",
            1,
            3,
        ));
        assert!(md.contains("export(pkg) function pkgfn() -> int32"), "{md}");
        let md = markdown(s.hover_in(
            &uri,
            "import * as m from \"@/m\";\nfunction k(c: m::Counter) -> int32 { return 0; }\n",
            "m::Counter",
            1,
            3,
        ));
        assert!(md.contains("export struct Counter"), "{md}");
        // the nested module's fn, and the segments that name modules
        let src = "import * as m from \"@/m\";\nfunction k() -> int32 { return m::grid::cell(); }\n";
        let md = markdown(s.hover_in(&uri, src, "m::grid::cell", 1, 9));
        assert!(md.contains("export function cell() -> int32"), "{md}");
        for off in [0u32, 3u32] {
            let h = s.hover_in(&uri, src, "m::grid::cell", 1, off);
            assert!(no_hover(&h), "a path namespace segment is silent: {h}");
        }
        let _ = m;
        // the leaf kinds the compiler refuses through a qualified
        // position: a private of m from a sibling subtree, m's private
        // use rows, an ambient name (m's `pub use` row answers — the
        // re-export pins below)
        for (src, needle) in [
            ("import * as m from \"@/m\";\nfunction k() -> int32 { return m::secret(); }\n", "m::secret"),
            ("import * as m from \"@/m\";\nfunction k() -> int32 { return m::cell(); }\n", "m::cell"),
            ("import * as m from \"@/m\";\nfunction k() -> int32 { return m::GK; }\n", "m::GK"),
            ("import * as m from \"@/m\";\nfunction k() -> nil { m::panic(\"x\"); }\n", "m::panic"),
        ] {
            let h = s.hover_in(&uri, src, needle, 1, 3);
            assert!(no_hover(&h), "[{needle:?}] a refused leaf hovers nothing: {h:?}");
        }
    }
}

both_uri_shapes! {
    #[test]
    fn the_receiver_family_behind_a_root_declared_edge_hovers() {
        // the member lane behind the ROOT's edge: the annotated, the
        // inferred, the chained, and the field-typed receiver — all
        // compile, all answer (the inference's qualified hook reads
        // the doc's own stamp now)
        let (mut s, _io) = rut_new::boot();
        let uri = rut_new::at("src/child/index.rut");
        let m = rut_new::at("src/m/index.rut");
        let bump = |s: &mut S, src: &'static str, needle: &'static str, off: u32| {
            let md = markdown(s.hover_in(&uri, src, needle, 1, off));
            assert!(md.contains("public function bump(self) -> int32"), "{md}");
            assert!(md.contains("in `Counter`"), "{md}");
            assert!(md.contains(&format!("— {m}:11")), "{md}");
        };
        bump(
            &mut s,
            "import * as m from \"@/m\";\nfunction k() -> int32 { let c: m::Counter = m::mk(41); return c.bump(); }\n",
            ".bump()",
            1,
        );
        let src = "import * as m from \"@/m\";\nfunction k() -> int32 { let c = m::mk(41); return c.bump(); }\n";
        bump(&mut s, src, ".bump()", 1);
        let md = markdown(s.hover_in(&uri, src, "let c", 1, 4));
        assert!(md.contains("let c: Counter"), "the inferred binding: {md}");
        bump(
            &mut s,
            "import * as m from \"@/m\";\nfunction k() -> int32 { return m::mk(41).bump(); }\n",
            ".bump()",
            1,
        );
        bump(
            &mut s,
            "import * as m from \"@/m\";\nstruct Holder { public c: m::Counter }\nfunction k() -> int32 { let h = Holder { c: m::mk(1) }; return h.c.bump(); }\n",
            ".bump()",
            1,
        );
        // the annotated receiver, and the own-package head in the
        // annotation
        bump(
            &mut s,
            "import * as m from \"@/m\";\nimport { Counter } from \"@/m\";\nimport { is_same_type } from \"builtin\";\nfunction k() -> int32 { let q: Counter = m::mk(41); if (is_same_type::<Counter, Counter>()) { return q.bump(); } return 0; }\n",
            "q.bump()",
            2,
        );
        let h = s.hover_in(
            &uri,
            "import * as m from \"@/m\";\nimport * as app from \"@\";\nfunction k() -> int32 { let c: app::m::Counter = app::m::mk(41); return c.bump(); }\n",
            ".bump()",
            1,
            1,
        );
        assert!(no_hover(&h), "a private root namespace child stays silent: {h}");
        // a generic receiver
        let md = markdown(s.hover_in(
            &uri,
            "import * as m from \"@/m\";\nfunction k() -> int32 { let b: m::Box2<int32> = m::mk_box(41); return b.get(); }\n",
            ".get()",
            1,
            1,
        ));
        assert!(md.contains("public function get(self) -> T"), "{md}");
        assert!(md.contains("in `Box2`"), "{md}");
        assert!(md.contains(&format!("— {m}:21")), "{md}");
    }
}

both_uri_shapes! {
    #[test]
    fn a_dep_roots_own_member_is_no_leaf_of_a_position() {
        // the dep's barrel surface answers through its explicit
        // namespace import: root fn and nested module leaf
        let (mut s, _io) = rut_new::boot();
        let uri = rut_new::at("src/child/index.rut");
        let md = markdown(s.hover_in(
            &uri,
            "import * as calc from \"calc\";\nfunction k() -> int32 { return calc::ctop(); }\n",
            "calc::ctop",
            1,
            6,
        ));
        assert!(md.contains("export function ctop() -> int32"), "{md}");
        let md = markdown(s.hover_in(
            &uri,
            "import * as calc from \"calc\";\nfunction k() -> int32 { return calc::math::cmk(1).deg(); }\n",
            "calc::math::cmk",
            1,
            12,
        ));
        assert!(md.contains("export function cmk(d: int32) -> Calc"), "{md}");
        assert!(
            md.contains(&format!("— {}:13", rut_new::calc("src/math/index.rut"))),
            "{md}"
        );
}
}

both_uri_shapes! {
    #[test]
    fn an_intra_package_use_edge_hovers_through_the_module_lane() {
        // the file scope's import bindings answer through the module
        // lane at the call site AND on the clause leaf
        let (mut s, _io) = rut_new::boot();
        let uri = rut_new::at("src/child/index.rut");
        let m = rut_new::at("src/m/index.rut");
        let grid = rut_new::at("src/m/grid/index.rut");
        let root = rut_new::at("src/index.rut");
        let src = "import { mk } from \"@/m\";\nfunction k() -> int32 { return mk(41).bump(); }\n";
        for (needle, off) in [("mk(41)", 0), ("{ mk }", 2)] {
            let md = markdown(s.hover_in(&uri, src, needle, 1, off));
            assert!(md.contains("export function mk(n: int32) -> Counter"), "[{needle}] {md}");
            assert!(md.contains(&format!("— {m}:13")), "[{needle}] {md}");
        }
        let src = "import { Counter } from \"@/m\";\nfunction k(c: Counter) -> int32 { return c.bump(); }\n";
        for (needle, off) in [("c: Counter", 3), ("{ Counter }", 2)] {
            let md = markdown(s.hover_in(&uri, src, needle, 1, off));
            assert!(md.contains("export struct Counter"), "[{needle}] {md}");
        }
        let md = markdown(s.hover_in(&uri, src, ".bump()", 1, 1));
        assert!(md.contains("public function bump(self) -> int32"), "{md}");
        let src = "import { STEP } from \"@/m\";\nfunction k() -> int32 { return STEP; }\n";
        let md = markdown(s.hover_in(&uri, src, "return STEP", 1, 7));
        assert!(md.contains("export const STEP: int32 = 2"), "{md}");
        let md = markdown(s.hover_in(&uri, src, "{ STEP }", 1, 2));
        assert!(md.contains("export const STEP: int32 = 2"), "{md}");
        let src = "import * as m from \"@/m\";\nfunction k() -> int32 { return m::grid::cell(); }\n";
        let md = markdown(s.hover_in(&uri, src, "cell()", 1, 0));
        assert!(md.contains("export function cell() -> int32"), "{md}");
        assert!(md.contains(&format!("— {grid}:1")), "{md}");
        for (leaf, call, needle, off, text) in [
            ("mk", "mk(41).bump()", "mk(41)", 0, "export function mk(n: int32) -> Counter"),
            ("STEP", "STEP", "return STEP", 7, "export const STEP: int32 = 2"),
            ("pkgfn", "pkgfn()", "return pkgfn", 7, "export(pkg) function pkgfn() -> int32"),
        ] {
            let src = format!("import {{ {leaf} }} from \"@/m\";\nfunction k() -> int32 {{ return {call}; }}\n");
            let md = markdown(s.hover_in(&uri, &src, needle, 1, off));
            assert!(md.contains(text), "[{call}] {md}");
        }
        let src = "import { LIMIT } from \"@\";\nfunction k() -> int32 { return LIMIT; }\n";
        let md = markdown(s.hover_in(&uri, src, "return LIMIT", 1, 7));
        assert!(md.contains("export const LIMIT: int32 = 7"), "{md}");
        assert!(md.contains(&format!("— {root}:4")), "{md}");
        let sub = rut_new::at("src/child/sub/index.rut");
        let src = "import { mk } from \"@/m\";\nfunction k() -> int32 { return mk(41).bump(); }\n";
        let md = markdown(s.hover_in(&sub, src, "mk(41)", 1, 0));
        assert!(md.contains("export function mk(n: int32) -> Counter"), "{md}");
}
}

both_uri_shapes! {
    #[test]
    fn a_use_leaf_the_compiler_refuses_hovers_nothing() {
        // the negatives, each a use line the compiler refuses: a
        // private of the module (import is no visibility bypass), the
        // module's own private import; cross-package: a dep's private
        // fn and its private import. Silent at the call site AND on
        // the leaf.
        let (mut s, _io) = rut_new::boot();
        let uri = rut_new::at("src/child/index.rut");
        for (src, needles) in [
            ("import { secret } from \"@/m\";\nfunction k() -> int32 { return secret(); }\n", vec![("secret()", 0), ("{ secret }", 2)]),
            ("import { cell } from \"@/m\";\nfunction k() -> int32 { return cell(); }\n", vec![("cell()", 0), ("{ cell }", 2)]),
            ("import { hidden } from \"calc\";\nfunction k() -> int32 { return 0; }\n", vec![("{ hidden }", 2)]),
            ("import { cell } from \"calc\";\nfunction k() -> int32 { return 0; }\n", vec![("{ cell }", 2)]),
        ] {
            for (needle, off) in needles {
                let h = s.hover_in(&uri, src, needle, 1, off);
                assert!(no_hover(&h), "[{src:?} @ {needle:?}] a refused leaf: {h:?}");
            }
        }
    }
}

both_uri_shapes! {
    #[test]
    fn a_re_exported_leaf_and_its_qualified_spelling_hover_the_declaration() {
        // the own lane's `pub use` row NAMES its target: `m` re-exports
        // `grid::G`, so the leaf (`use m::{ G }`), its use-line
        // spelling, and the qualified spelling (`m::G`) all answer the
        // DECLARATION in grid — one walk, one answer.
        let (mut s, _io) = rut_new::boot();
        let uri = rut_new::at("src/child/index.rut");
        let grid = rut_new::at("src/m/grid/index.rut");
        let leaf = "import { G } from \"@/m\";\nfunction k() -> int32 { return G; }\n";
        for (needle, off, what) in [
            ("return G", 7, "the re-exported leaf's use site"),
            ("{ G }", 2, "the leaf's spelling"),
        ] {
            let md = markdown(s.hover_in(&uri, leaf, needle, 1, off));
            assert!(md.contains("export const G: int32 = 1"), "[{what}] {md}");
            assert!(md.contains(&format!("— {grid}:2")), "[{what}] {md}");
        }
        let qualified = "import * as m from \"@/m\";\nfunction k() -> int32 { return m::G; }\n";
        let md = markdown(s.hover_in(&uri, qualified, "m::G", 1, 3));
        assert!(md.contains("export const G: int32 = 1"), "the qualified spelling: {md}");
        assert!(md.contains(&format!("— {grid}:2")), "the qualified spelling: {md}");
    }
}

both_uri_shapes! {
    #[test]
    fn a_twice_bound_name_hovers_its_candidates() {
        // a file scope that binds a name TWICE by DISTINCT bindings is
        // refused by the compiler — hover LISTS every binding through
        // the candidates path, never a pick; definition stays silent
        let (mut s, _io) = rut_new::boot();
        let uri = rut_new::at("src/child/index.rut");
        let m = rut_new::at("src/m/index.rut");
        let alt = rut_new::at("src/alt/index.rut");
        s.index_file_at(&alt, "export function mk(n: int32) -> int32 { return n; }\n", Some("app"), "alt/index.rut");
        let src = "import { mk } from \"@/m\";\nimport { mk } from \"@/alt\";\nfunction k() -> int32 { return mk(41).bump(); }\n";
        let want = format!(
            "multiple definitions:\n- `export function mk(n: int32) -> Counter` — function — via `import {{ mk }} from \"@/m\"` — {m}:13\n- `export function mk(n: int32) -> int32` — function — via `import {{ mk }} from \"@/alt\"` — {alt}:1"
        );
        for (needle, occ, off) in [("mk(41)", 1, 0), ("{ mk }", 1, 2), ("{ mk }", 2, 2)] {
            let md = markdown(s.hover_in(&uri, src, needle, occ, off));
            let expected = if needle == "mk(41)" {
                want.clone()
            } else {
                format!("{want}\nimported from \"@/{}\"", if occ == 1 { "m" } else { "alt" })
            };
            assert_eq!(md, expected, "[{needle} #{occ}] the candidates: ");
        }
        // an own decl beside a leaf: the registry refuses the file —
        // the own decl first, then the leaf's row
        let src = "import { mk } from \"@/m\";\nfunction mk(n: int32) -> int32 { return n; }\nfunction k() -> int32 { return mk(41); }\n";
        let want = format!(
            "multiple definitions:\n- `function mk(n: int32) -> int32` — function — {uri}:2\n- `export function mk(n: int32) -> Counter` — function — via `import {{ mk }} from \"@/m\"` — {m}:13"
        );
        assert_eq!(markdown(s.hover_in(&uri, src, "mk(41)", 1, 0)), want);
        let leaf_want = format!("{want}\nimported from \"@/m\"");
        assert_eq!(markdown(s.hover_in(&uri, src, "{ mk }", 1, 2)), leaf_want, "the leaf too");
        // the decl SITE stays exact
        let md = markdown(s.hover_in(&uri, src, "function mk(", 1, 9));
        assert!(md.contains("function mk(n: int32) -> int32"), "the decl itself: {md}");
        assert!(!md.contains("multiple definitions"), "the decl site is no list: {md}");
}
}

both_uri_shapes! {
    #[test]
    fn a_twice_bound_type_or_let_hovers_its_candidates() {
        // the same law for a type and a module const
        let (mut s, _io) = rut_new::boot();
        let uri = rut_new::at("src/child/index.rut");
        let m = rut_new::at("src/m/index.rut");
        let alt = rut_new::at("src/alt/index.rut");
        s.index_file_at(&alt, "export struct Counter {\n    public n: int32;\n}\nexport const STEP: int32 = 3;\n", Some("app"), "alt/index.rut");
        let src = "import { Counter } from \"@/m\";\nimport { Counter } from \"@/alt\";\nfunction k(c: Counter) -> int32 { return c.bump(); }\n";
        let want = format!(
            "multiple definitions:\n- `export struct Counter` — struct — via `import {{ Counter }} from \"@/m\"` — {m}:7\n- `export struct Counter` — struct — via `import {{ Counter }} from \"@/alt\"` — {alt}:1"
        );
        assert_eq!(markdown(s.hover_in(&uri, src, "c: Counter", 1, 3)), want);
        let src = "import { STEP } from \"@/m\";\nimport { STEP } from \"@/alt\";\nfunction k() -> int32 { return STEP; }\n";
        let want = format!(
            "multiple definitions:\n- `export const STEP: int32 = 2;` — module const — via `import {{ STEP }} from \"@/m\"` — {m}:16\n- `export const STEP: int32 = 3;` — module const — via `import {{ STEP }} from \"@/alt\"` — {alt}:4"
        );
        assert_eq!(markdown(s.hover_in(&uri, src, "return STEP", 1, 7)), want);
}
}

both_uri_shapes! {
    #[test]
    fn a_local_from_a_twice_bound_callee_types_iff_the_world_holds_one_decl() {
        // the callee is twice-bound (two leaves of `mk` — the file the
        // compiler refuses): the local's type answers only when every
        // leaf reaches ONE declaration. Both leaves reach m's `mk` and
        // the world holds one: `Counter` (the hover and the hint ride
        // the same binding pass). A second `mk` decl in the world
        // (calc's math) is no pick's: no type, no inlay.
        let (mut s, _io) = rut_new::boot();
        let uri = rut_new::at("src/child/index.rut");
        let one = "import { mk } from \"@/m\";\nimport { mk } from \"@\";\nfunction k() -> int32 { let c = mk(41); return c.bump(); }\n";
        let md = markdown(s.hover_in(&uri, one, "let c = mk", 1, 4));
        assert!(md.contains("let c: Counter"), "the one-decl world types: {md}");
        let hs = s.inlay_all(&uri, one);
        assert!(
            hs.iter().any(|h| h["label"] == ": Counter"),
            "the hint rides the same type: {hs:?}"
        );
        // a second declaration of `mk` in the world: the twice-bound
        // callee never picks one
        let math = format!(
            "{}export function mk(n: int32) -> Calc {{ return Calc {{ d: n }}; }}\n",
            rut_new::CALC_MATH
        );
        s.index_file_at(&rut_new::calc("src/math/index.rut"), &math, Some("calc"), "math/index.rut");
        let two = "import { mk } from \"@/m\";\nimport { mk } from \"calc\";\nfunction k() -> int32 { let c = mk(41); return c.bump(); }\n";
        let md = markdown(s.hover_in(&uri, two, "let c = mk", 1, 4));
        assert!(!md.contains("let c:"), "two decls type nothing: {md}");
        let hs = s.inlay_all(&uri, two);
        assert!(hs.is_empty(), "and no hint: {hs:?}");
    }
}

both_uri_shapes! {
    #[test]
    fn members_answer_behind_a_twice_bound_annotation() {
        // the coinciding cell: the file binds `Counter` twice, both
        // leaves reach m's ONE struct — the annotation's candidates
        // are one declaration, so the member answers (hover, exactly
        // one definition hit, the completion row)
        let (mut s, _io) = rut_new::boot();
        let uri = rut_new::at("src/child/index.rut");
        let m = rut_new::at("src/m/index.rut");
        let src = "import { Counter } from \"@/m\";\nimport { Counter } from \"@\";\nfunction k(c: Counter) -> int32 { return c.bump(); }\n";
        let md = markdown(s.hover_in(&uri, src, "c.bump", 1, 2));
        assert!(md.contains("public function bump(self) -> int32"), "the member: {md}");
        let hits = s.def_in(&uri, src, "c.bump", 1, 2);
        assert_eq!(hits.len(), 1, "one target: {hits:?}");
        assert_eq!(hits[0]["uri"], m, "the declaring file: {hits:?}");
        let items = s.complete_at(&uri, src, "c.", 1);
        assert!(
            offers(&items, "bump"),
            "the completion row: {:?}",
            labels(&items)
        );
    }
}

both_uri_shapes! {
    #[test]
    fn two_own_decls_of_a_name_hover_both() {
        // decl + decl — "duplicate name `mk` — the fn already declares
        // it in this file": both decls are the candidates, each at its
        // own line (no `use` rode); the decl sites stay exact
        let (mut s, _io) = rut_new::boot();
        let uri = rut_new::at("src/child/index.rut");
        let src = "function mk(n: int32) -> int32 { return n; }\nstruct mk {\n    n: int32,\n}\nfunction k() -> int32 { return mk(41); }\n";
        let want = format!(
            "multiple definitions:\n- `struct mk` — struct — {uri}:2\n- `function mk(n: int32) -> int32` — function — {uri}:1"
        );
        assert_eq!(markdown(s.hover_in(&uri, src, "mk(41)", 1, 0)), want);
        let md = markdown(s.hover_in(&uri, src, "function mk(", 1, 9));
        assert!(md.contains("function mk(n: int32) -> int32"), "the fn's own site: {md}");
        assert!(!md.contains("multiple definitions"), "a decl site is no list: {md}");
        let md = markdown(s.hover_in(&uri, src, "struct mk", 1, 7));
        assert!(md.contains("struct mk {"), "the struct's own site: {md}");
        assert!(!md.contains("multiple definitions"), "a decl site is no list: {md}");
    }
}

both_uri_shapes! {
    #[test]
    fn a_module_leaf_use_hovers_the_module() {
        // a dep namespace import and its specifier: the namespace alias
        // renders its target, the specifier renders the target file
        let (mut s, _io) = rut_new::boot();
        let uri = rut_new::at("src/child/index.rut");
        let src = "import * as calc from \"calc\";\nfunction k() -> int32 { return calc::math::cmk(1).deg(); }\n";
        let md = markdown(s.hover_in(&uri, src, "import * as calc", 1, 13));
        assert!(md.contains("namespace calc — calc"), "{md}");
        let md = markdown(s.hover_in(&uri, src, "\"calc\"", 1, 1));
        assert!(md.contains("file module"), "{md}");
        assert!(md.contains(&format!("— {}:1", rut_new::calc("src/index.rut"))), "{md}");
        let md = markdown(s.hover_in(&uri, src, "calc::math::cmk", 1, 12));
        assert!(md.contains("export function cmk(d: int32) -> Calc"), "{md}");
}
}

both_uri_shapes! {
    #[test]
    fn two_lanes_mounting_one_file_never_double_a_binding() {
        // the extension mounts every workspace file TWICE — one entry
        // per file; a name bound once never hovers `multiple definitions`
        let (mut s, _io) = rut_new::boot();
        let uri = rut_new::at("src/child/index.rut");
        let src = "import * as m from \"@/m\";\nfunction k() -> int32 { return m::mk(41).bump(); }\n";
        let md = markdown(s.hover_in(&uri, src, "m::mk", 1, 3));
        assert!(md.contains("export function mk(n: int32) -> Counter"), "{md}");
        assert!(!md.contains("multiple definitions"), "{md}");
        let src = "import { LIMIT } from \"@\";\nfunction k() -> int32 { return LIMIT; }\n";
        let md = markdown(s.hover_in(&uri, src, "return LIMIT", 1, 7));
        assert!(md.contains("export const LIMIT: int32 = 7"), "{md}");
        let src = "function own() -> int32 { return 1; }\nfunction k() -> int32 { return own(); }\n";
        let md = markdown(s.hover_in(&uri, src, "return own", 1, 7));
        assert!(md.contains("function own() -> int32"), "{md}");
        assert!(md.contains(&format!("— {uri}:1")), "the live document's own row: {md}");
}
}

// ---- the struct callee's construction hints — none exist (the
//      call form is refused; hover answers the struct block alone) ----

both_uri_shapes! {
#[test]
fn a_braced_struct_callee_hover_appends_no_ctor_section() {
    // no call form exists (the mint died with the positional grammar;
    // v31 cut the designated ctor), so a braced struct's callee
    // (`Logger("hi")` — a checker error the not-callable lint names)
    // still hovers the struct block (primary), and NOTHING appends —
    // the struct's `new` member lives on the two-seg lane
    // (`Logger::new(..)`), never donated to the bare callee
    let mut s = S::boot();
    let src = "struct Logger {\n    msg: string;\n\n    public function new(msg: string) -> Self { return Self { msg: msg }; }\n    public function show(self) -> string { return self.msg; }\n}\noffer function main() -> nil {\n    let l = Logger::new(\"hello\");\n    let bad = Logger(\"hi\");\n}\n";
    let md = markdown(s.hover_in("file:///t/main.rut", src, "= Logger(", 1, 2));
    assert!(md.contains("struct Logger {"), "the struct block stays primary: {md}");
    assert!(!md.contains("constructor:"), "the ctor section is gone: {md}");
    assert!(!md.contains("newtype mint"), "no mint rides a struct: {md}");
}
}

both_uri_shapes! {
#[test]
fn a_no_ctor_struct_callee_hover_appends_nothing() {
    // a braced struct with no call form: the callee hover is the
    // struct block alone — no construction section exists to append
    let mut s = S::boot();
    let src = "struct Plain {\n    n: int32;\n}\noffer function main() -> nil {\n    let _p = Plain();\n}\n";
    let md = markdown(s.hover_in("file:///t/main.rut", src, "= Plain(", 1, 2));
    assert!(md.contains("struct Plain {"), "{md}");
    assert!(!md.contains("constructor:"), "no ctor, no section: {md}");
}
}

both_uri_shapes! {
#[test]
fn an_argument_path_hovers_the_binding_never_the_ctor() {
    // the identity discriminator: an ARGUMENT path shares the parent
    // CallNode but is not the callee slot — `Logger::new(msg)`'s `msg`
    // answers the binding hover, and a CAPITALIZED argument (`show
    // (Logger)`) still answers the bare struct block, never a
    // construction section
    let mut s = S::boot();
    let src = "struct Logger {\n    msg: string;\n\n    public function new(msg: string) -> Self { return Self { msg: msg }; }\n    public function show(self) -> string { return self.msg; }\n}\nfunction use_it(msg: string) -> string {\n    let l = Logger::new(msg);\n    return l.show();\n}\nfunction take_val(v: Logger) -> string {\n    return v.msg;\n}\nfunction show(v: Logger) -> string {\n    return v.msg;\n}\noffer function main() -> nil {\n    let l = Logger::new(\"hi\");\n    let _a = show(Logger);\n}\n";
    let md = markdown(s.hover_in("file:///t/main.rut", src, "= Logger::new(msg)", 1, 15));
    assert!(md.contains("msg: string"), "{md}");
    assert!(md.contains("parameter"), "{md}");
    assert!(!md.contains("constructor:"), "{md}");
    // a capitalized ARGUMENT path: the same parent CallNode, the
    // callee slot's identity is the discriminator
    let md = markdown(s.hover_in("file:///t/main.rut", src, "= show(Logger)", 1, 7));
    assert!(md.contains("struct Logger {"), "{md}");
    assert!(!md.contains("constructor:"), "an argument never triggers: {md}");
}
}

both_uri_shapes! {
#[test]
fn a_type_position_and_the_decl_site_carry_no_ctor_section() {
    // type positions (`l: Logger`) and decl sites answer exactly as
    // before — a construction section rides the CALLEE position only
    let mut s = S::boot();
    let src = "struct Logger {\n    msg: string;\n\n    public function new(msg: string) -> Self { return Self { msg: msg }; }\n}\nfunction take(l: Logger) -> string {\n    return l.msg;\n}\n";
    let md = markdown(s.hover_in("file:///t/main.rut", src, "l: Logger", 1, 4));
    assert!(md.contains("struct Logger {"), "{md}");
    assert!(!md.contains("constructor:"), "a type position appends nothing: {md}");
    let md = markdown(s.hover_in("file:///t/main.rut", src, "struct Logger", 1, 7));
    assert!(md.contains("struct Logger {"), "{md}");
    assert!(!md.contains("constructor:"), "the decl site appends nothing: {md}");
}
}

both_uri_shapes! {
#[test]
fn a_member_call_tail_hovers_the_method_unchanged() {
    // `Logger::new(..)`'s tail resolves through the member law → the
    // method's verbatim render — no ctor section appends there
    let mut s = S::boot();
    let src = "struct Logger {\n    msg: string;\n\n    public function new(msg: string) -> Self { return Self { msg: msg }; }\n}\noffer function main() -> nil {\n    let l = Logger::new(\"hi\");\n}\n";
    let md = markdown(s.hover_in("file:///t/main.rut", src, "Logger::new", 1, 10));
    assert!(md.contains("public function new(msg: string) -> Self"), "{md}");
    assert!(md.contains("in `Logger`"), "{md}");
    assert!(
        !md.contains("constructor:"),
        "the tail is a member answer, no section: {md}"
    );
}
}

both_uri_shapes! {
#[test]
fn the_self_lanes_carry_no_ctor_section() {
    // the `Self { .. }` record-literal head and the `-> Self` type slot
    // render the enclosing type, unchanged — no ctor section
    let mut s = S::boot();
    let src = "struct Logger {\n    msg: string;\n\n    public function new(msg: string) -> Self { return Self { msg: msg }; }\n}\noffer function main() -> nil {\n    let l = Logger::new(\"hi\");\n}\n";
    let md = markdown(s.hover_in("file:///t/main.rut", src, "return Self", 1, 7));
    assert!(md.contains("struct Logger {"), "{md}");
    assert!(!md.contains("constructor:"), "the Self lane appends nothing: {md}");
    let md = markdown(s.hover_in("file:///t/main.rut", src, ") -> Self {", 1, 5));
    assert!(md.contains("struct Logger {"), "{md}");
    assert!(!md.contains("constructor:"), "the SelfTy lane appends nothing: {md}");
}
}

both_uri_shapes! {
#[test]
fn a_foreign_struct_donates_nothing_to_the_files_own_braced_struct() {
    // P4 — the file's OWN braced `struct Logger` beside a mounted
    // foreign `Logger`: the compiler refuses the call ("`Logger` is
    // not callable") — the foreign struct must not donate its fields
    let mut s = S::boot();
    s.index_file(
        "file:///ws/aaa.rut",
        "export struct Logger {\n inner: int32;\n}\n",
    );
    let src = "struct Logger {\n    msg: string;\n}\noffer function main() -> nil {\n    let l = Logger(\"x\");\n}\n";
    let md = markdown(s.hover_in("file:///t/main.rut", src, "= Logger(", 1, 2));
    assert!(md.contains("msg: string"), "the file's own struct block: {md}");
    assert!(!md.contains("inner: int32"), "never the foreign field: {md}");
}
}

both_uri_shapes! {
#[test]
fn an_unbound_struct_name_hovers_nothing() {
    // P2's hover half — an unbound capitalized name that is a struct
    // elsewhere answers nothing (the file scope's law)
    let mut s = S::boot();
    s.index_file(
        "file:///ws/aaa.rut",
        "export struct Widget {\n inner: int32;\n}\n",
    );
    let src = "offer function main() -> nil {\n    let w = Widget(1);\n}\n";
    let h = s.hover_in("file:///t/main.rut", src, "= Widget(", 1, 2);
    assert!(no_hover(&h), "{h}");
}
}

both_uri_shapes! {
#[test]
fn an_ambiguous_own_struct_lists_candidates_with_no_section() {
    // D's hover half — two own `struct Logger` decls (the one-name law
    // refuses; a mid-edit state): hover lists the candidates, never a
    // pick
    let mut s = S::boot();
    let src = "struct Logger {\n    n: int32;\n}\nstruct Logger {\n    s: string;\n}\noffer function main() -> nil {\n    let l = Logger(1);\n}\n";
    let md = markdown(s.hover_in("file:///t/main.rut", src, "= Logger(", 1, 2));
    assert!(md.contains("multiple definitions"), "{md}");
}
}

#[test]
fn qualified_tail_caret_past_the_name_still_answers_the_member() {
    // END-OF-NAME CARET (Act 4 review): the caret one byte past a
    // qualified tail's last character — `Color::Red|` — rides the
    // tail: hover renders the enum (the member's own block), and the
    // references count the declaring ident beside the use site. The
    // base probe answered null/[] there (definition's cell of this
    // shape is pinned by
    // `definition_at_a_tail_s_end_byte_still_rides_the_tail`).
    let mut s = S::boot();
    let uri = "file:///t/main.rut";
    let src =
        "enum Color { Red, Green }\noffer function main() -> nil {\n    let c = Color::Red;\n}\n";
    s.analyze(uri, src);
    // the caret past the tail `Red` (the `;` that follows)
    let (l, c) = S::pos_at_byte(src, byte_of(src, "Color::Red", 1) + 10);
    let md = markdown(s.hover_pos(uri, l, c));
    assert!(md.contains("enum Color { Red, Green }"), "{md}");
    let refs = s.refs_pos(uri, (l, c), true);
    assert_eq!(refs.len(), 2, "{refs:?}");
    assert_eq!(pos_pair(&refs[0]["range"]["start"]), (0, 13), "{refs:?}");
    assert_eq!(pos_pair(&refs[1]["range"]["start"]), (2, 19), "{refs:?}");
}

// ---- phase 6 task A: one declaration or nothing (F40, F59) ----

both_uri_shapes! {
#[test]
    fn a_deps_module_const_crosses_no_package_in_hover() {
    // the dep namespace import exposes the nested module's exported
    // const and fn; the direct root import has no such leaf
    let (mut s, _io) = rut_new::boot();
    let uri = rut_new::at("src/child/index.rut");
    let direct = "import { CPI } from \"calc\";\nfunction k() -> float64 { return CPI; }\n";
    let h = s.hover_in(&uri, direct, "CPI", 2, 0);
    assert!(no_hover(&h), "a root leaf import of a nested const is refused: {h}");
    let md = markdown(s.hover_in(
        &uri,
        "import * as calc from \"calc\";\nfunction k() -> int32 { return calc::math::cmk(1).deg(); }\n",
        "calc::math::cmk",
        1,
        12,
    ));
    assert!(md.contains("export function cmk(d: int32) -> Calc"), "{md}");
}
}

#[test]
fn hover_on_an_impl_clause_interface_resolves() {
    // the clause is a naming position: hover on its interface finds the
    // interface declaration, and the head's verbatim slice carries the
    // clause (the span law's `body_span` cut still starts at `{`)
    let mut s = S::boot();
    let src = "\
// a drawable contract
interface Shape {
    function area(self) -> float64;
}
struct P implement Shape {
    x: float64;
    public function area(self) -> float64 { return self.x; }
}
offer function main() -> nil { let p: P = nil; }
";
    // the second `Shape` occurrence is the clause use
    let md = markdown(s.hover_at("file:///t/impl-hov.rut", src, "Shape", 2));
    assert!(md.contains("interface Shape {"), "{md}");
    assert!(md.contains("a drawable contract"), "{md}");
    // the struct head renders the clause verbatim
    let md = markdown(s.hover_at("file:///t/impl-hov.rut", src, "P", 1));
    assert!(md.contains("struct P implement Shape {"), "{md}");
}

#[test]
fn initializer_lambdas_bind_their_params_and_locals() {
    // the module-const lambda and the struct-field initializer lambda
    // are walked alike: each body's names resolve to ITS OWN rows
    let mut s = S::boot();
    let src = "const f = function (p: int32) -> int32 { let q = p; return q; };\n\nstruct S {\n    public g: function(int32) -> int32 = function (a: int32) -> int32 {\n        let b = a;\n        return b;\n    };\n}\n";
    let uri = "file:///t/hov.rut";
    // the const lambda's local and param
    let md = markdown(s.hover_in(uri, src, "let q = p", 1, 8));
    assert!(md.contains("p: int32"), "the lambda param: {md}");
    assert!(md.contains("parameter"), "{md}");
    let md = markdown(s.hover_in(uri, src, "return q", 1, 7));
    assert!(md.contains("let q: int32"), "the const lambda local: {md}");
    // the field initializer lambda's own param and local
    let md = markdown(s.hover_in(uri, src, "let b = a", 1, 8));
    assert!(md.contains("a: int32"), "the field lambda param: {md}");
    let md = markdown(s.hover_in(uri, src, "return b", 1, 7));
    assert!(md.contains("let b: int32"), "the field lambda local: {md}");
}

#[test]
fn a_parameter_declaration_hovers_itself() {
    // the param's own declaring ident IS its declaration — the row's
    // decl target resolves to the param, not to nothing
    let mut s = S::boot();
    let src = "function go(p: int32) -> int32 {\n    let q = p;\n    q\n}\n";
    let md = markdown(s.hover_in("file:///t/hov.rut", src, "go(p: int32", 1, 3));
    assert!(md.contains("p: int32"), "the param at its own decl: {md}");
    assert!(md.contains("parameter"), "{md}");
}

#[test]
fn a_failed_init_let_hover_shows_the_written_annotation() {
    // the typed twin of the failed-init rung: the kept `int32`
    // annotation rides the row verbatim
    let mut s = S::boot();
    let src = "function f() -> nil { let x: int32 = ; return x; }\n";
    let md = markdown(s.hover_in("file:///t/hov.rut", src, "return x", 1, 7));
    assert!(md.contains("let x: int32"), "the kept annotation: {md}");
}

#[test]
fn a_failed_let_init_resolves_to_the_row_at_a_use() {
    // the untyped twin of the failed-init rung: the row exists and
    // resolves — the use after the broken initializer jumps/hovers to
    // it (the decl name itself sits under the rung's recovery fence,
    // so the fence owns the answer there)
    let mut s = S::boot();
    let src = "function f() -> nil { let x = ; return x; }\n";
    let md = markdown(s.hover_in("file:///t/hov.rut", src, "return x", 1, 7));
    assert!(md.contains("let x"), "the broken-let row resolves: {md}");
}

#[test]
fn deeply_nested_lambdas_resolve_the_innermost_row() {
    // 16 nested initializer lambdas — the locals walk reads every
    // level (no depth truncation): the innermost local resolves
    let mut s = S::boot();
    let n = 16usize;
    let mut body = format!("l{}", n - 1);
    for i in (0..n).rev() {
        body = if i + 1 == n {
            format!("function (p{i}: int32) -> int32 {{\n    let l{i} = p{i};\n    {body}\n}}")
        } else {
            format!(
                "function (p{i}: int32) -> int32 {{\n    let l{i} = p{i};\n    let next{i} = {body};\n    l{i}\n}}"
            )
        };
    }
    let src = format!("const f = {body};\n");
    let md = markdown(s.hover_in("file:///t/hov.rut", &src, "l15", 2, 0));
    assert!(md.contains("let l15: int32"), "the innermost local: {md}");
}
