# The frontend

The frontend turns source text into a checked-syntax tree: source (UTF-8) →
[lexer](#the-lexer) → tokens → [parser](#the-parser) → AST, with one
diagnostics model flowing out of every stage. It has no type knowledge —
resolution and checking begin in [the compiler pipeline](compiler.md).

The implementation is one crate, `rut-ast`, in three layers, each file
one owner: `src/lexer/` — the scanner (`span`, `token`, `diag`, and
the `source` base, with the `Lexer` and its per-concern impl files
beside it in one module) — `src/ast/`, the arena tree (one file per
node owner; `printer/` the tree renderer), and the parser itself (the
frame machine, one file per frame, and its expression engine) under
`src/parser/` (`rut_ast::parser`).
The frontend is pure Rust with no OS or engine dependency and is
wasm-compatible, so the same code runs in the CLI, the LSP, the
formatter, and the browser playground.

## The contract

Four invariants hold for any input, hostile included:

| | invariant | mechanism |
|---|---|---|
| C1 | **Flat AST** — nodes are plain records in per-kind slot-map arenas; children are typed `Handle<T>`s, never boxed pointers, built bottom-up. | [AST](#the-ast) |
| C2 | **No native recursion** — an explicit frame stack handles structure; expressions use an iterative operator/operand engine. Host stack use is constant regardless of input. | [parser](#the-parser) |
| C3 | **Depth budget, not stack exhaustion** — nesting over the budget is a normal diagnostic, never a host crash. | [depth budget](#depth-budget) |
| C4 | **Lookahead discipline** — every local decision peeks at most 4 tokens; no decision inspects tokens beyond bounded lookahead, and there are no balancing scans. The cursor is monotone non-decreasing for the whole parse, recovery included — there is no save-and-rewind. | [lookahead](#lookahead) |

The parse entry is one door over the one grammar: `Doc::parse(src,
names) -> Doc` — always a tree, no mode, no recovery switch;
diagnostics ride `doc.ast().errors()`. Source moves into the artifact
and the unit's name table is passed by `&mut` (the lexer names every
word into it; the store keeps no interner). The frontend is pure Rust with no OS
or compiler/engine state, so it is fuzzable and reusable in an LSP or
formatter.

## The lexer

- One flat `Tok` enum for literals, punctuation, and operators. Every word
  lexes as `Ident(IdentId)` — the lexer names it into the unit's table
  (`Lexer::new(src).run(names, &mut budget)`); `true`/`false` lex as `Bool`.
  A grammar word is a well-known row (`rut_ast::sym`), the parser compares
  ids and never spellings, and one table (`rut_ast::sym::RESERVED_KW`, ids)
  is the whole keyword set, shared with the LSP classifier. The lexer never
  hard-bans: the parser's one name gate
  refuses any reserved word used as a name. `host` is reserved and accepted
  only as the linkage head of `host function` / `host async function`
  (`of` is the contextual word in the for-of header). A word the grammar
  does not claim stays an identifier (`private`, `void`, `switch` —
  [keywords](lexical-structure.md)).
- Punctuation is a compile-time fixed-size DFA over the declarative
  operator table (dispatching on at most three bytes); `/` vs `//` vs
  `/*` resolves with one lookahead. Compound assignment operators are one
  token each (`+=`, `<<=`, …), so there is no munch ambiguity.
- Numeric literals: `0x`/`0b`/`0o`, `_` separators, and per-width suffixes
  (`uint8..uint64`, `int8..int64`, `float32`/`float64`). Unsuffixed integers default to
  `int32`, unsuffixed floats to `float32`.
- Comments are ordinary lexer trivia: every comment lands in the lexer's
  one `Comment { span, next_code, nl_after, attachable }` table; the
  parser consumes attachment metadata from that table and the formatter
  reattaches comments from the same table (no doc-comment concept).
  Comment layout metadata is ASCII-only: `next_code` skips space, tab,
  and raw line breaks (NBSP, U+3000, and controls are code; `u32::MAX`
  at EOF), and `attachable` requires an empty or ASCII space/tab line
  prefix after the optional leading BOM. An unterminated block comment
  keeps its consumed partial row and diagnoses `unterminated block
  comment`; inside a level-0 literal/interpolation a newline cuts it
  before the break, with the outer literal's unterminated row following.

### Format strings

`f"..."` is the one construct the lexer understands structurally:
interpolations hold references, not arbitrary expressions. The lexer
produces ordinary tokens inside each interpolation; the parser owns the
reference production.

```rust
struct FormattedStringTok { parts: Vec<FPart> }
enum FPart {
    Lit(String),                     // decoded like a plain string; {{ }} -> { }
    Interpolation(InterpolationTok), // InterpolationTok { span, tokens }
}
struct InterpolationTok { span: Span, tokens: Vec<Token> } // brace-inclusive; no synthetic EOF

enum FPartAst {
    Lit(String),
    Interpolation(Handle<InterpolationExpr>),
}
struct InterpolationExpr { span: Span, target: InterpolationRef } // span includes { }
enum InterpolationRef {
    Path(Handle<PathNode>),
    Self_(Handle<SelfNode>),
    Error(Handle<ErrorNode>),
}
```

The lexer pushes an `Interpolation` frame after `{` (not `{{`), lexes
ordinary code tokens only, records consumed comments in the one
`Comment` table and skips whitespace as trivia, and closes at the matching
`}` into `InterpolationTok { span, tokens }` (no synthetic `EOF`). It
never tokenizes a nested literal or string inside an interpolation:
`r`/`f` are ordinary identifiers and `#` is ordinary source (an
`unexpected character` row). A `"` closes the interpolation window as an
unterminated window anchored at `{` without consuming the quote; the
enclosing format body resumes on that quote — level 0 closes the format
there, and level `n >= 1` closes only when the quote is followed by its
full run of `n` `#`s. Otherwise (level `n >= 1` with a shorter `#` run)
the quote and its run are format content and the format body stays open;
once the format does close, the following source lexes at root. The cold
parse gives every token and the interpolation its source-accurate span
directly. The parser owns the grammar:

```text
Interpolation := '{' Trivia* Reference Trivia* '}'
Reference     := 'self' | Path
Path          := Ident ('::' Ident)*
Trivia        := whitespace | comment
```

A reference is a `PathNode` (`::`-separated, empty generics — `<` is a
parser diagnostic) or the receiver `SelfNode`; `Self` is reserved outside
its type and record-head positions, so `f"{Self}"` takes the ordinary
`an interpolation holds one reference — write {name}` row at `Self`.
Comments are trivia: they stay inside the raw `InterpolationExpr`
span but not in the reference. An interpolation never nests a string,
call, method, field, index, literal, operator, or format literal — the
lexer does not tokenize nested literals/strings inside an interpolation;
for a token sequence containing no `"`, the parser rejects the first
non-reference token once. Each non-quote invalid interpolation yields
exactly one located parser diagnostic at the offending token/opener (`an
interpolation needs a reference`, `an interpolation holds one reference —
write {name}`, `expected '}' to close interpolation`), its target is
`InterpolationRef::Error`, and the literal and following statements parse
clean. A quote inside an interpolation closes the interpolation
unterminated at `{` without consuming the quote; the format body resumes
on that quote (closing the format at level 0 or on a full hash delimiter
at higher levels, while an insufficient hash run stays format content and
keeps the body open). When that quote closes the format, the following
source lexes at root and may add cascade rows; the parser reports the
missing `}` at `{`. A lone `}` in the format
text is refused with ``unmatched `}` in format string — write `}}` for a
literal brace``; `{{` and `}}` are the literal-brace spellings. Only
documented escapes (`\t \n \r \b \f \\ \" \uXXXXXX`) are accepted;
`\uXXXXXX` requires exactly six ASCII hex digits naming a valid Unicode
scalar value, and any other escape (`\'`, `\0`, …) is an `unknown escape`
anchored at the backslash. Level 0 keeps the whole literal on one line — a newline
anywhere in its extent (including an interpolation or a comment there) is
the ordinary `unterminated format string`/`unterminated string literal`
at the opener; level `n >= 1` (`f#"..."#`, `r#"..."#`) allows newlines and
comments to span lines. See [Templates](templates.md) and [literals and
inference](literals-and-inference.md) for the surface semantics.

Raw strings `r"..."` carry no escapes — the body is literal bytes up to
the closing `"`: the FIRST `"` closes the string, `\` or not (to hold a
`"` in the body, bump the level — [literals and
inference](literals-and-inference.md)). The `#` count after the
`r`/`f` prefix is the literal's LEVEL: level 0 is single-line (a
newline inside the body is an *unterminated* diagnostic), and at level
`n >= 1` (`r#"..."#`, `f#"..."#`) the body spans lines and closes at
the first `"` followed by `n` or more `#`s — any shorter-`#`-run `"` is
content. The lexer's passive frame stack is `Root` / `Literal`
(`LiteralKind`: `Plain` / `Raw` / `Formatted`) / `Interpolation`, driven
by the single `scan_unit` loop; a literal frame carries its kind, opener,
own hash, level, output and format parts, and an interpolation frame
carries its level, opener, brace depth and ordinary token window. A
newline in a level-0 literal unwinds its frames to root mode with one
diagnostic (a pending interpolation window is discarded with the unwound
format literal — no `InterpolationTok` is emitted and no parser row
follows — while quote/EOF unterminated windows stay in the parts as
`FPart::Interpolation`).

### Depth budget

One budget makes C3 a law — `MAX_DEPTH = 64` (`rut_ast::lexer::MAX_DEPTH`,
defined in `rut-ast/src/lexer/span.rs`) — with no separate lexer or
expression budget. The parser is the sole depth authority: its structural
`Depth { n, at }` accounting emits the one `nesting too deep` row.

The metric is AST **node** parents (`MAX_DEPTH = 64`), not the number of
active grammar frames. A construct that introduces structural AST nodes
counts one level per parent node: `if (...) { ... }` contributes 2
(`IfNode` + its body `BlockNode`; the same holds for `while`/`for` bodies,
and each `when` arm block contributes its own `BlockNode`), a terminal leaf
init counts 1, left-deep binary chains count their Pratt AST parents, every
field/index/method/assert postfix link counts its node, and type syntax
(`?`, `[T]`, tuple, `fn`, union, generic argument) counts each wrapper. A
format string counts its one structural `FStrNode` parent and each
interpolation reference is its `PathNode`/`SelfNode` leaf child.

The worked formula for a function whose body wraps `N` nested `if` bodies
around a `let` with a leaf init is
`1 (function body Block) + 2N (If + Block) + 1 (let init) <= 64`, so
`N = 31` fits exactly and a 32nd nested `if` (or `while`) is one
`nesting too deep` row. The lexer's explicit context frames stay iterative
and emit no depth verdict — depth is the parser's one authority.

A depth hit emits exactly one `nesting too deep` diagnostic per file at the
offending opener/operator/link, returns a shallow fenced node
(`Done::Fenced`), and every enclosing frame absorbs it as a completed
shallow child — no `expected an expression` cascade. The frame machine and
operator engine themselves use constant host stack.

Downstream lanes that still bound a recursive walk use the same AST-node
metric and constant: the compiler's `Flow::descend` (statements,
expressions, blocks), the type resolver, wasm lowering/emission, the
formatter printer (a `nesting too deep` refusal), and the LSP inlay and
type-inference walks. Over-depth answers the lane's ordinary error or
absence, never a panic or host stack overflow. The AST printer, the
name inventory (`DeclMap::name_positions`) and the locals pass — the
LSP's per-file records — are total walks over
the parser-accepted tree — no depth cap, no truncation placeholder and no
`MAX_DEPTH` guard — so every parser-accepted document is traversed
completely.

## The parser

One loop over the token slice drives two mechanisms:

- A **frame stack** handles structure — one frame kind per grammar rule
  (`Module`, `Block`, `Pattern`, `When`, `Lambda`, …).
  A rule that needs a child pushes a frame; a completed frame pops and hands
  its handle to the parent.
- An embedded **Pratt engine** handles expressions — an operator stack plus
  an operand stack of handles. Binary and assignment steps push an
  operator; reductions pop operands and push one node, bottom-up.

There is no grammar generator and no left-recursion handling. Binding
powers, loosest to tightest:

| prec | assoc | operators |
|---|---|---|
| 1 | right | `=` `+=` `-=` `*=` `/=` `%=` `&=` `\|=` `^=` `<<=` `>>=` (target must be a path or index) |
| 2 | left | `\|\|` |
| 3 | left | `&&` |
| 4 | left | `==` `!=` |
| 5 | left | `<` `>` `<=` `>=` |
| 6 | left | `\|` `^` |
| 7 | left | `&` |
| 8 | left | `<<` `>>` |
| 9 | left | `+` `-` |
| 10 | left | `*` `/` `%` |
| 11 | left | `as` — numeric cast; the RHS is a type-naming position |
| 12 | right | unary `-` `!`; prefix `await` |
| 13 | left | postfix: `.name`, `.name::<..>(..)`, `(..)`, `[..]`, `!` (the nil assert — tightest, chains freely: `f!.x()`, `f![i] = v`, one `?` layer per `!`) |

Postfixes chain in one loop, so `p.value.x` and `arr[i].push(x)` compose
without special cases. The assert `!` rides the same loop — `f!.x()`,
`f![i] = v`, `let v = f!; f"{v}"`; one `!` peels one `?` layer. `as` is the only
cast; `__builtin_typeof` is the type vocabulary's raw-id word — a
compiler internal, spellable only inside the engine package (`builtin`); user code
asks the static question through `is_same_type::<T, U>()` (see
[Reified types and layout](reified-types.md)).

### Lookahead

rut's grammar makes shallow peeking enough: statements are keyword-led,
`{` never starts an expression, imports are flat, and paths are
`::`-separated (one `Colon2` token between segments, looped in the atom
stage — no lookahead).

| decision | mechanism |
|---|---|
| item dispatch | peek 1 (`import` `export` `const` `enum` `struct` `interface` `function` `type`) |
| statement vs expression-statement | peek 1 (leading keyword) |
| `for`-of vs C-style `for` | peek 4: `for ( let Ident` then `of` vs `=` |
| instance vs struct method | peek 4: `function Ident ( <self? …>` |
| record literal vs path expression | peek 2: `Ident {` ⇒ literal (a turbofish head parses its `::<...>` suffix, then `{` ⇒ literal) |
| closure vs grouping | peek 1 after `function`: `(` ⇒ closure; a bare `(` is grouping/tuple |
| value generic suffix | peek 1 after `::`: `<` ⇒ explicit value generic arguments; otherwise `::` continues the path |
| `when`-arm body form | peek 1 after `->` (`{` ⇒ block arm, else expression arm) |
| `if` atom vs statement | peek 2: `if (` in expression position ⇒ the if ATOM (statement-leading `if` is claimed by the statement grammar first) |
| postfix loop step | peek 1 (`.` `(` `[` `!`) |
| assignment target | no lookahead — parse, then validate |

Every decision is bounded lookahead — at most 4 tokens (most peek only
1–2). The ambiguous expression constructs each carry a leading keyword or
marker, so no decision inspects tokens beyond bounded lookahead and there
are no balancing scans:

- **Closures begin with `function`.** `function` followed by `(` (peek 1)
  opens an anonymous closure; a bare `(` in expression position is always
  grouping or a tuple (`(a)` groups, `(a, b)` is a tuple, `()` is the
  ordinary `expected an expression` error). There is no `=>` token; `->`
  is only the function/function-type return arrow.
- **Value generic arguments are turbofish `::<...>`.** A generic
  application in value position marks its type arguments with `::` —
  `Box::<int32>(...)`, `decode_json::<[DocRow]>(doc)`,
  `reflect::Value::of::<int32>(5)`, `v.get::<int32>()`,
  `map::<string, int32>{ "a": 1 }` — and the `::` + `<` pair decides the
  suffix directly. Type positions (`Box<int32>`, `map<string, int32>`,
  `Future<(uint32, T)>`), generic declarations (`function f<T>(..)`), and
  pattern paths (`Foo<T>(x)`) keep `<...>`: their grammars have no `<`
  comparison, so their `<...>` is unambiguous. `Box<int32>(1)` in
  expression position is therefore an ordinary comparison
  (`(Box < int32) > 1`), never a generic call; nested closing brackets
  still split `>>` in `expect_gt` (`Box::<Box<int32>>(x)`).

Peeking is read-only; save-and-rewind is not — the API does not exist, so
the monotone-cursor invariant (debug-asserted) cannot be violated, even
during error recovery.

### Recovery

Within a file the parser resynchronizes at `;`, `}`, or the token after a
balanced block and keeps parsing — a file yields many diagnostics, not one
(the one panel budget: at most 32 retained rows plus one summary row,
and once the budget overflows a list whose last slot is already an
`Error` drops the fences that follow — a dropped fence lands nothing).
Resync only ever skips forward. Every
consumed opener owns its closer: an unclosed `{` at end of file — or a
module-item head at a statement boundary while a block/type body is open —
is one opener-anchored diagnostic
(``unclosed `{` — expected `}` before end of file``) attached to the
opening brace; recovery keeps a shallow fenced node instead of silently
closing it or cascading expression errors, and the module item parses at
module level.

Two rungs are laws. The **let rung**: a `let`/`const` whose name parsed
keeps its node — a real `LetStmtNode` with the damage in its `Error`
slot (the init, or the missing `=`); the statement keeps its binding
and the next statement parses clean, with no typed/untyped distinction.
Within the let rung, the **initializer law**: a fault at the
initializer's first token is one error (`let x = Self.foo;`) — the
statement owns that token, the hole carries the row, and the binding
survives; only an initializer that consumed a token may leave its
fault token to begin the next statement.
The **closure statement**: `function (` in statement position is the
closure expression, never a module-item head (the one head table
answers `ItemHead::None`), so an anonymous closure parses clean inside
a body.

The **envelope law** says what a recovered node spans: a node's span
is the envelope of its own tokens and its slots. A missing operand is
an empty slot — `let x = 1 + ;` gives the hole a zero-width span at
the cursor, never the whitespace gap ahead of it. A body that lost its
`{` still spans what it holds — `function f() -> () { }` keeps the
recovered statements inside a block that covers them, and a body that
holds nothing spans nothing. Every error node carries its row while
the panel is open — the fence that marks the damage carries the
diagnostic that caused it; once the panel's 32-row cap has
overflowed, a landed fence marks where rows were dropped.

## One grammar

There is one parse mode — every file parses the same grammar, and the
one entry is `Doc::parse`; there is no
per-lane mode or recovery switch. `host` is a reserved word, accepted
only as the linkage head of `host function` / `host async function`: a
bodiless function declaration the AST keeps as an ordinary `FnNode` whose
linkage is `Host` and which carries no body. The compiler lowers each row
as an ordinary host demand/row regardless of visibility (`export` only
adds the row to the package's rut-facing export surface; a package-private
host row still lays its demand and needs no `public` on the provider
side). `intrinsic primitive` rows are builtin's boot vocabulary, legal
only in `builtin`'s source. The full surface and how providers bind at
boot live in [Host functions](host-fns.md).

Declarations-only module scope is enforced by the parser itself: a
statement at module top level is a syntax error, not a semantic one. The
mirror holds with the same force — an edge is a top-level declaration:
the statement grammar refuses an `import`, `export` or `public` head inside any body
with one diagnostic and fences the line in its block, so the body's
other statements still parse whole. The
grammar itself is specified in [Lexical structure](lexical-structure.md)
and [Modules and visibility](modules-and-visibility.md).

## The AST

The artifact is the `Doc`: one file's raw source text, its token stream,
and the capsule `Ast`, all for that file (`Doc::parse`). Spans index the
raw source as given; the lexer handles one leading BOM and `\n`/`\r\n`/
lone `\r` logical line breaks in place.
`Ast` stores pure structure — one private slot-map arena per node kind,
the root handle, and the ordered flat diagnostic panel — with no source
text, no tokens, no interner, and no derived index. Nodes are
plain records built whole with their spans and doc data; children are
typed handles (`Handle<T>` / `Ref` slot enums whose error variants carry
`Handle<ErrorNode>`). A node's structural children are declared once,
beside the node, as its `NodeChildren` impl (expression nodes in
`expr_children`, the expression slot's home); every walker's recursion
rides the public `children` doors, and a new node kind cannot exist
without one. Handles are stable for the tree's lifetime:
the arena is append-only and a handle always reads its one fixed node.
`Doc` is immutable after `Doc::parse` — changing text means parsing the
new text into a fresh `Doc` (`Document::sync` is a cold reparse). Its
read doors answer questions — `text(span)`, `line_of`, `line_span`,
`tokens_in(span)`, `name_at(pos)` — and no storage is handed out.

The node vocabulary is flat-re-exported from the crate root: item nodes
(`ImportNode` for both `import` and `export … from`, `ModuleConstNode`,
`FnNode`, `StructNode`, `InterfaceNode`, `EnumNode`, `AliasNode`,
`PrimitiveNode`), statement nodes (`LetStmtNode`, `IfNode`, `WhileNode`,
`ForOfNode`, `ForCNode`, `ReturnNode`, `BreakNode`, `ContinueNode`,
`WhenStmtNode`), expression nodes (`LitNode`, `PathNode`, `SelfNode`,
`TupleNode`, `RecordLitNode`, `ArrayLitNode`, `ArrayRepeatNode`,
`LambdaNode`, `WhenExprNode`, `IfExprNode`, `AwaitNode`,
`AsyncBlockNode`, `TypeidNode`, `CastNode`, `CallNode`, `MethodNode`,
`FieldNode`, `IndexNode`, `AssertNode`, `UnaryNode`, `BinaryNode`,
`AssignNode`, `BlockNode`, `FStrNode`, `InterpolationExpr`), pattern nodes,
and type nodes (`TyPathNode`, `SelfTyNode`, `TyFnNode`, `TyOptNode`,
`TyArrayNode`, `TyTupleNode`, `TyUnionNode`). A node that has a name
carries `Name { ident, span }`: the id compares within the unit's own
table and the span's slice in the owning `Doc` renders
(`Doc::text(name.span)`). Visibility is derived from the spanned
`ModifierNode` records a declaration carries (`modifiers` — by value,
not arena nodes), never stored as a duplicated flag.

`InterpolationExpr` is a real arena node (`NodeKindId::Interpolation`,
`plain_alloc!`) and not an `ExprRef`: its `span` is brace-inclusive and
its `target` is `InterpolationRef::{Path(Handle<PathNode>),
Self_(Handle<SelfNode>), Error(Handle<ErrorNode>)}`. `PathNode`/`PathSeg`
spell `::`-separated paths — dotted access is `FieldNode`, never a path,
and interpolation paths carry empty generics. `SelfNode` is only the
receiver `self`; `SelfTyNode` owns type-position `Self` (including the
`Self { .. }` record-literal head), and `Self` is a non-name everywhere
else — the ordinary name-gate/path/interpolation diagnostics reject it
(``expected a path segment, found `Self` `` in value position,
``expected a binding name, found `Self` `` in a binding, and the
interpolation row in `f"{Self}"`). The one expression child enumeration (`rut_ast::expr_children`) is
exhaustive over every `ExprRef`; an `FStrNode` yields each interpolation
target (`Path`/`Self_`/`Error`).

The AST keeps no interner: the lexer names every word into the unit's
table, passed by `&mut` — the formatter run's, the LSP world's; in the
compiler, the package's own table (`Pkg.names`), and each compile copies
it. A tree name takes its id from its token, and the parser interns only
a synthesized spelling (the tuple-field index). An id names a row of ONE table, so ids compare inside that table and
only there; `Name::in_names` is the one door between two tables (it
interns the spelling the `Name` carries; `Name` is the compiler-owned
row label in `rut-compiler`'s private vocabulary, while the table itself
— `Interner`, `IdentId` and `sym` — lives in `rut-ast`). The table is
one-way: text enters by `intern`, ids answer `lookup`, and no code reads
a name's spelling back out of an id. A row that speaks carries
`Name { id, text }` — the id compares, the text was rendered once, at
mint, from a source span or from the row's own structure. The well-known
range is answered first by a compile-time index over the fixed well-known
table (`rut_ast::sym`: `self`, `Self`, `nil`, `iterate`, the primitive
members, the primitives, …), so a fresh `Interner` allocates nothing and
the well-known ids are the only ids that mean the same in every table, and special names
compare as `IdentId` equality, never by text.

The generic read doors live on `Ast`: `root()`, `errors()`,
`is_clean()`, `span_of(h)`, and `is_incomplete(h)`. The tree geometry —
`node_at(pos)`, `parent(h)`, `ancestors(h)` — lives on `TreeIndex`, a
derived pass the consumer that needs it builds once per tree version
(`TreeIndex::build(ast)`) and stores in its own record (the LSP's
per-file record); the tree itself carries no index. The tree is
sealed — consumers read nodes through
handles with the store as context (`h.get(ast)`) and cannot reach the
arenas.

What the grammar does **not** contain: no `class` declaration (an
ordinary identifier), no `new`, no `switch`/`case`, no `?.` or `??` —
those words are ordinary identifiers, and a stray postfix `?` draws the
ordinary error ladder. There are no paren nodes either: the parse's
grouping *is* the tree.

## Diagnostics

```rust
struct Diag { span: Span, message: String, file: Option<String> }
```

One budget flows from the lex to the panel: `Doc::parse` creates ONE
`DiagBudget` per document — the lexer pushes its rows into it
(`Lexer::run(names, &mut budget)`), the parser takes it by value and joins its
rows, and `finish` seals the panel that `ast.errors()` answers. The
budget dedups exact `(file, span, message)` rows at push time, keeps at
most `DIAG_MAX = 32` rows, keeps the first *nesting too deep* row past
the cap (it evicts the last retained row), and appends exactly one
summary row when anything was dropped.

One renderer serves every frontend stage: a primary `error:` line, the
rustc-style `--> file:line:column` arrow (1-based line and char column), and
the caret line under the span, all over byte offsets
(`rut_ast::lexer::diag::render_diags` / `render_diags_grouped`). The label
is the package/session label (`pkg` while unique, else its package key)
for `rut run`/driver diagnostics, `label/<module>` for a child module,
or the real input path from `rut fmt` and `rut dump`. Rendering dedups
exact `(file, span, message)` rows, sorts by `(file, span start, span hi,
message)`, and groups by file, so multi-file output is stable. It is bounded:
at most `DIAG_MAX = 32` rows plus the one summary row `error: too many
errors — stopped after 32; further errors suppressed`, a 160-column
snippet window around the span, messages truncated at 200 characters with
`…`, 4-column tab stops in snippet and caret, escaped control characters
and BOMs, raw-source columns, and a 64 KiB total cap
([Diagnostics](diagnostics.md)); a diag with no file of its own spells the
fallback `--> line L, column C`, or the bare `error:` line when no source
text is present either. Diagnostics name the user's construct in rut
spelling and never render an internal id/handle: for example *expected
`pkg` in export(..)* (or *expected `pkg` in public(..)* on a member) for
an unknown visibility scope; *struct `Circle` is sealed here — field
`_sealed` is not visible; a record literal needs every field visible
(construct through `Circle`'s struct methods)* for a record literal whose
site cannot see every field. Suggestions are verified against the same
resolution/export/binding facts as the check ([Diagnostics and
suggestions](diagnostics.md#messages-and-suggestions)).

The compile stops before emission if any diagnostic exists — a module
with diagnostics never produces emitted wasm. See
[Diagnostics, traces, and symbolication](diagnostics.md) for the runtime
half of the story.

## The formatter

`rut fmt` (crate `rut-fmt`, CLI subcommand) reprints a parsed-clean module
from the AST:

- **Comment table reattachment** — the lexer records every `//` and
  block comment in its one `Comment` table; the formatter turns those rows
  into positional runs and reattaches them verbatim: trailing runs go on
  their element's line, own-line runs at the enclosing indent. Comments stay attached to the
  syntactic element/container they occupy — trailing same-line comments on
  the preceding token, own-line comments at their container position,
  comments inside an empty block/arm inside that block/arm, comments
  after an arm's comma at arm-list level before the next arm; none migrates
  into an unrelated branch or expression.
- **Literals print verbatim** — a paren is kept exactly where the bare
  spelling would not re-parse to the same node; literals (numbers, strings, raw
  strings, f-string template text) reprint VERBATIM from their source
  spans: `0xF8FAFCFFuint64`, `1_000_000`, `2.50`, `"\u000041"`, and raw hash
  levels survive exactly. Every interpolation is reprinted VERBATIM from
  its `InterpolationExpr.span` source slice (braces, trivia and comments
  preserved) — the formatter re-derives nothing else.
- **Tested invariants** — every corpus file formats, reparses clean, and is
  idempotent (`fmt(fmt(x)) == fmt(x)`); probe programs run through the full
  pipeline before and after formatting and log identical output.
- **Refusal law** — a source with diagnostics is refused: rendered
  diagnostics, exit 1, nothing rewritten; the refusal reads
  `fmt: <path> refuses — the source does not parse clean:` and never
  guesses a missing brace. A directory run validates every file in memory
  before any write; writes are temp-file-in-same-directory + rename, and
  any refusal leaves all files untouched. Symbolic links are refused
  (exact message in [the CLI](cli.md)).
- **Style is the package's** — the nearest ancestor `rut.jsonc`'s
  `style` block sets `indent_width` and `max_width` as **quoted decimal
  strings** (`"indent_width": "2"`, `"max_width": "40"`): `indent_width`
  is `1`–`8` and `max_width` is at least `20`; defaults are `"4"` and
  `"100"`. Unknown style keys are ignored at the manifest layer. A known
  key with a non-string value (such as an unquoted number) is a manifest
  error naming the manifest and the key (exit 2, on every lane); a quoted
  value that is malformed or out of range is a formatter error naming the
  manifest and the key (exit 1); no manifest means defaults. See
  [Project structure and rut.jsonc](project-structure.md).

## Testing

The corpus is the conformance suite: every `.rut` file under
`examples/`, `pkgs/`, `crates/rut-driver/builtin/`, `benches/workloads`,
`demo/src/examples`, and the playground classic must parse with zero
diagnostics. The regression net is the **tree golden**
(`tests/tree_golden.rs`): every corpus file, a deterministic fuzz
set, and the hand-written recovery shapes (keys `shape/000` through
`shape/113`, one per shape) are hashed over the whole observable read
— the printer's frozen JSON, the diag panel, and the tree index's
whole geometry answer — against a committed fixture, so a
restructuring change proves its reads byte-identical
(`RUT_AST_TREE_GOLDEN=write` rewrites the fixture after a deliberate
behavior change). The **JSON oracle**
(`tests/tree_oracle.rs`) cross-checks the one edge declaration: the
printer's frozen bytes are the independent derivation of the tree, and
the public `children` doors must reach exactly the printed nodes — per
position (`node_at`'s minimal-width winners), per ancestor chain, per
node count, and per subtree. Parser invariant tests include 100k-deep
`((((`, `[[[[`, `{{{{`, unary chains, and nested generic arguments —
each yields exactly one *nesting too deep* diagnostic — and fuzz
targets assert no host stack overflow and no cursor rollback. The
parser also audits itself at its two boundaries in debug builds:
`Parser::new` audits the whole token stream once (never empty; every
span inside the source on char boundaries; ordered and
non-overlapping; `Eof` at `[len, len]`) and `Parser::parse` ends with
one whole-tree audit (spans ordered and inside the source, child
inside parent, every `ErrorNode` carrying a row — or, once the
panel's 32-row cap has overflowed, marking where rows were dropped).
Formatter tests pin the round-trip and idempotence laws above.
