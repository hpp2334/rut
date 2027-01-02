---
name: Coding Rule
description: The coding laws of this repo — read before writing, editing, or reviewing any source file, cutting a module or a type, writing a constructor, adding a field, a table or a door, or refactoring. Seven laws judge every shape. Construction scope — a value that takes more than one statement to build is built inside the scope of its own binding (a block expression or a named function), so a function body reads one step per named value and a construction's scratch never enters the caller's frame. Ownership — an artifact holds exactly what its construction produced: no lazy cell or placeholder field the constructor leaves empty; a derived pass belongs to the consumer that asks and is stored in that consumer's record, never inside the artifact. Organize by owner, not by action — a module is an owner (a type with its doors), never a pass, a verb, or a bag of free functions; a door moves to the owner its first parameter names unless that owner does not owe the answer. Single source of truth — a fact has one home (one field, one function, one table); everything else reads it, is handed it, or is a consumer's record built from it and rebuilt when it changes; "keep in sync" is a violation, never a maintenance note. The struct is the subject — an owner that drives a process (the `Parser`, a tree walk) owns its verbs: a caller addresses the instance (`Parser::new(..).parse()`, `p.item_head()`), never a free function that drives the owner, and the owner's inputs are its constructor's parameters; a function over a value (a record, an enum, a row list) is not a subject and stays free. Asserted invariants — in the core modules (ast, abi, compiler, runtime and their kind) a relation the types cannot carry (cursor bounds, char boundaries, ordering, ownership, arithmetic bounds, loop progress) is stated where it can break as a `debug_assert!` whose message is the invariant in words; the lexer is the reference. An owner's state is private — a field of an owner (the `Parser`, an actor, a capsule) is private and its readers ask a door that carries the relation; a `pub(crate)` field is dispersion — every reader re-derives the relation and the invariant loses its home (cohesion and convergence). Each law names its forbidden shapes and its tell; AGENTS.md's "Precision" section is the companion law on invariants and defensive code.
---

# Coding Rule

Seven laws judge the shape of code in this repo. They are review laws —
there is no gate — so a reviewer names the violating shape and the shape
the law asks for. Read them before writing a function, a constructor, a
module, a field, a table, a door, or a review. The companion law, on
defensive code, is AGENTS.md's "Precision" section and stays there (code
comments and plans cite it by name); law 6 states the assertion law in
the lexer's form and cites its lines (paths under `crates/rut-ast/src/`).

## 1. Construction scope: a value is built in the scope of its binding

A function body reads as one step per named value. A value that takes
more than one statement to build — an accumulator plus a loop, a few
intermediate `let`s — is built **inside the scope of its own binding**:
a block expression whose value is the binding, or a named function. The
construction's scratch (its `let mut` accumulator, its loop variable,
its temporaries) never enters the caller's frame, and the outer name is
not `mut` (a name that later steps still mutate is a resource shared by
steps, not a construction, and is spelled as such). This is the
statement-level form of AGENTS.md's stage-capsule law ("a loop's own
state is a local"): there the state is a stage's, here it is one value's.

```rust
// a body reads one step per value
let tree = AstPrinter::tree(&doc);               // a named construction: a door …
let panel = {                                    // … or a block
    let mut panel = Vec::new();
    for d in &lex_diags {
        panel.push(d.span);
    }
    panel
};
```

- A block when the construction has no name beyond its binding; a
  function when it has one (`TreeIndex::build`, `AstPrinter::tree`),
  carries a doc comment, or is asked for twice
  — and under law 5 a door is written on the type that owes it.
- **Not a violation:** a function whose single return value is built by
  its own algorithm (the function body IS the scope); loop-carried state
  used across iterations; a pure sequence of effects on `self` that
  produces no value; a `match` arm whose block evaluates to its result —
  unless the arm is longer than a dozen lines, computes several values,
  and ends by assigning them to loop-carried variables (that arm is a
  named function waiting for its name).
- **Forbidden:** a construction's statements interleaved with the
  caller's unrelated steps — `let mut acc = Vec::new(); for .. {
  acc.push(..) }` sitting at function scope between two other steps; a
  scratch name (`h`, `tmp`, `out`) visible to the whole function but used
  by one construction; an accumulator whose only consumer is one later
  binding; a struct literal whose fields are computed by a run of loose
  statements above it.
- **The tell:** deleting a binding would take a run of statements with
  it — that run is the binding's construction and belongs inside it;
  reading one `let` needs the statements above and below it — the
  function is missing a scope.

## 2. Ownership: an artifact holds exactly what its construction produced

A constructor answers a complete value. Every field of that value is
there because the constructor filled it; nothing is an empty cell waiting
for the caller's first read. A pass DERIVED from an artifact — and that
only some consumers ask for — belongs to the consumer that asks: it
is an associated function of the consumer's type over the artifact
(`TreeIndex::build(&ast)`) whose result the consumer stores in its own
record, built once when that record is built (the LSP's per-file record,
beside its `DeclMap`). The cost
argument ("the compiler would pay for an editor pass") is answered by
ownership, never by laziness: the consumer that needs the pass builds
it; the one that does not never sees it.

```rust
// an artifact: three fields, each built by the constructor that answers it
pub struct Doc { src: Source, toks: Vec<Token>, ast: Ast }

// a derived pass: the consumer builds it once and stores it
let index = TreeIndex::build(doc.ast());     // not Ast.index: OnceCell<..>
let locals = Locals::over(doc);              // not Doc.bindings: OnceCell<..>
```

- **Forbidden in an artifact:** a `OnceCell`/`OnceLock`/`Lazy`/`RefCell`/
  `Cell` field the constructor leaves empty; a `Default::default()`/
  `Vec::new()`/`None` placeholder for a value the constructor does not
  have; a door documented as "computed on first read" that mutates
  `&self`; a derived pass that reaches back into the artifact to make
  itself computable (`compute(&doc)` called from inside `Doc` — the
  chicken-and-egg that made the cell lazy in the first place).
- **The tell:** a field initialized to an empty cell or a default in the
  one constructor; a constructor whose struct literal carries a field it
  never computed; an `&self` method that writes.
- Eager state every consumer needs (the token stream, the line table,
  the comment table) is part of the artifact and is built by its
  construction.

## 3. Organize by owner, not by action

A module is an owner: a type (or one closed set of records) with its
doors, named for what it holds (`ast/`, `document.rs`, `sym/`,
`parser/` — the `Parser` and its frames). A pass, a verb, or a bag of
free functions owns nothing and is not a module. A question about an
owner's data is a door on that owner (the expression slot's children
live with `ExprRef`); a derived inventory is the consumer's record (law
2).

- **The tell:** a file whose name is a plural noun or a verb and whose
  `pub` surface is only functions; a module with no `struct`/`enum`/
  `trait` of its own; a free function whose first parameter is the type
  that should have owned it.
- A door moves to the owner its first parameter names — unless the
  owner does not owe the answer. `fn name_positions(ast: &Ast)` is not a
  module; the tree does not owe the LSP a name inventory, so it is not
  `Ast::name_positions` either: the LSP builds it into its own record
  (`DeclMap::name_positions`).
- A record produced only by a pass and read only by one consumer lives
  with that consumer (`Binding`, the locals pass's row, owned by the
  LSP's `Locals`).
- The forbidden shape, concretely (both retired — the moves landed):
  `src/names.rs` (one function, no type) and `src/bindings.rs` (a pass
  plus a tree question that belongs to the expression slot) — each read
  only the tree and served only the LSP, so both moved to the LSP's
  per-file record (`DeclMap`, `Locals`).

## 4. Single source of truth: a fact has one home

A fact — a datum, a rule, a table, a predicate — is spelled once: one
field of one owner, one function, one table. Everything else that needs
it either reads that home, is handed its value explicitly, or is a
record the consumer builds FROM that home (law 2) and rebuilds when the
home changes. Nothing is a second copy kept in agreement by discipline:
"keep this in sync with …" is the confession of a violation, not a
maintenance instruction.

```rust
// one storage: the visibility is a read of the modifier chain, never a field
pub fn vis(&self) -> Vis { item_vis(&self.modifiers) }     // no `vis: Vis` to go stale

// one spelling of a rule: callers ask the table's own door on its answer
if p.item_head().is_decl_head() { .. }   // never a second `matches!(p.item_head(), ..)` in a frame

// a derived record names its source and dies with its version
let index = TreeIndex::build(doc.ast());   // rebuilt when the file's doc is
```

- **One storage.** A datum lives in one field. Views of it are derived
  on read or handed down as a value (a stage boundary passes a named
  record, never a second derivation of the same fact).
- **One spelling of a rule.** A question has one function that answers
  it and one table it reads; callers ask, never re-spell. A wrapper, an
  alias or a "convenience" copy of a door is a second spelling.
- **Derived records have a source and a lifetime.** A consumer's record
  built from an artifact names that artifact in its constructor and
  lives exactly as long as that artifact's version; an artifact never
  stores a derived view of itself (law 2).
- **Make the copy impossible to forget.** Where every variant of a fact
  must exist, a table or a macro forces it by arity (`arenas!` stamps
  the id, the store and the label of every kind; a `match` over a closed
  enum is exhaustive) — never a checklist in a comment.
- **A second spelling is a test, not production.** An oracle that
  derives the same answer independently (the JSON printer against the
  edge doors) exists to cross-check the one home; it lives in `tests/`
  and says so.
- **Forbidden:** two fields, tables or function bodies that agree
  today; a "cache"/"memo" of something its owner can recompute; a
  mirrored flag beside the chain it folds; an edit that must land in N
  places for one fact; `// must match X` and `// keep in sync`
  comments; a copy kept "for safety".
- **The tell:** a diff that touches the same fact twice; a reviewer
  asking "which of these is right?"; a struct carrying both the raw
  chain and a flag folded from it; a function whose first line restates
  a constant defined elsewhere.

## 5. The struct is the subject: an owner that drives a process owns its verbs

Some types are **actors**: they hold the state a multi-step process
drives — `Parser` (cursor, frames, budget, arenas), `Lexer` (cursor,
frames), the compiler's `Compile`, the printer's tree walk (its id
counter). An actor has no free functions: everything that drives its
state is its method and the caller addresses the instance —
`p.sync_item()`, `p.item_head()`, `self.item_dump(doc, r)`. Work that
needs several inputs before its first step is an actor first: the
inputs are the constructor's parameters and live in its fields, the
steps are methods —
`Parser::new(src, toks, lines, comments, names, diags).parse()`, not
the same inputs as a free entry function's parameter list. Walk state
threaded through call after call (`next: &mut u32`) is the owner's
field. This is the call-site half of law 3: law 3 says where a door
lives, this law says the caller reaches it through its owner —
AGENTS.md's stage-actor law ("a verb lives on the actor that owns the
state it drives"; `self` is the subject) is its compiler instance.

**The test is what a function drives, not what it takes.** A function
that holds no state of its own and drives one actor's state — moves its
cursor, writes its tables, threads its walk — is that actor's door,
whatever file it sits in. A function over a **value** is a helper and
stays free: a plain record, an enum, a slot read through the store, a
list of rows, text or numbers. Not every struct is a subject.

```rust
// an actor's door is addressed to the actor
let ast = Parser::new(src, toks, lines, comments, names, diags).parse();  // the verb on its owner, not a free entry over its inputs
if p.item_head().is_decl_head() { .. }                                      // not is_decl_head(p)
let tree = AstPrinter::tree(&doc);                                            // the walk's counter is the printer's field

// functions over values stay free
fn vis_tag(v: Vis) -> &'static str { .. }
fn ty_ref_depth(ast: &Ast, ty: TyRef) -> Depth { .. }
fn push_part(state: &mut LiteralState, part: FPart) { .. }   // a state record the Lexer drives
```

- **When the actor does not owe the answer** (law 3), the door belongs
  to the consumer that owns the operation and the value becomes its
  data: `Doc` owes no printer dump, so the walk is
  `AstPrinter::item_dump(&mut self, doc, h)` — and its counter `next`
  is the printer's field, never a `&mut u32` through every call.
- **A capsule's door may take its actor as context.**
  `Frame::step(&mut self, p: &mut Parser)` drives the frame's own stage
  and `Handle::get(self, ast)` reads through the store (AGENTS.md:
  behavior lives on nodes and handles with the store as ctx).
- **A capsule inside an actor owns its entry and its policy.** The
  parser's frames are the `Parser`'s state (its frame stack), and each is a
  small owner: a frame's constructor spells how it is entered
  (`FnFrame::entered_on` consumes the `async` word and records it — through
  `p.bump()`), a list frame spells the heads it accepts and its own
  refusals (`ModuleFrame::refuse_head`, `ExportFrame::step`), and the one
  kind → frame table is the frames' own (`Frame::entered`). The actor owes
  the facts — the one table `Parser::item_head` and the doors on its answer
  (`ItemHead::is_decl_head`) — never a method per frame
  (`Parser::classify_item` is retired). A reading several frames share is a
  door on the answer type, never re-spelled in a frame.
- **Not a violation:** a function of values (above); an associated
  function addressed to the type it answers for (`Doc::parse(src,
  names)`, `TreeIndex::build(&ast)`, `Locals::over(doc)`).
- **Forbidden:** a free function that drives an actor —
  `fn item_head(p: &Parser)`, `fn sync_item(p: &mut Parser)`,
  `fn item_dump(doc: &Doc, r, next: &mut u32)`; an entry function that
  unwinds an actor's inputs into positional parameters; a method whose
  first parameter is the real subject (`Types::place(ctx, ..)` is
  gone — `self` is the subject).
- **The tell:** a call whose first argument is the same actor on every
  line of a file (`item_head(p)`, `is_decl_head(p)`, `sync_item(p)`);
  an actor's state threaded through every function of a file (`next:
  &mut u32`); an actor's inputs as the parameter list of a free
  function.

## 6. Internal invariants are asserted: `debug_assert!` where they can break

This law's home ground is the core modules — the crates that carry the
language's own invariants: `rut-ast` (the lexer, the parser, the tree),
`rut-abi` (shapes, wire tables, the intrinsic catalog), `rut-compiler`
(keys, tables, the Linker's numbering, the wasm backend), `rut-runtime`
(heap, cells, futures, tables) — and any crate of that kind. There a
function's correctness rests on relations its types cannot carry: a
cursor stays inside its source, a span lies on char boundaries, a frame
stack keeps the owner below its child, a line table starts at 0 and never
repeats, every turn of a loop makes progress, a key is placed once. State
each one where it can break, as a `debug_assert!`/`debug_assert_eq!`/
`debug_assert_ne!` whose message is the invariant in words: it panics in
debug and test with the values that broke it, and costs nothing in
release. The lexer is the reference — 110 assertions over nine files,
each a sentence a reader can check against the code:

```rust
// at the door that relies on the relation (lexer/mod.rs:167-175)
debug_assert!(lo <= hi && hi <= self.len(), "span range {lo}..{hi} escapes source of {} bytes", self.len());
debug_assert!(self.src.is_char_boundary(lo) && self.src.is_char_boundary(hi),
    "span range {lo}..{hi} is not on char boundaries");
// the precondition a scan was called under (lexer/literal.rs:210)
debug_assert_eq!(lx.pos(), esc_lo, "escape scan starts at its backslash");
// arithmetic keeps its bound beside it (lexer/mod.rs:608)
debug_assert!(ctx.brace < u32::MAX, "brace depth fits u32");
ctx.brace += 1;
// a whole table against an independent derivation (lexer/source.rs:131-135)
debug_assert_eq!(line_starts, raw_line_starts(&text),
    "the line table matches the raw text's logical line breaks exactly");
```

- **Where.** (1) At the door, not the caller: a read of a position or a
  range re-states what it relies on where it happens — the lexer's cursor
  position is private and moved only by `skip`, and the cursor door still
  asserts `pos <= len` (`lexer/cursor.rs:16`), because the assert
  costs nothing and a later edit of `skip` is not checked by the type.
  (2) At a scan's entry and exit: the precondition it was called under
  ("scan_number requires a leading decimal digit",
  `lexer/lexeme.rs:199`) and the postcondition it promises ("an
  identifier scan always consumes bytes", `:187`). (3) At a state
  transition: before a push ("Root is pushed only onto an empty stack",
  `lexer/mod.rs:328`), before a pop ("terminate_top_literal runs
  on a literal top frame", `:377`), and the relation between two frames
  (`debug_assert_eq!(i + 1, self.frames.len(), "an interpolation sits
  directly above its enclosing format string")`,
  `lexer/interpolation.rs:76`). (4) Around arithmetic: plain
  `+`/`-` with the bound asserted first — never a `saturating_*` or a
  clamp standing where the assert belongs. (5) The progress of a loop:
  after each turn ("scan unit made no progress at byte {before_pos}",
  `lexer/mod.rs:707`). (6) The whole data at the end of a pass or
  at construction: `Source::new` audits the line table it receives —
  anchored at 0, strictly increasing, every start inside the text, on a
  char boundary, after a raw line-break byte, the CRLF rule — then
  compares it with an independent derivation (`lexer/source.rs:98-135`);
  the comment table grows under "comments are ordered and
  non-overlapping" (`lexer/lexeme.rs:158`); `run` ends with "EOF
  unwind drops every frame including Root" and "the cursor ends at source
  end" (`lexer/mod.rs:714-733`).
- **What makes it necessary.** In a core module, assert every relation a
  correct result rests on that the types do not already guarantee —
  once, in the function that relies on it, never in a caller and never
  twice along one path. Checking only `pos <= len` is never enough: the
  invariants that catch real bugs are semantic — ordering, anchoring,
  ownership, char boundaries, exact agreement with a derivation. Outside
  the core modules (CLI glue, the demo, test scaffolding) an assert is a
  judgment call: add one where a relation is easy to get wrong and
  silent when wrong.
- **The message is the invariant.** A sentence that is true when the code
  is right — "line starts are strictly increasing", "a token belongs to
  Root or an interpolation" — carrying the values that broke it ("span
  range {lo}..{hi} escapes source of {} bytes"). The panic names the law
  that fell, never "assertion failed", never a bare `unreachable!()`.
- **Not an assertion's job** (the lexer's split, `lexer/mod.rs:27`:
  "Internal invariants use `debug_assert!`; external size boundaries use
  a loud panic"): a boundary types cannot exclude — a source past the
  span `u32` range panics in release too (`offset_u32`,
  `lexer/source.rs:37`); a compile-time table-capacity check in a
  `const fn` stays `assert!` (`lexer/ops.rs:121`); a type-impossible
  arm is `unreachable!` ("interpolation is current"); invalid user input
  is a typed diagnostic. Nor does an assert restate what the line above
  already established by a check or a type.
- **Forbidden:** silencing, deleting or widening an assert to make a
  test pass — a firing assert is a found bug: fix the code that broke the
  invariant, or the invariant itself if it was wrong; a guard branch that
  keeps a broken state going where an assert belongs (Precision); an
  assert without its values; a table built without its audit; a loop
  without its progress check.
- **The tell:** `saturating_sub`/`clamp`/`unwrap_or` where a relation
  should be stated; a loop over a cursor with no no-progress assert; a
  panic message that names no values; a core module whose tables,
  accounts or frame stacks have no closing assert (the lexer's have).

## 7. An owner's state is private: cohesion and convergence

Law 3 says a module is an owner; law 5 says the caller addresses the
instance. This law says what the caller may touch: nothing but the
doors. A field is the owner's private state, and `pub(crate)` on a
field is not a visibility grade but a dispersion — every module that
reads the field re-derives for itself the relation the field rests on,
so the invariant loses its home and one rule spreads over many files.
Software engineering calls the opposite cohesion and convergence: the
state and the rules over it change together, in one place; a reader
asks, it never computes over the owner's fields.

The `Parser` was law 7's open ground — seven of its fifteen fields were
`pub(crate)`, and the reads outside its file priced each one:

```rust
pub(crate) prev_end: u32,      // 61 reads in 11 frame files; 60 of the 61 re-spell a clamp
span: Span::new(self.lo, p.prev_end.max(self.lo)),    // frame/if_.rs, frame/export.rs, frame/atom.rs …
let hi = p.prev_end.max(self.req.region_lo);          // recover.rs
pub(crate) fn span_from(&self, lo: u32) -> Span       // — while ONE door already states this very relation
pub(crate) ast: crate::Ast,     // 159 reaches in 23 files: every frame allocates into the store itself
let h = p.fence(pos, mark).alloc_plain(&mut p.ast);
pub(crate) depth: u32,          // the one comparison door (`depth_total`) bypassed by hand
let total = p.depth + pushed + 1;                     // the prefix sweep in frame/expr.rs
pub(crate) toks / comments / depth_reported,          // zero reads outside the file — exposed for nobody
```

Landed: every field private, every read a door — `p.alloc(node)` for
159 reaches of the store, `p.span_from(lo)` for 60 re-spelled clamps,
`p.pos()` for 15 hand reads, `over_depth_for` for the budget questions;
three fields with no reader went private outright
(`crates/rut-ast/src/parser/mod.rs`, pinned by
`crates/rut-ast/tests/parser_private_state.rs`). The depth budget is
the stricter shape: a capsule in its own leaf file
(`crates/rut-ast/src/parser/depth_budget.rs`, `DepthBudget`) whose
account even the Parser's file cannot read — a private field of a
parent module is still readable by its descendants
(`parser::frame::*` reads the private `p.names`), a leaf module's
private field is not; the budget moves only through `admit` and
`release`, and no arithmetic over it exists elsewhere.

- **The rule:** a field is private; a reader asks a door that carries
  the relation — `p.span_from(lo)`, `p.alloc(node)`, `p.pos()` —
  never takes the field to compute it. A door can always exist on the
  owner (law 3), so "the frames need it" is never a reason for an open
  field: it is a missing door.
- **Not a violation:** a plain record — a node struct, an index row, a
  `Done`/`Step` payload — many construction sites, no invariant
  (AGENTS.md's capsule law); an actor's constructor taking its inputs;
  a crate's public data face (`PackageDiag`, `HostDemandRow`) that the
  embedder reads.
- **Forbidden:** a `pub(crate)` field another module reads to
  re-derive a relation (a clamp, an arithmetic bound, a comparison, a
  slice); a field left open "for the sibling frames" because the door
  was never written; a field `pub(crate)` with no reader outside its
  module; a struct whose field list is mostly `pub(crate)` — the open
  bag law 3 forbids for modules, at field scale.
- **The tell:** the same expression over a field in many files
  (`p.prev_end.max(lo)` ×60); `&mut p.ast` on every allocation line;
  `grep -c 'pub(crate)'` on a struct close to its field count.
- **The compiler instance:** AGENTS.md's stage-capsule law ("a stage is
  its own TYPE with private fields"; `FnCompiler`'s five fields, the
  four capsules sealed in their leaf files) and the capsule law
  (`Doc`/`Document` carry private fields) — the parser reaches the
  same shape by this law, door by door, under its own plan.

## Applying the laws

- **Writing a function:** list its named values top to bottom; if one of
  them needs a `let mut` and a loop, that step is a block or a function.
  The outer scope holds results, never scratch.
- **Writing a constructor:** every field of the struct literal is
  something this constructor computed. If a field would be
  `OnceCell::new()`/`Vec::new()`/`None` "to be filled later", the value
  is not this constructor's to answer — hand the caller the function
  that builds it, and let the caller store it.
- **Cutting a module:** name it for the type it owns. If there is no
  type, there is no module: the functions are doors on the type their
  first parameter names, or the consumer's record they fill.
- **Adding a field, a table or a door:** grep for the fact first. If a
  home exists, the new one is a read of it or a deletion — never a
  second spelling. If none exists, the new one IS the home: give it the
  name every caller will use, and make the variants a macro or an
  exhaustive `match` forces.
- **Writing or calling a function with a struct parameter:** ask what
  it drives. An actor's state — the parameter is `self`: write the door
  on the actor and call it there. Several inputs before the first step
  are the actor's fields: `Owner::new(inputs)`, then the verb. A value
  — a function of it stays free.
- **Writing a function over indices, tables or state in a core module:**
  list the relations its result rests on — inside the source, ordered,
  anchored, owner below child, the account balances, the loop advances —
  and assert each at the door that relies on it, in a sentence with its
  values; audit the whole data when a pass ends.
- **Adding or reading a field of an owner:** keep it private and write
  the door that carries the relation the reader needs; when a reader
  wants the field to compute something, that computation is the door's
  body. A field with no reader outside the module is private, full
  stop.
- **Reviewing, in order:** (1) any `let mut` accumulator at function
  scope — is its construction the function's single value, or a step
  that should be scoped? (2) any `OnceCell`/`OnceLock`/`Default` in a
  constructor — who fills it, and why not the constructor or the
  consumer's record? (3) any module without a type — which owner do its
  functions belong to? (4) any two things that agree today, any "keep
  in sync" comment — which one is the home, and what derives from it?
  (5) any call whose first argument is an actor, any actor's state
  threaded through call after call, any free entry function with an
  actor's inputs as its parameters — the door is the actor's; a
  function over a value is not a finding. (6) in a core module, any
  relation a correct result rests on that no line states — bounds, char
  boundaries, ordering, ownership, arithmetic limits, loop progress —
  where is it asserted, in words, with its values? any `saturating_*` or
  clamp standing where the assert belongs? (7) any `pub(crate)` field of
  an owner — which relation do its readers re-spell, which door carries
  it, is there a reader at all?
  Name the shape and the shape the law asks for.

## The landed shape and the open ground

The frontend's former law-2/3/5 violations are landed. `Doc` is
`{ src, toks, ast }` — the artifact holds exactly its construction, no
lazy cell — and `Ast` holds no index and no locals pass: the derived
passes belong to the consumer that asks, and the LSP's per-file record
owns the index (`TreeIndex::build`), the locals (`Locals::over`) and
the name inventory (`DeclMap::name_positions`).
`crates/rut-ast/src/names.rs` and `src/bindings.rs` are gone. The
parser's and the printer walk's verbs are their owner's methods (law
5: `Parser::new(src, toks, lines, comments, names, diags).parse()`;
the printer's walk is its own object too —
`AstPrinter::tree(doc)` builds the printer and `tree_of(&mut self, ..)`
drives it), and every other free function
in the crate is a function over a value. One lexer pair stays by
decision: `scan_literal_header(lx, ..)` and `scan_escape(lx, ..)`
(`lexer/literal.rs`) drive `Lexer` as free functions, but the
lexer was reworked under its own plan and is not re-cut for this law —
do not add a third, and convert the pair if that file is edited again.

The core modules are uneven under law 6. `rut-abi`'s internal shape
limits are release `panic!`s (`crates/rut-abi/src/wire/shape.rs:362-489`)
and `rut-runtime` has a message-less `unreachable!()`
(`crates/rut-runtime/src/rt/cells.rs:897`); the lexer's density — 110
assertions — is the bar for all four. The frontend now closes its
passes with the law's whole-data audits: the stream audit at
`Parser::new` — the stream is never empty, every token's span inside
the source on char boundaries, the tokens ordered and non-overlapping,
the stream ending in `Eof` at `[len, len]` — with `Lexer::audit_tokens`
stating the same stream facts at the producing boundary, and the
whole-tree audit at the end of `Parser::parse` — every node's span
ordered and inside the source on char boundaries, the module root
covering the whole source, child inside parent, and every `ErrorNode`
carrying a row while the panel is open — once the panel's 32-row cap
has overflowed, a landed fence marks where rows were dropped. THE
ENVELOPE LAW made the tree whole: a node's span is the envelope of
its own tokens and its slots — a slot whose region the cursor never
reached is empty and spans nothing at the cursor — so `Parser::fence`
states its two cases (`start < pos` the consumed region, `start ==
pos` the empty slot) and no clamp fabricates a span over the gap. THE
FAULT-ROW LAW made every fence a row carrier — a fence carries its
fault's row, and only an overflowed panel may refuse it:
`Parser::report_depth` emits the depth verdict once and answers its
panel index, and every fence of the verdict is built at that mark,
while a recovery fence's rows begin at the earliest retained row
inside its offender span when the panel's dedup put it before the
mark (`Parser::rows_since_fault`) — the whole-tree audit states the
result: every `ErrorNode` carries its row while the panel is open —
once the panel's 32-row cap has overflowed, a landed fence marks
where rows were dropped. The same `grep -rc debug_assert` count now
reads 57 in `parser/`, 15 in `ast/`, and 9 in `document.rs` beside
the lexer's 110 — 191 in all. The abi/compiler/runtime debt awaits
its own plan.
Until it lands, new code in any core module asserts from the start.

Law 7's first ground, the `Parser`, is landed — every field private,
every read a door (`tests/parser_private_state.rs`). Until another
owner is surveyed under its own plan, new code adds no `pub(crate)`
field to any owner.
