//! Inlay hints' gate — TYPE hints on unannotated bindings and
//! PARAMETER hints at exact-arity call sites, through the `inlay`
//! envelope (full LSP values: position, label, kind, tooltip). Pins:
//! the hover-consistency law (one source), the never-wrong guards
//! (arity mismatch, ambiguity), and the viewport
//! range filter.

mod common;

use common::*;
use serde_json::Value;

/// the hint's label string
fn label(h: &Value) -> &str {
    h["label"].as_str().expect("a string label")
}

/// the hint's tooltip markdown
fn tooltip(h: &Value) -> &str {
    h["tooltip"]["value"].as_str().expect("a markdown tooltip")
}

fn labels(hs: &[Value]) -> Vec<&str> {
    hs.iter().map(label).collect()
}

/// (line, character) where the `occ`-th needle's ident ENDS — where a
/// TYPE hint hangs
fn end_of(src: &str, needle: &str, occ: usize) -> Value {
    let (l, c) = pos_after(src, needle, occ);
    serde_json::json!({ "line": l, "character": c })
}

fn pos(h: &Value) -> Value {
    h["position"].clone()
}

#[test]
fn unannotated_let_gets_a_type_hint() {
    let mut s = S::boot();
    let src = "struct Circle {\n    r: float64;\n}\nfunction go() -> float64 {\n    let c = Circle::new(1.0);\n    return c.r;\n}\n";
    let uri = "file:///t/main.rut";
    let hs = s.inlay_all(uri, src);
    assert_eq!(hs.len(), 1, "{hs:?}");
    assert_eq!(label(&hs[0]), ": Circle");
    assert_eq!(hs[0]["kind"], 1, "TYPE kind: {}", hs[0]);
    // right after the declaring ident: `let c⌊: Circle⌋ = ..`
    assert_eq!(pos(&hs[0]), end_of(src, "let c", 1), "{}", hs[0]);
    // the tooltip IS the hover markdown
    assert!(
        tooltip(&hs[0]).contains("let c: Circle"),
        "{:?}",
        tooltip(&hs[0])
    );
    assert!(
        tooltip(&hs[0]).contains("type inferred"),
        "{:?}",
        tooltip(&hs[0])
    );
}

#[test]
fn annotated_lets_are_never_restated() {
    let mut s = S::boot();
    let src = "struct Circle {\n    r: float64;\n}\nfunction go() -> nil {\n    let c: Circle = Circle::new(1.0);\n}\n";
    assert!(s.inlay_all("file:///t/main.rut", src).is_empty());
}

#[test]
fn inference_miss_stays_silent() {
    let mut s = S::boot();
    let src = "offer function main() -> nil {\n    let x = mystery();\n}\n";
    assert!(s.inlay_all("file:///t/main.rut", src).is_empty());
}

#[test]
fn for_of_and_for_c_vars_get_hints() {
    let mut s = S::boot();
    let src = "struct Point {\n    public x: float64;\n}\nfunction sum(points: [Point]) -> float64 {\n    let total = 0.0;\n    for (let p of points) {\n        total += p.x;\n    }\n    for (let i = 0; i < 3; i += 1) {\n        total += total;\n    }\n    return total;\n}\n";
    let hs = s.inlay_all("file:///t/main.rut", src);
    // the float default types `total`, the [Point] element types `p`,
    // the literal default types `i`
    assert_eq!(labels(&hs), [": float32", ": Point", ": int32"], "{hs:?}");
    assert_eq!(pos(&hs[1]), end_of(src, "for (let p", 1), "{}", hs[1]);
    assert_eq!(hs[1]["kind"], 1, "TYPE kind: {}", hs[1]);
    assert!(
        tooltip(&hs[1]).contains("p: Point"),
        "{:?}",
        tooltip(&hs[1])
    );
    assert!(
        tooltip(&hs[1]).contains("loop variable"),
        "{:?}",
        tooltip(&hs[1])
    );
}

#[test]
fn for_of_var_reads_price_the_element_downstream() {
    // the loop var's READ prices the iterated element now (the row
    // pricer is one home) — `p.x`'s receiver prices Point, the field
    // read prices float64, so `v` gets its hint
    let mut s = S::boot();
    let src = "struct Point {\n    public x: float64;\n}\nfunction sum(points: [Point]) -> float64 {\n    for (let p of points) {\n        let v = p.x;\n        return v;\n    }\n    return 0.0;\n}\n";
    let hs = s.inlay_all("file:///t/main.rut", src);
    assert_eq!(labels(&hs), [": Point", ": float64"], "{hs:?}");
}

#[test]
fn hint_and_hover_agree_on_the_type_text() {
    // the consistency law: the hint's type is the hover's type — one
    // source (the binding pass), defaults included
    let mut s = S::boot();
    let src = "struct Circle {\n    r: float64;\n}\nfunction go() -> float64 {\n    let c = Circle::new(1.0);\n    return c.r;\n}\n";
    let uri = "file:///t/main.rut";
    let hs = s.inlay_all(uri, src);
    assert_eq!(hs.len(), 1);
    let md = markdown(s.hover_in(uri, src, "let c", 1, 4));
    assert!(md.contains("let c: Circle"), "{md}");
    let hover_ty = md
        .split("let c: ")
        .nth(1)
        .unwrap()
        .split('\n')
        .next()
        .unwrap();
    assert_eq!(label(&hs[0]), format!(": {hover_ty}"));
}

#[test]
fn module_const_gets_a_hint_at_its_decl() {
    let mut s = S::boot();
    let src = "const TOTAL = 41;\nfunction bump() -> int32 {\n    return TOTAL + 1;\n}\n";
    let uri = "file:///t/main.rut";
    let hs = s.inlay_all(uri, src);
    assert_eq!(hs.len(), 1, "{hs:?}");
    assert_eq!(label(&hs[0]), ": int32");
    assert_eq!(pos(&hs[0]), end_of(src, "const TOTAL", 1));
    assert!(
        tooltip(&hs[0]).contains("const TOTAL = 41;"),
        "{:?}",
        tooltip(&hs[0])
    );
    // an annotated module const restates nothing
    let src = "const TOTAL: int32 = 41;\nfunction bump() -> int32 {\n    return TOTAL + 1;\n}\n";
    assert!(s.inlay_all(uri, src).is_empty());
}

#[test]
fn negated_float_module_const_gets_an_f64_hint() {
    let mut s = S::boot();
    let src = "const N = -2.5;\nfunction f() -> float64 { return N; }\n";
    let hs = s.inlay_all("file:///t/main.rut", src);
    assert_eq!(hs.len(), 1, "{hs:?}");
    assert_eq!(label(&hs[0]), ": float64");
}

#[test]
fn destructured_literal_tuple_hints_each_name() {
    let mut s = S::boot();
    let src = "function go() -> float64 {\n    let (a, b) = (1, 2.0);\n    return b;\n}\n";
    let hs = s.inlay_all("file:///t/main.rut", src);
    assert_eq!(labels(&hs), [": int32", ": float32"], "{hs:?}");
    assert_eq!(pos(&hs[0]), end_of(src, "(a", 1));
    // the second hint hangs at the end of the `b` ident
    let (bl, bc) = pos_of(src, "b)", 1);
    assert_eq!(
        pos(&hs[1]),
        serde_json::json!({ "line": bl, "character": bc + 1 })
    );
}

#[test]
fn destructured_rows_split_the_init_s_tuple_type() {
    // a NON-literal init answers through its inferred tuple TYPE —
    // the fn's written ret — and the whole tuple never prices a row:
    // an arity overflow, a non-tuple init, and a literal overflow all
    // stay silent (never wrong text)
    let mut s = S::boot();
    let src = "function pair() -> (int32, string) {\n    return (1, \"x\");\n}\noffer function main() -> nil {\n    let (n, w) = pair();\n    let (a, b, c) = pair();\n    let (p, q, r) = (1, 2.0);\n    let (x, y) = 5;\n}\n";
    let hs = s.inlay_all("file:///t/main.rut", src);
    assert_eq!(
        labels(&hs),
        [
            ": int32",
            ": string",
            ": int32",
            ": string",
            ": int32",
            ": float32"
        ],
        "{hs:?}"
    );
}

#[test]
fn tuple_types_render_no_empty_hints() {
    // a tuple ret used to render empty (`ty_src` lacked the arm),
    // which leaked a bare `: ` hint — now the type renders as
    // written, in the hint AND the hover (one source)
    let mut s = S::boot();
    let src = "function parse(s: string) -> (opaque, string) {\n    return (opaque(s), \"\");\n}\noffer function main() -> string {\n    let v = parse(\"x\");\n    return \"\";\n}\n";
    let uri = "file:///t/main.rut";
    let hs = s.inlay_all(uri, src);
    // the type hint renders the tuple as written, and the call site's
    // param hint rides along
    assert_eq!(labels(&hs), [": (opaque, string)", "s:"], "{hs:?}");
    // ...and the hover shows the same text (the consistency law)
    let md = markdown(s.hover_in(uri, src, "let v", 1, 4));
    assert!(md.contains("let v: (opaque, string)"), "{md}");
}

// ---- generic args render verbatim ----

#[test]
fn generic_constructor_hints_the_full_type() {
    // the args are the OWNING doc's source text (the span join): the
    // constructor call's generic args — `Pair::<int32, int32>::new(1)` —
    // carry `Pair<int32, int32>` whole in the hint AND the hover binding
    // line
    let mut s = S::boot();
    let src = "struct Pair<A, B> { a: A;\n    public function new(a: A) -> Self { return Self { a: a }; }\n}\nfunction go() -> int32 {\n    let p = Pair::<int32, int32>::new(1);\n    return 1;\n}\n";
    let uri = "file:///t/main.rut";
    let hs = s.inlay_all(uri, src);
    assert!(labels(&hs).contains(&": Pair<int32, int32>"), "{hs:?}");
    // the hover binding line rides the same `binding_ty` — one source
    let md = markdown(s.hover_in(uri, src, "let p", 1, 4));
    assert!(md.contains("let p: Pair<int32, int32>"), "{md}");
}

#[test]
fn nested_generic_args_render_verbatim() {
    // `Pair::<[string], int32>::new(["x"])` — the arg's span covers the whole
    // `[string]` slice, so nesting renders by construction (no
    // normalization, no stringifier)
    let mut s = S::boot();
    let src = "struct Pair<A, B> { a: A;\n    public function new(a: A) -> Self { return Self { a: a }; }\n}\nfunction go() -> int32 {\n    let p = Pair::<[string], int32>::new([\"x\"]);\n    return 1;\n}\n";
    let uri = "file:///t/main.rut";
    let hs = s.inlay_all(uri, src);
    assert!(labels(&hs).contains(&": Pair<[string], int32>"), "{hs:?}");
}

#[test]
fn generic_new_call_renders_its_args() {
    // `Map::<int32, string>::new(..)` — the parser's PathGen staging records
    // the args on the HEAD seg; the two-seg arm renders them
    let mut s = S::boot();
    let src = "struct Map<K, V> {\n    n: K;\n}\nfunction go() -> int32 {\n    let m = Map::<int32, string>::new(1);\n    return m.n;\n}\n";
    let uri = "file:///t/main.rut";
    let hs = s.inlay_all(uri, src);
    assert_eq!(labels(&hs), [": Map<int32, string>"], "{hs:?}");
    let md = markdown(s.hover_in(uri, src, "let m", 1, 4));
    assert!(md.contains("let m: Map<int32, string>"), "{md}");
}

#[test]
fn a_struct_callee_types_nothing() {
    // no call form exists (the newtype mint died with the positional
    // grammar; v31 retired the `[constructor]` designation), so a
    // capitalized callee is a miss — no binding hint, never a wrong one
    let mut s = S::boot();
    let src =
        "struct Wrap { n: int32; }\nfunction go() -> int32 {\n    let log = Wrap(7);\n    return 1;\n}\n";
    let uri = "file:///t/main.rut";
    let hs = s.inlay_all(uri, src);
    assert!(labels(&hs).is_empty(), "{hs:?}");
}

// ---- the Future family ----

#[test]
fn await_unwraps_a_future_method_ret() {
    // the repro: `const b = await resp.body();` — the impl method
    // answers `Future<bytes>`, the await unwraps to `bytes` (one
    // source: the hint's label is the hover's binding line)
    let mut s = S::boot();
    let src = "struct Client {\nn: int32;\n\npublic function send(self) -> Future<Response> { return nil; }\n}\n               struct Response {\nn: int32;\n\npublic function body(self) -> Future<bytes> { return nil; }\n}\n               async function work(r: Client) -> bytes {\n    const resp: Response = await r.send();\n    const b = await resp.body();\n    return b;\n}\n";
    let uri = "file:///t/main.rut";
    let hs = s.inlay_all(uri, src);
    assert_eq!(labels(&hs), [": bytes"], "{hs:?}");
    assert_eq!(pos(&hs[0]), end_of(src, "const b", 1), "{}", hs[0]);
    assert!(
        tooltip(&hs[0]).contains("const b: bytes"),
        "{:?}",
        tooltip(&hs[0])
    );
    assert!(
        tooltip(&hs[0]).contains("type inferred"),
        "{:?}",
        tooltip(&hs[0])
    );
}

#[test]
fn nested_future_generics_unwrap_to_the_inner_text() {
    // `Future<[string]>` → `[string]` — the depth-aware first-argument
    // cut keeps nesting whole
    let mut s = S::boot();
    let src = "struct Buf {\nn: int32;\n\npublic function lines(self) -> Future<[string]> { return nil; }\n}\n\
               function go(b: Buf) -> nil {\n    const ls = await b.lines();\n}\n";
    let hs = s.inlay_all("file:///t/main.rut", src);
    assert_eq!(labels(&hs), [": [string]"], "{hs:?}");
}

#[test]
fn non_future_await_stays_silent() {
    // the unwrap is strict: `await` on a non-Future is a miss, never
    // a wrong type
    let mut s = S::boot();
    let src =
        "function n() -> int32 { return 1; }\noffer function main() -> nil {\n    const x = await n();\n}\n";
    let hs = s.inlay_all("file:///t/main.rut", src);
    assert!(hs.is_empty(), "{:?}", labels(&hs));
}

#[test]
fn awaiting_an_optional_future_stays_silent() {
    // strictness: the head is read WITHOUT the `?` peel — the engine
    // rejects awaiting an optional future, so `?Future<..>` misses
    let mut s = S::boot();
    let src = "function f() -> ?Future<int32> { return nil; }\noffer function main() -> nil {\n    const g = f();\n    const x = await g;\n}\n";
    let hs = s.inlay_all("file:///t/main.rut", src);
    // the operand itself still types; only the await stays silent
    assert_eq!(labels(&hs), [": ?Future<int32>"], "{hs:?}");
}

#[test]
fn an_async_fn_call_types_future_and_awaits_to_the_ret() {
    // the engine's sugar law: a call to an `async` fn answers
    // `Future<R>` even unawaited (the engine value is the frame)
    let mut s = S::boot();
    let src = "async function get() -> int32 { return 1; }\noffer function main() -> nil {\n    const v = await get();\n    const f = get();\n}\n";
    let hs = s.inlay_all("file:///t/main.rut", src);
    assert_eq!(labels(&hs), [": int32", ": Future<int32>"], "{hs:?}");
}

#[test]
fn unwritten_async_ret_answers_future_nil() {
    // the engine's ret default: an unwritten async ret means `nil`,
    // so the call answers `Future<nil>` (the bare written ret used to
    // leak `: nil`)
    let mut s = S::boot();
    let src = "async function job() { }\noffer function main() -> nil {\n    const f = job();\n}\n";
    let hs = s.inlay_all("file:///t/main.rut", src);
    assert_eq!(labels(&hs), [": Future<nil>"], "{hs:?}");
}

#[test]
fn an_async_block_types_its_returns_and_the_awaits_chain() {
    // the engine's founds law: the answer is the body's valued return
    // (`return 5;` — no tail), wrapped `Future<int32>`; the chained
    // await unwraps it
    let mut s = S::boot();
    let src =
        "offer function main() -> nil {\n    const f = async { return 5; };\n    const b = await f;\n}\n";
    let uri = "file:///t/main.rut";
    let hs = s.inlay_all(uri, src);
    assert_eq!(labels(&hs), [": Future<int32>", ": int32"], "{hs:?}");
    // the hover counterpart rides the same binding_ty — one source
    let md = markdown(s.hover_in(uri, src, "const b = await", 1, 6));
    assert!(md.contains("const b: int32"), "{md}");
}

#[test]
fn a_tail_only_async_block_answers_future_nil() {
    // the compiler compiles the block's tail and DISCARDS it (no
    // answer-field write): `async { 5 }` answers `Future<nil>`
    // exactly like the engine — never the tail's type — and the
    // chained await answers that nil honestly
    let mut s = S::boot();
    let src =
        "offer function main() -> nil {\n    const f = async { 5 };\n    const b = await f;\n}\n";
    let hs = s.inlay_all("file:///t/main.rut", src);
    assert_eq!(labels(&hs), [": Future<nil>", ": nil"], "{hs:?}");
}

#[test]
fn await_through_a_local_unwraps() {
    let mut s = S::boot();
    let src = "struct Response {\nn: int32;\n\npublic function body(self) -> Future<bytes> { return nil; }\n}\n\
               function go(r: Response) -> nil {\n    const fut = r.body();\n    const b = await fut;\n}\n";
    let hs = s.inlay_all("file:///t/main.rut", src);
    assert_eq!(labels(&hs), [": Future<bytes>", ": bytes"], "{hs:?}");
}

#[test]
fn spelled_call_site_generics_substitute() {
    // `make::<int32>()` names `T := int32` — the ret prices under the map,
    // the async wrap rides after (`Future<int32>` → await → `int32`)
    let mut s = S::boot();
    let src = "async function make<T>() -> T { return nil; }\noffer function main() -> nil {\n    const v = await make::<int32>();\n}\n";
    let hs = s.inlay_all("file:///t/main.rut", src);
    assert_eq!(labels(&hs), [": int32"], "{hs:?}");
}

#[test]
fn argument_driven_substitution_matches_structurally() {
    // `sleep_like()` infers `Future<string>`; the declared `Future<T>`
    // param matches it — heads equal, generic arity equal — binding
    // `T := string`; the ret prices to the arg's element text
    let mut s = S::boot();
    let src = "async function sleep_like() -> string { return \"\"; }\n\
               async function drive<T>(f: Future<T>) -> T { return await f; }\n\
               offer function main() -> nil {\n    const s = await drive(sleep_like());\n}\n";
    let hs = s.inlay_all("file:///t/main.rut", src);
    // the substituted ret (`: string`) plus the call's own param hint
    // (`f:`) — the arity match rides along
    assert_eq!(labels(&hs), [": string", "f:"], "{hs:?}");
}

#[test]
fn residual_type_vars_stay_silent() {
    // the never-wrong law, enforced: an unsolvable generic ret is
    // silence — the old leak rendered `: T`
    let mut s = S::boot();
    let src =
        "function lazy<T>() -> T { return nil; }\noffer function main() -> nil {\n    const v = lazy();\n}\n";
    let hs = s.inlay_all("file:///t/main.rut", src);
    assert!(hs.is_empty(), "{:?}", labels(&hs));
}

#[test]
fn host_async_fn_types_future_and_awaits() {
    // a host row's written ret IS the crossing's contract —
    // `probe(x)` answers `Future<bytes>`, `await probe(x)` answers
    // `bytes`
    let mut s = S::boot();
    s.index_file(
        "file:///t/host/src/index.rut",
        "export host async function probe(r: opaque) -> bytes;\n",
    );
    let src = "function go() -> nil {\n    const p = probe(opaque(0));\n    const b = await probe(opaque(0));\n}\n";
    let hs = s.inlay_all("file:///t/main.rut", src);
    // the type texts, plus each call's own `r:` param hint (the
    // host row records its params; the arity match rides along)
    assert_eq!(
        labels(&hs),
        [": Future<bytes>", "r:", ": bytes", "r:"],
        "{hs:?}"
    );
}

// ---- PARAMETER hints ----

#[test]
fn param_hints_at_a_free_call() {
    let mut s = S::boot();
    let src = "function hex_val(c: string, k: int32) -> int32 {\n    return k;\n}\noffer function main() -> int32 {\n    return hex_val(\"a\", 2);\n}\n";
    let hs = s.inlay_all("file:///t/main.rut", src);
    assert_eq!(labels(&hs), ["c:", "k:"], "{hs:?}");
    assert_eq!(hs[0]["kind"], 2, "PARAMETER kind: {}", hs[0]);
    // each hint sits at the arg's first byte
    assert_eq!(pos(&hs[0]), pos_json(src, "\"a\"", 1), "{}", hs[0]);
    assert_eq!(pos(&hs[1]), pos_json(src, "2);", 1), "{}", hs[1]);
}

/// (line, character) as a JSON position — the arg-start asserts
fn pos_json(src: &str, needle: &str, occ: usize) -> Value {
    let (l, c) = pos_of(src, needle, occ);
    serde_json::json!({ "line": l, "character": c })
}

#[test]
fn param_hints_at_a_method_call_skip_self() {
    let mut s = S::boot();
    let src = "struct Circle {\n    r: float64;\n\n    function grown(self, k: float64) -> Circle { return self; }\n}\nfunction go() -> Circle {\n    let c = Circle::new(1.0);\n    return c.grown(2.0);\n}\n";
    let hs = s.inlay_all("file:///t/main.rut", src);
    // the let's TYPE hint + the call's PARAMETER hint (`self` never
    // surfaces — `new` has no recorded impl fn here, `grown` does)
    assert_eq!(labels(&hs), [": Circle", "k:"], "{hs:?}");
    assert_eq!(pos(&hs[1]), pos_json(src, "2.0)", 1), "{}", hs[1]);
}

#[test]
fn a_member_value_call_labels_the_params_after_the_receiver() {
    // `Bar::g(recv, args…)` — the receiver slot takes no hint; the
    // declared names label the rest positionally
    let mut s = S::boot();
    let src = "struct Bar {\n    n: int32;\n\n    public function g(self, x: string) -> int32 { return self.n; }\n}\nfunction go(b: Bar) -> int32 {\n    return Bar::g(b, \"ab\");\n}\n";
    let hs = s.inlay_all("file:///t/main.rut", src);
    assert_eq!(labels(&hs), ["x:"], "{hs:?}");
    assert_eq!(pos(&hs[0]), pos_json(src, "\"ab\"", 1), "{}", hs[0]);
    // a struct method's value has no receiver slot: its first param
    // labels the first argument
    let src = "struct Bar {\n    n: int32;\n\n    public function mk(n: int32) -> Self { return Self { n: n }; }\n    public function g(self, x: string) -> int32 { return self.n; }\n}\nfunction go() -> nil {\n    let b = Bar::mk(1);\n}\n";
    let hs = s.inlay_all("file:///t/main.rut", src);
    assert_eq!(labels(&hs), [": Bar", "n:"], "{hs:?}");
    assert_eq!(pos(&hs[1]), pos_json(src, "1);", 1), "{}", hs[1]);
    // a partial call is short one arg for the receiver-inclusive
    // arity: no labels, never wrong ones
    let src = "struct Bar {\n    n: int32;\n\n    public function g(self, x: string) -> int32 { return self.n; }\n}\nfunction go(b: Bar) -> nil {\n    Bar::g(b);\n}\n";
    let hs = s.inlay_all("file:///t/main.rut", src);
    assert!(hs.is_empty(), "{:?}", labels(&hs));
}

#[test]
fn a_member_values_self_params_type_as_the_owner() {
    // the compiler resolves `Self` in an impl member's params to the
    // owner — the hint carries the owner, never the residual word
    let mut s = S::boot();
    let src = "struct Bar {\n    n: int32;\n\n    public function add(self, o: Self) -> int32 { return self.n + o.n; }\n    public function maybe(self, o: ?Self) -> int32 { return self.n; }\n}\nfunction go(b: Bar) -> nil {\n    let f = Bar::add;\n    let g = Bar::maybe;\n}\n";
    let hs = s.inlay_all("file:///t/main.rut", src);
    assert_eq!(
        labels(&hs),
        [
            ": function(Bar, Bar) -> int32",
            ": function(Bar, ?Bar) -> int32"
        ],
        "{hs:?}"
    );
    assert!(
        hs.iter().all(|h| !tooltip(h).contains("Self")),
        "no residual `Self`: {hs:?}"
    );
}

#[test]
fn async_member_value_and_generic_owner_members() {
    // an async member is a value pricing `fn(..) -> Future<R>`, its
    // unbound call prices `Future<R>`; an unbound call on an
    // unresolved struct binder is still a miss
    let mut s = S::boot();
    let src = "struct Bar {\n    n: int32;\n\n    public async function h(self, x: string) -> int32 { return self.n; }\n}\nfunction go(b: Bar) -> nil {\n    let f = Bar::h;\n    let g = Bar::h(b, \"x\");\n    let k = b.h(\"x\");\n}\n";
    let hs = s.inlay_all("file:///t/main.rut", src);
    let type_hints: Vec<&str> = hs.iter().filter(|h| h["kind"] == 1).map(label).collect();
    assert_eq!(
        type_hints,
        [
            ": function(Bar, string) -> Future<int32>",
            ": Future<int32>",
            ": Future<int32>"
        ],
        "the member's fn type, the unbound call and the receiver call"
    );
    let src = "struct Box<T> {\n    v: T;\n\n    public function get(self) -> T { return self.v; }\n    public function put(self, v: T) -> Box<T> { return self; }\n}\nfunction go(b: Box<int32>) -> nil {\n    let c = Box::<int32>::get(b);\n    let e = Box::<int32>::put(b, 2);\n}\n";
    let hs = s.inlay_all("file:///t/main.rut", src);
    let type_hints: Vec<&str> = hs.iter().filter(|h| h["kind"] == 1).map(label).collect();
    assert!(type_hints.is_empty(), "{:?}", labels(&hs));
}

#[test]
fn arity_mismatch_means_no_hints() {
    // the lets are annotated (type hints would otherwise fire —
    // inference doesn't arity-check); only the PARAMETER hints are
    // under test here: mismatch → none, never wrong names
    let mut s = S::boot();
    let src = "function f(a: int32, b: int32) -> int32 {\n    return a;\n}\noffer function main() -> int32 {\n    let x: int32 = f(1);\n    let y: int32 = f(1, 2, 3);\n    let z: int32 = f();\n    return x + y + z;\n}\n";
    let hs = s.inlay_all("file:///t/main.rut", src);
    assert!(hs.is_empty(), "{:?}", labels(&hs));
}

#[test]
fn the_doc_own_callee_wins_over_a_same_named_foreign_fn() {
    // the doc's `f` plus a same-named free fn in another index: the
    // callee resolves through the FILE SCOPE (the one home — the doc's
    // own decl binds `f`; the foreign index is no binding of this
    // file), so BOTH lanes type through the own decl — the binding and
    // the call's `a:` param hint. (The pre-phase pin read "no unique
    // match, no hints" — the flat window's law; the file-scope law
    // supersedes it: the compiler binds the own `f` and types `x` as
    // `int32` here. F61 carries the same home order into the param lane,
    // which used to ask only the chain-wide unique sweep.)
    let mut s = S::boot();
    s.index_file(
        "file:///ws/other/lib.rut",
        "function f(b: string) -> string {\n    return b;\n}\n",
    );
    let src = "function f(a: int32) -> int32 {\n    return a;\n}\nfunction main() -> int32 {\n    let x = f(1);\n    return x;\n}\n";
    let hs = s.inlay_all("file:///t/main.rut", src);
    assert_eq!(
        labels(&hs),
        vec![": int32".to_string(), "a:".to_string()],
        "the own fn prices both hints: {hs:?}"
    );
    // a callee the file binds TWICE (two use leaves of one name — the
    // one-name refusal) stays silent: no pick between the bindings
    let src =
        "import { g } from \"a\";\nimport { g } from \"b\";\nfunction main() -> int32 {\n    let x = g(1);\n    return x;\n}\n";
    let hs = s.inlay_all("file:///t/main2.rut", src);
    assert!(hs.is_empty(), "{:?}", labels(&hs));
}

#[test]
fn own_surface_method_beats_a_same_named_body_method() {
    // a member declared in the type's own body (the interface's
    // declared signature) prices the call — FINAL over the member
    // sweep: the interface's own param name answers (`k:`), never
    // the same-named body method's (`q:`)
    let mut s = S::boot();
    let src = "struct P {\n    public x: int32;\n\n    public function m(self, q: int32) -> int32 { return q; }\n}\ninterface Draw {\n    function m(self, k: int32) -> int32;\n}\nfunction go(d: Draw) -> int32 {\n    return d.m(1);\n}\n";
    let hs = s.inlay_all("file:///t/main.rut", src);
    assert_eq!(labels(&hs), ["k:"], "{hs:?}");
}

#[test]
fn body_members_price_their_calls() {
    // a member declared in the type's own body prices the call with
    // its DECLARED signature — the prelude's primitive rows answer
    // over any file window: `bytes.slice(from, to)` -> bytes and
    // `string.slice(from, to)` -> string (the members that survived the
    // ambient-vocabulary flip)
    let mut s = S::boot();
    let src =
        "function go(b: bytes) -> bytes {\n    const s = b.slice(0, b.length());\n    return s;\n}\n";
    let hs = s.inlay_all("file:///t/main.rut", src);
    // the type inlay AND the member's two param hints — both priced
    // through the declared signature
    assert_eq!(labels(&hs), [": bytes", "from:", "to:"], "{hs:?}");
    assert_eq!(pos(&hs[0]), end_of(src, "const s", 1));
    let src = "offer function main() -> nil {\n    const e = \"ab\".slice(0, 1);\n}\n";
    let hs = s.inlay_all("file:///t/main.rut", src);
    assert_eq!(labels(&hs), [": string", "from:", "to:"], "{hs:?}");
}

#[test]
fn the_primitive_int_members_price_their_calls() {
    // the numerics re-spell rides the same door: the integer widths'
    // numeric methods declare on their OWN primitive bodies, so
    // `x.wrapping_add(y)` prices the call with the declared
    // signature — `: int32`
    let mut s = S::boot();
    let src =
        "offer function main() -> nil {\n    const x: int32 = 1;\n    const y = x.wrapping_add(2);\n}\n";
    let hs = s.inlay_all("file:///t/main.rut", src);
    // the whole callee family answers: the type inlay AND the param
    // hint — both priced through the declared signature
    assert_eq!(labels(&hs), [": int32", "y:"], "{hs:?}");
}

#[test]
fn the_http_chain_prices_through_the_real_members() {
    // the regression lock for the report: the REAL std http lane
    // mounted as the dep (the completion tier's mount precedent), the
    // reporter's statement in its POST-SEND-FACE form (the pair
    // destructure, the explicit `resp!` deref) inside an async fn.
    // The builder rung prices (`: Request` through the impl fns) and
    // the send face answers the pair — SPLIT PER ROW: the one row
    // pricer (`ty_infer::binding_ty`) prices each destructured name
    // as its positional tuple element of the awaited future's
    // payload, so `resp!` peels the `?` and every downstream rung
    // prices through the same real module: the awaited `bytes`
    // (`body()`'s Future face), then the last rung — the gated core
    // fn `decode_utf8_lossy(b)` -> string through the prelude's own row
    let mut s = S::boot();
    let http = include_str!("../../../pkgs/http/rut/src/index.rut");
    s.index_file_at("rut/http/src/index.rut", http, Some("http"), "index.rut");
    let src = "import { decode_utf8_lossy } from \"builtin\";\nimport { HttpClient } from \"http\";\nasync function go(client: HttpClient, url: string) -> string {\n    const req = client.get(url).build();\n    let (resp, err) = await req.send();\n    if (err != nil) { return \"\"; }\n    const r = resp!;\n    const b = await resp!.body();\n    const s = decode_utf8_lossy(b);\n    return s;\n}\nasync function drain(r: Response) -> string {\n    const b = await r.body();\n    const s = decode_utf8_lossy(b);\n    return s;\n}\n";
    let uri = "file:///t/main.rut";
    let hs = s.inlay_all(uri, src);
    assert_eq!(
        labels(&hs),
        [
            ": Request",
            "url:",
            ": ?Response",
            ": ?SendError",
            ": Response",
            ": bytes",
            ": string",
            "b:",
            ": bytes",
            ": string",
            "b:",
        ],
        "{hs:?}"
    );
    // the pair destructures PER NAME: each hint anchored at its OWN
    // ident's end — the rendered line reads
    // `let (resp: ?Response, err: ?SendError) = await req.send();`
    assert_eq!(pos(&hs[2]), end_of(src, "let (resp", 1));
    assert_eq!(pos(&hs[3]), end_of(src, ", err", 1));
    // one source: each hint's tooltip is its row's hover markdown
    assert!(
        tooltip(&hs[2]).contains("let resp: ?Response"),
        "{}",
        tooltip(&hs[2])
    );
    assert!(
        tooltip(&hs[3]).contains("let err: ?SendError"),
        "{}",
        tooltip(&hs[3])
    );
    // hover agrees — the decl site and the `resp!.body()` read site
    // ("resp" occurrences: 1 = the decl, 3 = the read in `.body()`)
    let md = markdown(s.hover_in(uri, src, "resp", 1, 0));
    assert!(md.contains("let resp: ?Response"), "{md}");
    let md = markdown(s.hover_in(uri, src, "resp", 3, 0));
    assert!(md.contains("let resp: ?Response"), "{md}");
    // typeDefinition of the row lands on the element's type: the
    // Response struct in the mounted http module (was: the whole-tuple
    // head, an empty answer)
    let ds = s.typedef_at(uri, src, "resp", 1);
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert_eq!(ds[0]["uri"], spelled("rut/http/src/index.rut"), "{ds:?}");
    let want = byte_of(http, "struct Response", 1) + 7;
    assert_eq!(
        span_of(http, &ds[0]),
        (want as usize, want as usize + 8),
        "the Response struct decl: {ds:?}"
    );
}

#[test]
fn nested_calls_hint_at_their_own_args() {
    let mut s = S::boot();
    let src = "function inner(a: int32) -> int32 {\n    return a;\n}\nfunction outer(b: int32, c: int32) -> int32 {\n    return b + c;\n}\noffer function main() -> int32 {\n    return outer(inner(1), 2);\n}\n";
    let hs = s.inlay_all("file:///t/main.rut", src);
    // by position: outer's first arg STARTS at `inner`, inner's own
    // arg sits inside it
    assert_eq!(labels(&hs), ["b:", "a:", "c:"], "{hs:?}");
    assert_eq!(pos(&hs[0]), pos_json(src, "inner(1)", 1));
    assert_eq!(pos(&hs[1]), pos_json(src, "1)", 1));
    assert_eq!(pos(&hs[2]), pos_json(src, "2);", 1));
}

#[test]
fn module_const_initializer_calls_get_param_hints() {
    let mut s = S::boot();
    let src = "function mk(n: int32) -> int32 {\n    return n;\n}\nconst N = mk(3);\n";
    let hs = s.inlay_all("file:///t/main.rut", src);
    assert_eq!(labels(&hs), [": int32", "n:"], "{hs:?}");
}

// ---- the range filter ----

#[test]
fn range_filters_hints() {
    let mut s = S::boot();
    let src = "const A = 1;\nconst B = 2;\n";
    let uri = "file:///t/main.rut";
    let all = s.inlay_all(uri, src);
    assert_eq!(labels(&all), [": int32", ": int32"]);
    // only the second line's hint stays inside [line 1, end]
    let hs = s.inlay_from(uri, src, "const B", 1);
    assert_eq!(hs.len(), 1, "{hs:?}");
    assert_eq!(pos(&hs[0])["line"], 1);
    // a range before everything is empty, never wrong
    let empty = take(s.pool.run_until(s.lsp.inlay(uri.to_string(), 0, 0, 0, 0)));
    assert!(empty.as_array().unwrap().is_empty(), "{empty}");
}

both_uri_shapes! {
    #[test]
    fn a_receiver_behind_a_root_declared_edge_types_the_binding() {
        // round 4: the inference's qualified hook reads the doc's own
        // stamp — `m` declared by the ROOT (and the bare use-bound
        // callee through the file scope) types the binding
        let (mut s, _io) = rut_new::boot();
        let uri = rut_new::at("src/child/index.rut");
        for src in [
            "import * as m from \"@/m\";\nfunction k() -> int32 { let c = m::mk(41); return c.bump(); }\n",
            "import { mk } from \"@/m\";\nfunction k() -> int32 { let c = mk(41); return c.bump(); }\n",
            "import * as m from \"@/m\";\nfunction k() -> int32 { return m::mk(41).bump(); let d = m::mk(1); return d.bump(); }\n",
        ] {
            let hs = s.inlay_all(&uri, src);
            // the TYPE hints (kind 1) — one per unannotated binding
            // (a parameter-name hint may ride beside them)
            let typed: Vec<Value> = hs.iter().filter(|h| h["kind"] == 1).cloned().collect();
            let want: Vec<&str> = (0..src.matches("let ").count()).map(|_| ": Counter").collect();
            assert_eq!(labels(&typed), want, "[{src:?}] {hs:?}");
            for h in &typed {
                assert!(tooltip(h).contains("Counter"), "{h}");
            }
        }
    }
}

both_uri_shapes! {
    #[test]
    fn a_use_leaf_names_the_param_hint_its_type_lane_answers() {
        // F61: the TYPE lane asks the FILE SCOPE first (the use leaf
        // binds `mk` — `ty_infer`'s `call_ty`), while the param lane
        // asked only the chain-wide unique sweep. A second same-named
        // free `mk` elsewhere in the chain therefore suppressed the
        // param hint the type hint already showed; both lanes must ask
        // the same homes in the same order.
        let (mut s, _io) = rut_new::boot();
        // a second free `mk` in the chain (another package's file) —
        // the unique sweep sees two, the file scope sees the one the
        // use leaf binds
        s.index_file(
            "file:///ws/other/lib.rut",
            "function mk(b: string) -> string {\n    return b;\n}\n",
        );
        let uri = rut_new::at("src/child/index.rut");
        let src = "import { mk } from \"@/m\";\nfunction k() -> int32 { let c = mk(41); return c.bump(); }\n";
        let hs = s.inlay_all(&uri, src);
        // the type hint types through the use leaf (the compiler's own
        // binding order) — this half was never the defect
        let typed: Vec<&str> = hs
            .iter()
            .filter(|h| h["kind"] == 1)
            .map(label)
            .collect();
        assert_eq!(typed, [": Counter"], "{hs:?}");
        // ...and the call's param hint rides the same home: one `mk`
        // answers (the second spelling is no candidate of this file)
        assert_eq!(labels(&hs), [": Counter", "n:"], "{hs:?}");
    }
}

both_uri_shapes! {
    #[test]
    fn a_use_leaf_alone_still_names_the_param_hint() {
        // the green guard beside F61's red: with one `mk` in the world
        // the chain sweep found it too, so the hint showed at base and
        // keeps showing after the home-order fix
        let (mut s, _io) = rut_new::boot();
        let uri = rut_new::at("src/child/index.rut");
        let src = "import { mk } from \"@/m\";\nfunction k() -> int32 { let c = mk(41); return c.bump(); }\n";
        let hs = s.inlay_all(&uri, src);
        assert_eq!(labels(&hs), [": Counter", "n:"], "{hs:?}");
    }
}

#[test]
fn a_closed_scratch_file_never_hands_its_rows_to_the_next_file() {
    // the per-version cache keys FileIds, and ids are stable only
    // between store mutations: closing a scratch file SHIFTS every
    // later id down (the close law), so the next mount lands in the
    // closed file's slot. The cache drops on that shift — document C
    // answers its own rows, document B keeps answering B's. This pin
    // guards NEW machinery (the session's inlay cache — Act 4): on the
    // base tree the pass rode the document's own lazy view and nothing
    // could leak, so it is GREEN-only by construction.
    let mut s = S::boot();
    let b = "file:///t/b.rut";
    let bsrc = "function go(n: int32) -> int32 {\n    return n;\n}\noffer function main() -> nil {\n    let n = go(1);\n}\n";
    let hs_b = s.inlay_all(b, bsrc);
    assert_eq!(hs_b.len(), 2, "B's own hints: {hs_b:?}");
    // a scratch file opens ABOVE B's slot, is cached, then closes
    let a = "file:///t/a.rut";
    let asrc = "function helper() -> string {\n    let s = \"x\";\n    return s;\n}\n";
    let hs_a = s.inlay_all(a, asrc);
    assert_eq!(hs_a.len(), 1, "A's own hint: {hs_a:?}");
    s.forget(a);
    // the next mount takes A's old slot — it must answer ITS OWN rows,
    // never the rows cached under the recycled id
    let c = "file:///t/c.rut";
    let csrc = "struct Tag {\n    n: int32;\n}\nfunction mk() -> Tag {\n    let t = Tag { n: 1 };\n    return t;\n}\n";
    let hs_c = s.inlay_all(c, csrc);
    assert_eq!(hs_c.len(), 1, "C answers C's rows: {hs_c:?}");
    assert_eq!(label(&hs_c[0]), ": Tag", "{hs_c:?}");
    assert_eq!(pos(&hs_c[0]), end_of(csrc, "let t", 1), "{hs_c:?}");
    // and B's cache still answers B (the drop never touched it)
    let hs_b2 = s.inlay_all(b, bsrc);
    assert_eq!(hs_b2, hs_b, "B's rows survive the shift: {hs_b2:?}");
}

#[test]
fn numeric_suffixes_infer_the_full_primitive_names() {
    // the full-name suffixes price the full-name primitives — text and
    // hover agree on the same spelling
    let mut s = S::boot();
    let src = "offer function main() -> nil {\n    let a = 10uint8;\n    let b = 3.14float32;\n    let c = 2.5float64;\n}\n";
    let hs = s.inlay_all("file:///t/main.rut", src);
    assert_eq!(labels(&hs), [": uint8", ": float32", ": float64"], "{hs:?}");
    let md = markdown(s.hover_in("file:///t/main.rut", src, "let a", 1, 4));
    assert!(md.contains("let a: uint8"), "{md}");
    let md = markdown(s.hover_in("file:///t/main.rut", src, "let b", 1, 4));
    assert!(md.contains("let b: float32"), "{md}");
}
