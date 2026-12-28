# The frontend

The frontend turns source text into a checked-syntax tree: source (UTF-8) →
[lexer](#the-lexer) → tokens → [parser](#the-parser) → AST, with one
diagnostics model flowing out of every stage. It has no type knowledge —
resolution and checking begin in [the compiler pipeline](compiler.md).

The implementation is one crate, `rut-ast`, in three layers:
`src/lexer/` (`span`, `token`, `lexer`, `diag`, plus the source and
splice base), `src/ast/` — the arena tree and its dumper — and the
parser itself (the frame machine and its expression engine) under
`src/parser/` (`rut_ast::parser`).
Everything is `no_std`-clean and wasm-compatible, so the same code runs in
the CLI, the LSP, the formatter, and the browser playground.

## The contract

Four invariants hold for any input, hostile included:

| | invariant | mechanism |
|---|---|---|
| C1 | **Flat AST** — nodes are records in one arena; children are `NodeId`s, never boxed pointers, built bottom-up. Drop/clone are flat `Vec` ops. | [AST](#the-ast) |
| C2 | **No native recursion** — an explicit frame stack handles structure; expressions use an iterative operator/operand engine. Host stack use is constant regardless of input. | [parser](#the-parser) |
| C3 | **Depth budget, not stack exhaustion** — nesting over the budget is a normal diagnostic, never a host crash. | [budgets](#nesting-budgets) |
| C4 | **Lookahead discipline** — local decisions peek at most 4 tokens; the two decisions that need more use read-only balancing scans. The cursor is monotone non-decreasing for the whole parse, recovery included — there is no save-and-rewind. | [lookahead](#lookahead) |

The lexer and parser are pure functions —
`lex(src) -> (Vec<Token>, Vec<Diag>)` and `parse(src, mode) -> (Ast, Vec<Diag>)` —
so they are fuzzable and reusable in an LSP or formatter with no compiler/engine present.

## The lexer

- One flat `Tok` enum for literals, punctuation, and operators. Keywords are
  ordinary `Ident`s; the parser matches them by TOKEN text — one table
  (`rut_ast::parser::RESERVED_KW`) is the whole keyword set, shared with the
  LSP classifier. There is NO reserved-word ban: a word the grammar does not
  claim stays an identifier (`private`, `void`, `switch` —
  [keywords](lexical-structure.md)).
- Maximal munch with an explicit longest-match table; `/` vs `//` vs `/*`
  resolves with one lookahead. Compound assignment operators are one token
  each (`+=`, `<<=`, …), so there is no munch ambiguity.
- Numeric literals: `0x`/`0b`/`0o`, `_` separators, and per-width suffixes
  (`u8..u64`, `i8..i64`, `f32`/`f64`). Unsuffixed integers default to
  `i32`, unsuffixed floats to `f32`.
- Comments are dropped (doc comments are re-attached by the formatter's
  gap-scan, below).

### Format strings

`f"..."` is the one construct the lexer must understand structurally,
because placeholders hold expressions, not strings:

```rust
struct FStrTok { parts: Vec<FPart> }
enum FPart {
    Lit(String),      // decoded like a plain string; {{ }} -> { }
    Hole(Vec<Token>), // a FULLY LEXED token stream, `}`-terminated
}
```

The lexer enters hole mode after `{` (not `{{`), balances braces, and lexes
normally until depth 0. Holes are re-lexed, not stored as text, so
placeholder expressions carry real spans inside the literal's span. A hole
may contain any expression — a string literal included: termination is
brace-based, so the quote lexes as an ordinary string token. See
[Templates](templates.md) for the surface semantics.

Raw strings `r"..."` carry no escapes — the body is literal bytes up to
the closing `"`: the FIRST `"` closes the string, `\` or not (to hold a
`"` in the body, bump the level — [literals and
inference](literals-and-inference.md)). The `#` count after the
`r`/`f` prefix is the literal's LEVEL: level 0 is single-line (a
newline inside the body is an *unterminated* diagnostic), and at level
`n >= 1` (`r#"..."#`, `f#"..."#`) the body spans lines and closes at
the first `"` followed by `n` or more `#`s — any shorter-`#`-run `"` is
content. Holes stay single-line at every level.

### Nesting budgets

Two budgets make C3 a law:

- `NEST_MAX = 1024` — the lexer's bracket depth budget
  (`rut-ast/src/lexer/span.rs`).
  Exceeding it is one clean diagnostic at the offending opener.
- `EXPR_MAX = 64` — the parser's expression-nesting budget. The frame
  machine itself has no host-stack cost, but downstream recursive walks
  (AST dump, typecheck) do; the cap keeps the trees they visit shallow.

Both produce the same diagnostic — *nesting too deep* — and neither can
overflow the host stack.

## The parser

One loop over the token slice drives two mechanisms:

- A **frame stack** handles structure — one frame kind per grammar rule
  (`Module`, `Block`, `Pattern`, `When`, `Lambda`, …).
  A rule that needs a child pushes a frame; a completed frame pops and hands
  its `NodeId` to the parent.
- An embedded **Pratt engine** handles expressions — an operator stack plus
  an operand stack of `NodeId`s. Binary and assignment steps push an
  operator; reductions pop operands and push one node, bottom-up.

There is no grammar generator and no left-recursion handling. Binding
powers, loosest to tightest:

| prec | assoc | operators |
|---|---|---|
| 1 | right | `=` `+=` `-=` `*=` `/=` `%=` `&=` `\|=` `^=` `<<=` `>>=` (target must be a path or index) |
| 2 | – | `=>` lambda bodies — decided by the scan below, not by binding powers |
| 3 | left | `\|\|` |
| 4 | left | `&&` |
| 5 | left | `==` `!=` |
| 6 | left | `<` `>` `<=` `>=` |
| 7 | left | `\|` `^` |
| 8 | left | `&` |
| 9 | left | `<<` `>>` |
| 10 | left | `+` `-` |
| 11 | left | `*` `/` `%` |
| 12 | left | `as` — numeric cast; the RHS is a type-naming position |
| 13 | right | unary `-` `!`; prefix `await` |
| 14 | left | postfix: `.name`, `.name<..>(..)`, `(..)`, `[..]`, `!` (the nil assert — tightest, chains freely: `f!.x()`, `f![i] = v`, one `?` layer per `!`) |

Postfixes chain in one loop, so `p.value.x` and `arr[i].push(x)` compose
without special cases. The assert `!` rides the same loop — `f!.x()`,
`f![i] = v`, `f"{f!}"`; one `!` peels one `?` layer. `as` is the only
cast; `__builtin_typeof` is the type vocabulary's raw-id word — a
compiler internal, spellable only inside the engine package (`builtin`); user code
asks the static question through `core::ty::is_same_type` (see
[Reified types and layout](reified-types.md)).

### Lookahead

rut's grammar makes shallow peeking enough: statements are keyword-led,
`{` never starts an expression, imports are flat, and paths are
`::`-separated (one `Colon2` token between segments, looped in the atom
stage — no lookahead).

| decision | mechanism |
|---|---|
| item dispatch | peek 1 (`use` `const` `enum` `struct` `interface` `function`) |
| statement vs expression-statement | peek 1 (leading keyword) |
| `for`-of vs C-style `for` | peek 4: `for ( let Ident <of or =>` |
| instance vs struct method | peek 4: `function Ident ( <self? …>` |
| record literal vs path expression | peek 2: `Ident {` ⇒ literal |
| `when`-arm body form | peek 1 after `->` (`{` ⇒ block arm, else expression arm) |
| `if` atom vs statement | peek 2: `if (` in expression position ⇒ the if ATOM (statement-leading `if` is claimed by the statement grammar first) |
| postfix loop step | peek 1 (`.` `(` `[` `!`) |
| assignment target | no lookahead — parse, then validate |

Two decisions need more than 4 tokens and use **scans** — read-only,
commit-once, never a guess:

- **Lambda vs parenthesized expression.** Scan to the matching `)`; it is a
  lambda iff `=>` follows the matching `)` (an optional `-> Type` may sit
  between). Otherwise the parens group — `(a)` — or a comma makes the
  expression a tuple — `(a, b)`.
- **Generic call vs `<` comparison** (`Box<i32>(n)` vs `a < b > (c)`). Scan
  from the `<` tracking angle depth; a `>>`/`<<` consumed where a
  closer/opener is expected counts as two, so `Box<Box<i32>>` needs no
  re-lexing. Generic arguments commit iff depth returns to 0 on a `>` and
  the very next token is `(`. `a < b > (c)` is not expressible
  unparenthesized — write `(a < b) > (c)`.

Scans never mutate parser state. Peeking at arbitrary distance is allowed;
save-and-rewind is not — the API does not exist, so the monotone-cursor
invariant (debug-asserted) cannot be violated, even during error recovery.

### Recovery

Within a file the parser resynchronizes at `;`, `}`, or the token after a
balanced block and keeps parsing — a file yields many diagnostics, not one.
Resync only ever skips forward.

## One grammar

There is one parse mode — every file parses the same grammar, and
`host` is a legal modifier in all of them. A `host function` /
`host async function` row is a bodiless function declaration the AST keeps as an
ordinary function node whose linkage is `Host` (`SurfaceFn` in the node
kind list below — the linkage-spelled function); the compiler lowers
each row as an ordinary host demand/row and an `export` row joins
the exports. `intrinsic
primitive` rows are builtin's boot vocabulary, legal only in
`builtin`'s source. The full surface and how providers bind at boot live
in [Host functions](host-fns.md).

Declarations-only module scope is enforced by the parser itself: a
statement at module top level is a syntax error, not a semantic one. The
mirror holds with the same force — an edge is a top-level declaration:
the statement grammar refuses an `import`, `export` or `public` head inside any body
with one diagnostic and fences the line in its block, so the body's
other statements still parse whole. The
grammar itself is specified in [Lexical structure](lexical-structure.md)
and [Modules and visibility](modules-and-visibility.md).

## The AST

Nodes are plain records in one arena; children are `NodeId`s into it.
Spans sit on every node; a tree name is `Name { ident, span }` — the
id compares within the unit's table, and the span's own slice in the
owning `Doc` renders (`Doc::text(name.span)`). The AST keeps no
interner: a parse interns its names into the unit's table, passed by
`&mut` — the formatter run's, the LSP world's; in the compiler, the
package's own table (`Pkg.names`), and each compile copies it. An id
names a row of ONE table, so ids compare inside that table and only
there; `rut_ir::Name::in_names` is the one door between two tables (it
interns the spelling the `Name` carries). The table is one-way: text
enters by `intern`, ids answer `lookup`, and no code reads a name's
spelling back out of an id. A row that speaks carries
`rut_ir::Name { id, text }` — the id compares, the text was rendered
once, at mint, from a source span or from the row's own structure. The
table pre-interns a fixed well-known table (`rut_ir::sym`: `self`,
`Self`, `nil`, `main`, `iterate`, the primitive members, the
primitives, …), so the well-known ids are the only ids that mean the
same in every table, and special names compare as `IdentId` equality,
never by text.

```rust
struct Ast { nodes: Vec<Node>, root: NodeId }
struct Node { span: Span, kind: NodeKind }

enum NodeKind {
    // items
    Use { pkg: IdentId, names: Vec<IdentId> },
    Let { modifiers, name: IdentId, ty: Option<NodeId>, init: NodeId },
    Enum { modifiers, name, members: Vec<IdentId> },
    Struct { modifiers, name, generics, requires, fields, methods },
              // fields first, then methods
    Interface { modifiers, name, generics, methods },           // signatures only
    Primitive { modifiers, name, members },                      // builtin's boot vocabulary
    Fn     { modifiers, name, generics, params, ret, body },
    SurfaceFn,                                            // a bodiless fn — the host row
    // statements
    LetStmt, If, While, ForOf, ForC, Return, When, ExprStmt,
    // expressions
    Lit(Lit), Path(Vec<IdentId>),
    Call { callee, generics, args },
    Method { recv, name, generics, args },
    Field { recv, name }, Index { recv, idx },
    Unary, Binary { op, lhs, rhs }, Assign,
    Block { stmts, tail },               // the block value; tail: Option
    Lambda { params, ret, body }, When { scrut, arms },
    If { cond, then, els },              // the if ATOM (statement-if above)
    FStr { parts },               // holes are NodeIds
    RecordLit { ty, fields }, Array { elems }, ArrayRepeat { value, count },
    Cast { ty, expr },                   // `expr as ty` — the one cast
}
```

Stable `NodeId`s are the rest of the pipeline's currency: the checker keys
side tables by node id, diagnostics reach spans through them, and the LSP,
formatter, and dumper hold copyable references with no reparenting.

What the AST does **not** contain: no `new`, no `switch`/`case`, no `?.`
or `??` — the grammar has no such forms (those words are ordinary
identifiers, and a stray postfix `?` draws the ordinary error ladder).
There are no paren nodes either: the parse's grouping *is* the tree.

## Diagnostics

```rust
struct Diag { span: Span, msg: String, file: Option<String> }
```

One renderer serves every frontend stage: a primary `error:` line, the
rustc-style `--> file:line:col` arrow (1-based line and char column; the
label is the module name — a pkg spec, a `spec/path` child, a real path
from `rut fmt`), and the caret line under the span, all over byte
offsets (`rut_ast::lexer::diag::render_diags`).
Rendering sorts by (file, span start) and groups by file, so multi-file
output is stable; a diag with no file of its own spells the fallback
`--> line L, column C`. Messages name their fixes: *expected `pkg` in
export(..)* (or *expected `pkg` in public(..)* on a member) for an unknown visibility scope; *struct `Circle` is
sealed here — field `_sealed` is not visible; a record literal needs every
field visible (construct through `Circle`'s struct methods)* for a record
literal whose site cannot see every field.

The compile stops before IR if any diagnostic exists — a module with
diagnostics never produces emitted wasm. See
[Diagnostics, traces, and symbolication](diagnostics.md) for the runtime
half of the story.

## The formatter

`rut fmt` (crate `rut-fmt`, CLI subcommand) reprints a parsed-clean module
from the AST:

- **Comment gap-scan** — comments live in the byte gaps between token
  spans, so the formatter recovers every `//` and block comment with zero
  lexer/parser changes: trailing runs go on their element's line, own-line
  runs at the enclosing indent.
- **Literals print verbatim** — a paren is kept exactly where the bare
  spelling would not re-parse to the same node; literals (numbers, strings, raw
  strings, f-string template text) reprint VERBATIM from their source
  spans: `0xF8FAFCFFu64`, `1_000_000`, `2.50`, `"\u{41}"`, and raw hash
  levels survive exactly. Only f-string hole expressions are
  re-formatted — the formatter re-derives nothing else.
- **Tested invariants** — every corpus file formats, reparses clean, and is
  idempotent (`fmt(fmt(x)) == fmt(x)`); probe programs run through the full
  pipeline before and after formatting and log identical output.
- **Refusal law** — a source with diagnostics is refused: rendered
  diagnostics, exit 1, nothing rewritten. The formatter never guesses.
- **Style is the package's** — the nearest ancestor `rut.jsonc`'s
  `style` block sets `indent_width` (1–8, default 4) and `max_width`
  (≥ 20, default 100); no manifest means defaults. See
  [Project structure and rut.jsonc](project-structure.md).

## Testing

The corpus is the conformance suite: every `.rut` file under
`examples/`, `pkgs/`, `crates/rut-driver/builtin/`, `benches/workloads`,
`demo/src/examples`, and the playground classic must parse with zero
diagnostics. Parser invariant tests include 100k-deep `((((`, `[[[[`,
`{{{{`, unary chains, and nested generic arguments — each yields exactly
one *nesting too deep* diagnostic — and fuzz targets assert no host stack
overflow and no cursor rollback. Formatter tests pin the round-trip and
idempotence laws above.
