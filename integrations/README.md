# rut editor support

The language core ships as TWO crates: `crates/rut-lsp` holds the
queries (semantic tokens, diagnostics, hover, completion, definition,
references, inlay hints, signature help, the check lane) plus the
actor event loop that owns them, and `crates/rut-lsp-wasm` is the thin
wasm-bindgen face — one exported `RutLsp` struct whose every method
delegates onto the core's `Lsp` handle. The VS Code extension runs it
in-process — no server process, no per-platform binaries; the
playground bundles the same module. The extension's dep lane is the
crate's too: it injects a read-only filesystem capability (the
`HostEnv` the crate's walk reads through) and reloads the deps
through the crate-shipped engine — the editor NEVER fetches and
NEVER writes; url deps mount
from the global dep store (`$RUT_HOME`, `rut install`'s address), and
a cold store is one hint naming `rut install` (the rust-analyzer
contract). See
[`vscode-extension/README.md`](vscode-extension/README.md).

There is no first-party stdio server today: an earlier native face
(`rut-lsp-server`, the `rut-lsp` binary over tower-lsp-server) was
dropped — its code lives in git history if a stdio wrapper is ever
wanted again. The queries stay embeddable without a browser: the core
links natively too (`cargo test -p rut-lsp` runs its whole suite
natively — the wasm face itself carries no tests), the extension's
through-wasm e2e drives the shipped wasm artifact, and any future face
is a thin shell delegating onto the core's `Lsp` handle.

What the editor face provides (the LSP slice landed early; the
`lsp-features` batch added the navigation + inference layer):

- **semantic tokens** — grammar highlighting: keywords, literals,
  primitives, and identifier structs (functions, methods, types, params,
  fields, enum members), including inside `f"…"` holes
- **diagnostics** — lexer + parser errors as you type (`.d.rut` files
  parse in declaration mode); when the document's package graph
  assembles (the barrel `src/index.rut` under a folder-level package, or an opened
  dep file), the compiler's checker joins the lane and type errors —
  assignment mismatches, missing record fields — publish at their
  sites, mapped per file through the graph's stamps (parse-only for
  stray files: never worse)
- **document symbols** — the outline: functions, enums, structs,
  interfaces, and their body methods
- **hover** — types on identifiers (written annotation or inferred),
  fields, methods, enum members, and primitives, at decl and use sites
- **completions** — tiered by context, each honest about what the
  compiler would bind:
  - after `recv.` — the receiver type's fields and methods (through
    receiver inference: field reads, chained calls, constructor
    bindings, loop variables)
  - at a bare position — the function-local bindings (shadow- and
    scope-correct, LSP variable/parameter kinds) ahead of the keyword
    table, then the document's own decls, the ambient `prelude
    builtin` rows, and the names the document already imports; every
    other foreign name rides the auto-import tier below, never the
    plain list
  - at an annotation boundary (`let x: ⏐`, `id: u⏐`, `-> T⏐`) — the
    type tier: the primitive table plus the document's types and the
    imported foreign types; no keywords, functions, or locals
  - inside `from "…"` — the specifier tier: the package's own files
    and directories (`@/`, `./`, `../`), the manifest's direct deps
    and `builtin` behind a bare prefix
  - after `import { ⏐` — the target's exported names (re-exports and
    namespaces included, trigger key `{`)
  - after `modname::` in a package's own file — the module's members
    by visibility tier; after `Type::` — enum members, a type's
    statics, a type's associated functions
  - auto-import — foreign exported names from the document's DIRECT
    deps (the core prelude included) matching the bare prefix, each
    carrying the `import { Name } from "spec";` insert (`additionalTextEdits`) and
    sorted after the locals (`sortText`); a transitive-only dep never
    offers (the compiler refuses an import of a mounted-but-undeclared
    package), already-imported names are never re-offered, and one
    name reachable two ways offers exactly one item
- **go-to-definition / go-to-type-definition** — locals, params, fields,
  functions, types, and imported names through the import graph, into dep
  sources included: an imported name resolves through re-export chains
  to its declaring file, and a specifier string is clickable — it opens
  the target file (a dep with both a `.d.rut` surface and a source
  body answers from the body; url deps answer in the
  global dep store's real files — the crate's read-only walk mounts
  them from `$RUT_HOME`, the address `rut install` publishes to).
  Ambiguity = a candidate list, never a wrong silent jump
- **references** — a declaration's uses, shadow-aware within the file,
  cross-file through the import graph; member and local targets stay
  in-file (locals can't escape, imports carry type/function names)
- **inlay hints** — inferred types on unannotated bindings and param
  names at exact-arity call sites (a mismatch shows nothing, never a
  wrong hint)
- **signature help** — the callee's verbatim signature with the active
  parameter highlighted, triggered at `(` and `,`

## VS Code

See [`vscode-extension/`](vscode-extension/) — TextMate grammar + the
bundled wasm module + semantic token scope mappings.

## highlight.js (browsers & the book)

See [`rut-highlightjs/`](rut-highlightjs/) — a zero-dependency
highlight.js language definition. One grammar file (`src/grammar.js`)
drives code coloring on any highlight.js-based site and in the book
(wired through `docs/book.toml`, with a static-span bake for the built
HTML). Same derivation law as everywhere else: the lexer/parser tables
are the truth.

## Notes

- TextMate grammar for basic coloring (comments, strings, numbers,
  keywords) lives in `vscode-extension/syntaxes/rut.tmLanguage.json` —
  editors that load TextMate grammars can reuse it directly.
- `rut-highlightjs/register.js` is generated from the package's
  `src/grammar.js` (`node scripts/build.mjs`) and committed dist-style;
  the book consumes a byte-copy shim at `docs/theme/rut-highlight.js`.
- Checker-level diagnostics ride the editor's check lane for packaged
  documents (the compiler's checker behind
  `crates/rut-lsp/src/feature/check.rs`); hover/completion stay
  index-level by design. Formatting is the remaining
  tooling-milestone item.
