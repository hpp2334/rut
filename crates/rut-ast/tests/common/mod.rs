//! The v1-shaped test shorthand over the parse entry — TEST-ONLY (the
//! production law is the Doc pipeline; this exists so the ported
//! grammar tests keep one spelling). Tests hold the `Doc` and borrow
//! `doc.ast()`.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

use rut_ast::lexer::diag::{Diag, DiagBudget};
use rut_ast::lexer::{LexOutput, Lexer};
use rut_ast::Interner;
use rut_ast::{Ast, BlockNode, Doc, ExprRef, Handle, ItemRef, Span, StmtRef};

// ---- the ONE counting allocator (the flood suites' shared machinery) ----

static ALLOCS: AtomicUsize = AtomicUsize::new(0);
static COUNTING: AtomicUsize = AtomicUsize::new(0);

/// nextest runs each test in its own process, so the process-global
/// counter never races a sibling test. Every allocation counts only
/// while `count_allocs` holds the gate open; otherwise the allocator is
/// a pass-through to `System`.
struct CountingAlloc;

unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if COUNTING.load(Ordering::Relaxed) > 0 {
            ALLOCS.fetch_add(1, Ordering::Relaxed);
        }
        // SAFETY: the pass-through allocator's own contract
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: the pass-through allocator's own contract
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        if COUNTING.load(Ordering::Relaxed) > 0 {
            ALLOCS.fetch_add(1, Ordering::Relaxed);
        }
        // SAFETY: the pass-through allocator's own contract
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc;

/// allocations of `f()` — measured, never estimated
// each test binary compiles this module fresh; not every file walks
// every door — shared vocabulary, not per-file dead code
#[allow(dead_code)]
pub fn count_allocs<T>(f: impl FnOnce() -> T) -> (usize, T) {
    ALLOCS.store(0, Ordering::Relaxed);
    COUNTING.store(1, Ordering::Relaxed);
    let value = f();
    COUNTING.store(0, Ordering::Relaxed);
    let count = ALLOCS.load(Ordering::Relaxed);
    (count, value)
}

// each test binary compiles this module fresh; not every file walks
// every door — shared vocabulary, not per-file dead code
#[allow(dead_code)]
pub fn parse(src: &str) -> (Doc, Vec<Diag>) {
    let doc = Doc::parse(src.to_string(), &mut Interner::new());
    let diags = doc.ast().errors().to_vec();
    (doc, diags)
}

/// the lexer's production door for tests: the leaf output (tokens,
/// comments, raw line starts) beside the file's one diag budget —
/// rows read as `diags.rows()`, overflow as `diags.overflow()`.
// each test binary compiles this module fresh; not every file walks
// every door — shared vocabulary, not per-file dead code
#[allow(dead_code)]
pub fn lex(src: &str) -> (LexOutput, DiagBudget) {
    let mut diags = DiagBudget::new();
    let out = Lexer::new(src).run(&mut diags);
    (out, diags)
}

/// the FIRST fn item's body block (clean parses — the grammar tests'
/// favorite door)
// each test binary compiles this module fresh; not every file walks
// every door — shared vocabulary, not per-file dead code
#[allow(dead_code)]
pub fn first_fn_body(ast: &Ast) -> Handle<BlockNode> {
    for i in ast.root().items(ast) {
        if let ItemRef::Fn(h) = *i {
            let Some(b) = h.get(ast).body else {
                panic!("the fn item spells no body");
            };
            return b;
        }
    }
    panic!("no fn item in the module");
}

/// the LAST fn item's body block
#[allow(dead_code)]
pub fn last_fn_body(ast: &Ast) -> Handle<BlockNode> {
    for i in ast.root().items(ast).iter().rev() {
        if let ItemRef::Fn(h) = *i {
            let Some(b) = h.get(ast).body else {
                panic!("the fn item spells no body");
            };
            return b;
        }
    }
    panic!("no fn item in the module");
}

/// the first statement's initializer — the `let x = INIT;` shape
#[allow(dead_code)]
pub fn let_init(ast: &Ast, body: Handle<BlockNode>) -> ExprRef {
    match body.get(ast).stmts[0] {
        StmtRef::Let(h) => h.get(ast).init,
        ref s => panic!("expected a let stmt, got {s:?}"),
    }
}

/// the corpus roots — every `*.rut` under the runnable examples, the
/// playground classics, the stdlib packages, the engine surface, and
/// the bench workloads, sorted (the one spelling every corpus suite
/// reads)
// each test binary compiles this module fresh; not every file walks
// every door — shared vocabulary, not per-file dead code
#[allow(dead_code)]
pub fn corpus_files() -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    let roots = [
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples"),
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../demo/src/examples"),
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../pkgs"),
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../crates/rut-driver/builtin"),
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../benches/workloads"),
    ];
    let mut stack = roots.to_vec();
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|x| x == "rut") {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

/// every NODE row of the printer's JSON — `(span, kind)` in `id`
/// order. The ORACLE's spelling: the printer's own frozen bytes, parsed
/// back, never the production edges — a second derivation that exists
/// to cross-check the one edge declaration (law 4: an oracle is a
/// test). The printer's one display wrapper, `ExprStmt` (its row for
/// the folded bare-expression statement — span-identical to the
/// expression it wraps), is not a tree node and is skipped; every other
/// `id`/`kind`/`span` object is a node of the tree.
// each test binary compiles this module fresh; not every file walks
// every door — shared vocabulary, not per-file dead code
#[allow(dead_code)]
pub fn json_rows(doc: &Doc) -> Vec<(Span, String)> {
    let value: serde_json::Value = serde_json::from_str(&rut_ast::AstPrinter::json_of(doc))
        .expect("the printer emits valid JSON");
    let mut rows = Vec::new();
    collect_rows(&value, &mut rows);
    rows.sort_by_key(|&(id, _, _)| id);
    rows.into_iter()
        .map(|(_, span, kind)| (span, kind))
        .collect()
}

/// one JSON row — the printer's `id`, its `span:[lo,hi]`, its `kind`.
type JsonRow = (u32, Span, String);

/// walk the printer's JSON, collecting every object that carries `id`,
/// `kind` and `span` — exactly the node objects (segments, bounds and
/// record fields carry spans but no id), minus the one display wrapper.
fn collect_rows(value: &serde_json::Value, rows: &mut Vec<JsonRow>) {
    match value {
        serde_json::Value::Object(map) => {
            if let (Some(id), Some(kind), Some(span)) =
                (map.get("id"), map.get("kind"), map.get("span"))
            {
                let id = id.as_u64().expect("a node id is a number") as u32;
                let kind = kind.as_str().expect("a kind is a string").to_string();
                if kind != "ExprStmt" {
                    let pair = span.as_array().expect("a span is [lo,hi]");
                    assert_eq!(pair.len(), 2, "a span is [lo,hi]");
                    let lo = pair[0].as_u64().expect("a span bound is a number") as u32;
                    let hi = pair[1].as_u64().expect("a span bound is a number") as u32;
                    rows.push((id, Span::new(lo, hi), kind));
                }
            }
            for v in map.values() {
                collect_rows(v, rows);
            }
        }
        serde_json::Value::Array(items) => {
            for v in items {
                collect_rows(v, rows);
            }
        }
        _ => {}
    }
}

/// the fuzz fragment table — index = `next() % table.len()`. The
/// tree-golden's one table; the oracle rides the same stream, so the
/// two suites see the same inputs.
#[allow(dead_code)]
pub const FUZZ_FRAGMENTS: &[&str] = &[
    "function",
    "export",
    "let",
    "const",
    "if",
    "else",
    "return",
    "struct",
    "interface",
    "enum",
    "import",
    "from",
    "when",
    "for",
    "of",
    "while",
    "async",
    "await",
    "self",
    "Self",
    "nil",
    "true",
    "(",
    ")",
    "{",
    "}",
    "[",
    "]",
    ";",
    ",",
    ":",
    "->",
    "=",
    "+",
    ".",
    "::",
    "<",
    ">",
    "f\"",
    "\"",
    "{x}",
    "// c\n",
    "/* b */",
    "\n",
    " ",
    "0x",
    "1_000",
    "@",
    "#",
    "$",
    "é",
];

/// xorshift64 (Marsaglia) — the fuzz set's one generator; the seed
/// pins the whole stream.
#[allow(dead_code)]
pub struct Xorshift64(u64);

impl Xorshift64 {
    // each test binary compiles this module fresh; not every file walks
    // every door — shared vocabulary, not per-file dead code
    #[allow(dead_code)]
    pub fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
}

/// one fuzz string — `0..=120` picks from the fragment table.
#[allow(dead_code)]
pub fn fuzz_string(gen: &mut Xorshift64) -> String {
    let picks = (gen.next() % 121) as usize;
    let mut src = String::new();
    for _ in 0..picks {
        src.push_str(FUZZ_FRAGMENTS[(gen.next() % FUZZ_FRAGMENTS.len() as u64) as usize]);
    }
    src
}

/// `count` deterministic fuzz strings from one xorshift64 stream (seed
/// `0x5eed_5eed_5eed_5eed`), keyed `fuzz/0000`… — the same stream the
/// tree-golden rides, so the suites' inputs agree.
#[allow(dead_code)]
pub fn fuzz_inputs(count: usize) -> Vec<(String, String)> {
    let mut gen = Xorshift64(0x5eed_5eed_5eed_5eed);
    (0..count)
        .map(|i| {
            let key = format!("fuzz/{i:04}");
            let src = fuzz_string(&mut gen);
            (key, src)
        })
        .collect()
}

// ---- the recovery shapes (the tree-golden's third input set) ----

/// The hand-written recovery shapes, keyed `shape/NNN` BY INDEX into
/// `recovery_shapes` — the order below is the contract, and tasks
/// APPEND: a landed key's index never moves. The table covers the
/// recovery plan's five fault classes:
///
/// - class A — a binary's right operand fails at its first token
///   (`let x = 1 + ;`): the fence clamps over the whitespace gap;
/// - class B — a when-arm's pattern fails at its first token
///   (`when (x) { -> 1 }`): the arm starts at the `->`;
/// - class C — an unbraced block that holds statements
///   (`function f() -> () { let a = 1; }`): the block spans nothing;
/// - class D — the over-depth escalation (the 64-deep openers and
///   unary chains): the depth verdict's fence carries the verdict row;
/// - class E — a statement at a token that cannot start one, after a
///   neighbour already reported that token (`let x = f(,);`): the
///   recovery fence carries the rows at its offender;
/// - class F — a pattern node whose span stopped at its head (the
///   negated literal `-1 -> ..`, the generic path pattern
///   `Box<T> -> ..`): the span now envelopes the node's own tokens
///   and slots (found by task 1A's whole-tree audit, fixed by it).
///
/// Task 0A landed the 88 shapes whose trees held then: every literal
/// not marked `·` in the plan's list, all generated depth shapes, and
/// the truncations base 1 drops 4..=6 and base 3 drops 5..=6. Task 1A
/// APPENDED the 24 class A–C shapes — the 11 `·`-marked literals of
/// the plan's list, truncation base 1 drops 1..=3, base 2 drops
/// 1..=6 and base 3 drops 1..=4 — once their trees rode the envelope
/// law (they violated child-inside-parent and panicked
/// `TreeIndex::build` before it). 88 + 24 = 112, ridden as
/// `shape/000`…`shape/111`; task 1A also appended the two class F
/// shapes, keys `shape/112`…`shape/113` — 114 keys in all.
#[allow(dead_code)]
pub fn recovery_shapes() -> Vec<String> {
    let mut shapes: Vec<String> = SHAPE_LITERALS.iter().map(|&s| s.to_string()).collect();
    // class D — the over-depth escalation: each opener family at the
    // depth cap, in the plan's order.
    for open in ["(", "["].map(|o| o.repeat(64)) {
        shapes.push(format!("const x = {open}1;"));
        shapes.push(format!("function f() {{ let x = {open}1; }}"));
        shapes.push(format!("function f() {{ return {open}1; }}"));
        shapes.push(format!("function f() {{ g({open}1); }}"));
        shapes.push(format!("function f() {{ when ({open}1) {{ -> 2 }} }}"));
        shapes.push(format!("function f() {{ let x = {open}a b; }}"));
        shapes.push(format!("let x = {open}"));
        shapes.push(format!("const x = {open}"));
    }
    for op in ["-", "!"].map(|o| o.repeat(64)) {
        shapes.push(format!("function f() {{ let x = {op}1; }}"));
        shapes.push(format!("function f() {{ let x = {op}; }}"));
        shapes.push(format!("function f() {{ let x = {op}a b; }}"));
    }
    shapes.push(format!("function f() {{ let x = -({}1; }}", "(".repeat(60)));
    shapes.push(format!("function f() {{ let x = {}a; }}", "f(".repeat(40)));
    shapes.push(format!("function f() {{ {} }}", "{ let a = 1; ".repeat(40)));
    shapes.push(format!("function f() {{ {} }}", "if x { ".repeat(40)));
    shapes.push(format!(
        "function f() {{ let v: {}int32> = 1; }}",
        "Vec<".repeat(40)
    ));
    shapes.push(format!("function f({}a: int32) {{ }}", "(".repeat(10)));
    // The first truncation band, in the plan's order — base 1 drops
    // 4..=6 and base 3 drops 5..=6 (the drops whose trees held before
    // the envelope law). The smaller drops ride appended below.
    for drops in 4..=6 {
        shapes.push(shape_truncated(SHAPE_TRUNC_BASE_1, drops));
    }
    for drops in 5..=6 {
        shapes.push(shape_truncated(SHAPE_TRUNC_BASE_3, drops));
    }
    // Task 1A's band, appended in the plan's fixed order: the 11
    // class A–C literals (`·`-marked in the plan's list), then base 1
    // drops 1..=3 (class A EOF rungs), base 2 drops 1..=6 (class C)
    // and base 3 drops 1..=4 (class B EOF rungs) — keys
    // shape/088..shape/111.
    shapes.extend(SHAPE_LITERALS_CLASS_AC.iter().map(|&s| s.to_string()));
    for drops in 1..=3 {
        shapes.push(shape_truncated(SHAPE_TRUNC_BASE_1, drops));
    }
    for drops in 1..=6 {
        shapes.push(shape_truncated(SHAPE_TRUNC_BASE_2, drops));
    }
    for drops in 1..=4 {
        shapes.push(shape_truncated(SHAPE_TRUNC_BASE_3, drops));
    }
    // Class F's two minimal shapes, appended (keys shape/112..113):
    // each builds the pattern node whose span stopped at the head
    // before the fix.
    shapes.push(
        "function f(n: int32) -> string { when (n) { -1 -> \"n\", else -> \"p\" } }".to_string(),
    );
    shapes.push(
        "function f<T>(x: Box<T>) -> int32 { when (x) { Box<T> -> 1, else -> 0 } }".to_string(),
    );
    shapes
}

/// The literal shapes, in the plan's fixed order — the 11 class A–C
/// literals of that list landed appended in task 1A (they held
/// `SHAPE_LITERALS`' plan positions out of the net until the envelope
/// law made their trees ride).
#[allow(dead_code)]
const SHAPE_LITERALS_CLASS_AC: &[&str] = &[
    "function f() { let x = 1 + ; }",
    "function f() { let x = (1 + ); }",
    "function f() { let x = a * ; }",
    "function f() { let x = a == ; }",
    "function f() { when (x) { -> 1 } }",
    "function f() { when (x) { 1 -> 2 -> 3 } }",
    "function f() -> () { }",
    "function f() -> () { let a = 1; }",
    "function f() -> ()",
    "function f() -> int32 return 1; }",
    "function f() return 1; }",
];

/// The literal shapes, in the plan's fixed order — the 11 class A–C
/// literals of that list ride appended from `SHAPE_LITERALS_CLASS_AC`
/// (task 1A).
#[allow(dead_code)]
const SHAPE_LITERALS: &[&str] = &[
    "function f() { let x = a + + b; }",
    "function f() { let y = -; }",
    "function f() { let y = !; }",
    "function f() { let y = await; }",
    "function f() { let x = a.; }",
    "function f() { let x = a..b; }",
    "function f() { let x = a[; }",
    "function f() { let x = f(,); }",
    "function f() { let x = f(,,); }",
    "function f() { let x = f(a,,b); }",
    "function f() { let x = f(a,); }",
    "function f() { when (x) { 1 -> } }",
    "function f() { when (x) { , } }",
    "function f() { when (x) { } }",
    "function f() { when (x) { 1 -> , 2 -> 3 } }",
    "function f() { when (x) { 1, -> 2 } }",
    "function f() { g(,); }",
    "function f() { g(a,,); }",
    "function f() { return 1; ",
    "function f() -> int32 { return 1; ",
    "function f() { if x return 1; }",
    "function f() { if x { } else return 2; }",
    "function f() { if x { } else if y { } else z }",
    "function f() { while x y; }",
    "function f() { for (let i = 0; i < 3; i = i + 1) return; }",
    "function f() { } }",
    "function f() { ) }",
    ")",
    "}",
    "let p = Point { x: , y: 1 };",
    "let p = Point { };",
    "function f(a:, b) { }",
    "function f( { }",
    "function f(a: ) { }",
    "function f() -> { }",
    "let x: = 1;",
    "let x: () = nil;",
    "let g = function (a,) { };",
    "let g = function -> { };",
    "let s = f\"{;",
    "let (a, ) = x;",
    "let [a, ] = x;",
    "let x = Self.foo;",
    "function f() {\n    let m = map::<string, int32 { \"a\": 1 };\n    let y = 2;\n}\n",
    "function f() -> nil { let x = ",
    "function f() { let x = ; }",
    "function f() { let x: = ; }",
    "function f() { let x = a as ; }",
    "function f() { let x = a = ; }",
    "function f() { x = ; }",
    "function f() { let x = { ; }",
    "function f() { let x = if y { } ",
    "function f() { return ; }",
    "function f() { throw ; }",
    "function f() { let x = a ? ; }",
];

/// The truncation bases — base 1 is also the first class A literal of
/// the plan's list (its literal rides appended); base 2's six drops
/// are all class C (task 1A); base 3's smaller drops are class B
/// (task 1A).
#[allow(dead_code)]
const SHAPE_TRUNC_BASE_1: &str = "function f() { let x = 1 + ; }";
#[allow(dead_code)]
const SHAPE_TRUNC_BASE_2: &str = "function f() -> () { let a = 1; }";
#[allow(dead_code)]
const SHAPE_TRUNC_BASE_3: &str = "function f() { when (x) { 1 -> 2, -> 3 } }";

/// one truncation shape — `base` with its last `drops` trailing
/// characters dropped (the bases are ASCII, so a byte cut is a
/// character cut).
#[allow(dead_code)]
fn shape_truncated(base: &str, drops: usize) -> String {
    base[..base.len() - drops].to_string()
}
