# Lexical structure

The character-level rules of rut source: files, comments, identifiers, the
keyword set, and the naming conventions.

## Source model

- Files are UTF-8, extension `.rut`. The document (`Doc`/`Source`) holds
  the original raw source untouched; the lexer parses it in place and
  never produces or owns a normalized copy. All spans — tokens,
  comments, AST nodes, diagnostics — and the line table index the raw
  text as given. Exactly one leading U+FEFF BOM is skipped once as
  trivia at scan start; a second leading BOM or a mid-file BOM is
  content — never an identifier or whitespace — and is rejected as an
  `unexpected character` diagnostic at its raw span.
- `\n`, `\r\n`, and lone `\r` are each one logical line break; line
  starts store the raw offset after the full break (`\n`/`\r\n` after
  its LF, lone `\r` after the CR). Token spans cover the raw bytes
  including `\r`. Decoded string and format-literal values still spell
  a line break as `\n`.
- Whitespace is ASCII space, tab, and the raw line breaks above. Any
  other Unicode space or punctuation scalar — NBSP, ideographic space,
  smart quotes — is an `unexpected character` diagnostic, not layout.
- String literals accept only the documented escapes:
  `\t` `\n` `\r` `\b` `\f` `\\` `\"` and `\uXXXXXX` (exactly six
  ASCII hex digits naming a valid Unicode scalar). Any other escape —
  including `\'` and `\0` — is an `unknown escape` diagnostic. Raw
  strings process no escapes; see [Literals and inference](literals-and-inference.md).
- Inside a format string's interpolation the lexer emits ordinary code
  tokens only (never a nested literal or string token): `r`/`f` are
  ordinary identifiers and `#` is ordinary source. A `"` closes the
  interpolation window at `{` without consuming the quote; the enclosing
  format body resumes on that quote — level 0 closes the format there,
  while level `n >= 1` closes only when the quote is followed by its full
  run of `n` `#`s.
- Diagnostics render control characters and U+FEFF escaped (`\n`, `\t`,
  `\u{7}`, `\u{feff}`, …), never raw: every diagnostic message stays
  single-line. The renderer escapes controls in snippets, expands tabs
  to 4-column stops, and reports columns in the raw text — see
  [Diagnostics](diagnostics.md).
- Comments are ordinary trivia: `// line comment` (ends before the raw
  line break, trailing ASCII space/tab trimmed) and `/* block comment */`
  (does **not** nest). There is no doc-comment concept — every comment
  has the same status, and a comment's interior strips only its `//` or
  `/*`/`*/` delimiters. An unclosed block comment is an
  `unterminated block comment` diagnostic and its consumed text is still
  recorded in the comment table. Between a comment and the next code
  byte only ASCII space, tab, and the raw line breaks are layout: NBSP,
  U+3000, and control bytes are code, not whitespace. A line comment is
  `attachable` when its raw line prefix after the optional leading BOM is
  empty or only ASCII space/tab.
- There is no off-side rule: statements end with `;` (required), blocks
  are braced.

## Identifiers and `$`

```text
ident := ident_start ident_continue*
ident_start := XID_Start | "_" | "$"
ident_continue := XID_Continue | "_" | "$"
```

The first character is Unicode `XID_Start` plus `_` and `$`; later
characters are Unicode `XID_Continue` plus `_` and `$` (implemented
through Unicode's XID tables). That admits `café`, `变量`, `λ`, `$`, and
`on_click$`; emoji, `©`, `±`, NBSP, smart quotes, ideographic space, and
a mid-file BOM are `unexpected character` diagnostics at their span.

`$` is an ordinary identifier character, valid anywhere in a name:
`on_mount$`, `viewport_size$`, `$temp`, `$x1`, even `$` alone. There is no
`$` punctuation token and no `$`-interpolation: a format string holds one
reference per `{ Trivia* Reference Trivia* }` (`Reference := 'self' | Path`)
— see [Literals and inference](literals-and-inference.md).

The **trailing** `$` is a naming convention, not a lexical category: it
marks *dispatch-inverted* members — anything a runtime fires or owns
rather than you calling it. Event props (`on_click$`), lifecycle hooks
(`on_mount$`, `before_destroy$`), subscription updates (`on_update$`),
watch controls (`start$`, `stop$`), engine atoms (`viewport_size$`), and
mutation handles generally. Never on functions *you* call, widget
builders, or types.

## Keywords

The keyword set is exactly:

| | | | |
|---|---|---|---|
| `let` | `const` | `if` | `else` |
| `while` | `for` | `of` | `return` |
| `when` | `enum` | `struct` | `interface` |
| `requires` | `import` | `export` | `function` |
| `public` | `static` | `async` | `await` |
| `host` | `__builtin_typeof` | `true` | `false` |
| `nil` | | | |

`host` is reserved and cannot name any identifier, member, field, parameter,
or label — it is owned only by the `host function` / `host async function`
linkage heads; every word lexes as an identifier token carrying its id in
the unit's name table (except `true`/`false`, which lex as `Bool`), the
parser compares ids (`rut_ast::sym::RESERVED_KW` is the keyword table),
and the parser's name gate is the one gate.

`const` is the binding head in both scopes: inside a body it is the
shallow reassignment opt-out, and at module scope it declares the
load-time constant (see
[Modules and visibility](modules-and-visibility.md)). It took `mut`'s
old seat in the table; the word `mut` itself is an ordinary identifier
now. Because `const` is a binding head, a binding may not be NAMED
`const` (`let const = 1;` eats the ordinary "expected a binding name"
error), while retired words like `null`, `var`, and `is` stay nameable.

Contextual words — ordinary identifiers elsewhere:

| Word | Special meaning |
|---|---|
| `type` | the alias introducer (`type Km = Meters;` — see [Type aliases and union bounds](type-aliases.md)) |
| `offer` | `offer function` at module scope publishes the function to the embedder — the old `entry` word is an ordinary identifier again |
| `self` | the explicit receiver, first parameter of an instance method |
| `new` | not special — the conventional construction-method name (`Rect::new(..)`) |
| `as` | the numeric cast (`x as uint32`) — numeric primitives on both sides, with the right-hand side a type-naming position (the typechecker rejects non-numeric types) — and the import alias (`import { a as b } from "…"`); in every other position an ordinary identifier |
| `from` | the edge's specifier word (`import { A } from "x"`) — an ordinary identifier everywhere else (spell `let from = …` freely) |
| `break` / `continue` | loop control — exit the loop / next iteration (see [Control flow and when](control-flow.md)) |
| `intrinsic` | the engine's linkage — `intrinsic function` / `intrinsic struct` / `intrinsic primitive`, legal only in `builtin` (see [Host functions](host-fns.md)) |
| `implement` | the head's interface clause — `struct C implement I, J { .. }` / `struct S implement I { .. }`, after the generics/`requires`; outside a type head the word is unclaimed (see [Interfaces and dispatch](interfaces.md)) |
| `primitive` | the boot vocabulary — `intrinsic primitive <boot> { .. }`, a top-level item legal only in `builtin` ([host functions](host-fns.md)) |

`Self` is a type-only word: it names the enclosing type in type positions
(`-> Self`, `?Self`, `[Self]`) and heads the `Self { .. }` record literal.
Outside those positions the one name gate reserves it, so value-position
`Self` (`Self`, `Self::x`, `let Self`) is refused by the ordinary
``expected <what>, found `Self` `` diagnostic and `f"{Self}"` by the
ordinary interpolation row — use `self` for the receiver or the struct's
own name.

`panic(message)` is an import-gated builtin function —
`import { panic } from "builtin";` resolves it — not a keyword.

There is NO reserved-word hard-ban left: every word the lexer scans is
an identifier token carrying its name-table id (except `true`/`false`,
which lex as `Bool`), and the parser's own keyword table decides what a
word means — by id, never by spelling. Words that are keywords in JavaScript or Rust — `switch`,
`match`, `null`, `var`, `delete`, `new`, `void`, `in`,
`private`, `extern`, `where`, … — are ordinary identifiers here:
`let null = 5;` is legal rut. So are the language's own retired
words: `use`, `mod`, `fn` and `pub` left the table for `import`,
`export`, `function` and `public` (the `private`/`void`/`in`
precedent) — `let fn = 1;`, `let pub = 2;` and
`function fn() { .. }` are all legal spellings. `function` is the one
function keyword — named declarations, anonymous closures, and the
function type all spell it — and `lambda`, `fn`, `def`, and `func` are
ordinary identifiers (`let lambda = 1;` and `let def = 3;` parse clean).
A module-scope line that still spells a retired introducer — `mod` or
`use` at an item head — eats the ordinary "expected a declaration" error
naming the word, and `let function = 1;` eats "expected a binding name" —
`function`, like `import`, `export` and `public`, is reserved.
The retired scalar spellings are ordinary identifiers too: `str`, `bool`,
`i8`..`i64`, `u8`..`u64`, `f32` and `f64` name nothing as primitive types —
the primitive type names are `string`, `boolean`, `int8`/`int16`/`int32`/
`int64`, `uint8`/`uint16`/`uint32`/`uint64`, `float32`/`float64` — and
`let str = 1; let bool = 2; let i32 = 3; let f64 = 4.0;` are legal.
`implement` is
head-contextual: the parser claims it only in a struct head's
clause position (`struct C implement I`); off the head it stays an
ordinary identifier — `let implement = 1;`, `let impl = 2;`,
`function implement()`,
`implement: int32` are all legal,
and a module-scope `implement` is not an item. `trait` is an ordinary
identifier too (name your pet snake `trait` if you like). The
parser-table words above (`const` included —
it heads a binding) keep their meaning only in the positions that
expect one; `const` in expression position degrades to an
unresolved-name error at resolution, not a parse diag. The heads the
statement grammar refuses by name are misplaced declarations:
`import` or `export` at a statement head is a top-level edge spelled
inside a body, and `public` there marks a struct member — one parse
diag each, the
[top-level edge law](modules-and-visibility.md#the-edge).

## Punctuation: `::` and `.`

Two separators, one law:

| token | role | spells |
|---|---|---|
| `::` | the path separator — segments of any **name-resolution** path | namespace heads, enum members, associated functions: `layout::Column`, `Light::Green`, `Rect::new(..)`, `math::PI` |
| `.` | **value access** on an expression | fields, instance methods, tuple indices: `p.x`, `v.push(..)`, `t.0` |

A path never spells `.`; a value access never spells `::`. Namespace
heads resolve the surfaces a file's import edges bound
(see [Modules and visibility](modules-and-visibility.md)); `Self` spells
the enclosing type inside its own body in type positions and as the head
of the `Self { .. }` record literal, never a value — the ordinary name
gate refuses it in every value/path position, so use the struct's own
name for `::` members (`Rect::new(..)`, not `Self::new(..)`) or `self`
for the receiver.

A member name rides its `.`'s own line: the name after a dot — a
tuple index (`t.0`) included — must be a non-reserved identifier on
that same line. A dot left trailing at end-of-line is the editor's
mid-typing shape (`p.` just before `p.x`): the parser recovers it as
an incomplete member — one diagnostic, the node stays at the cursor —
and never parses across the newline, so the next line's first word
stays the head of its own statement. A reserved word never names a
member: `p.const` is refused the same way a binding named `const` is.

## The async block

`async { .. }` — keyword before a block — is the async primitive: one
expression form whose evaluation mints the future (pure; legal in sync
code) and whose type is `Future<T>`
([async and await](async.md)). `async` before `function` is the declaration
sugar over it.

## Naming conventions (style, not enforced)

These casing and marker conventions are advisory style, not compiler laws:
the compiler accepts arbitrary identifier casing and attaches no semantics to
PascalCase or lower_snake_case — `function Upper`, `struct lower`, and
`type BadAlias` all parse and run as legal programs.

- **Types are PascalCase** — user types and parameterized types:
  `ArrFlow<T>`, `[T]`, `Weak<T>`, `opaque`, `LaunchedFutureHandle<T>`,
  `Point`, `Drawable`.
  Scalars and simple buffers stay lowercase: `int32`, `uint8`, `float32`, `boolean`,
  `string`, `bytes`.
- **Functions and methods are lower_snake_case** — `unwrap_or(d)`,
  `push(v)`, `checked_add(y)`, `string_len(s)`.
- **Construction is the record literal or a struct-method call; no
  call form exists.** A struct whose fields are all visible at the
  site is open — `Point { x: 1, y: 2 }` builds it directly. Sealed
  structs construct through their own struct methods: `Rect::new(3, 4)`,
  `Rect::from(other)`, `Version::parse(s)` — see
  [Structs and records](structs.md). A struct has NO call form:
  construction is a struct method (`Point::new(..)`) or a record
  literal (`Point { .. }`) where every field is visible; `Type(..)`
  refuses (v31 retired the `[constructor]` designation, and the
  newtype mint died with its positional grammar). Only the
  primitives' own type-method surfaces keep the other call forms:
  `bytes::zeroed(n)`, `bytes::from(a)`, `opaque(v)`, and the repeat
  `[v; n]` (see
  [Built-in generic types](builtin-generic-types.md)).
- The trailing-`$` marker is likewise style-only; the compiler attaches no
  semantics to it.
