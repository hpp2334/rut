# rut-highlightjs

[highlight.js](https://highlight.js.org) language definition for the
[rut](https://rut.hpp2334.com) language: keywords (the reserved set),
primitive types, suffixed number literals (`10uint8`, `1.5float32`,
`0xFFuint64`), plain strings with escapes, raw strings `r"…"`, format strings
`f"…{reference}…"` with the `{hole}` highlighted, `//` and
`/* … */` comments, and import-line / member access. Zero dependencies, no
build step, no devDependencies.

## Use it

ESM / bundler:

```js
import hljs from 'highlight.js';
import rut from 'rut-highlightjs';

hljs.registerLanguage('rut', rut);
```

Plain `<script>` tag — use the committed `register.js` (the grammar
spliced into a small harness, so no bundler is needed):

```html
<script src="…/highlight.min.js"></script>
<script src="…/register.js"></script>
```

`register.js` registers the grammar and highlights every
`pre code.language-rut` block. If no global `hljs` is on the page it
does not fail silently: it exposes `window.rutHljsGrammar` and warns on
the console, naming the fix (`hljs.registerLanguage('rut',
window.rutHljsGrammar)` — with highlight.js loaded before this script).

Both entries derive from ONE definition — `src/grammar.js` (pure ESM,
pure data: no imports, no hljs helpers). `register.js` is generated
from it and committed (dist-style, like the vscode extension commits
its packaged artifact):

```sh
cd integrations/rut-highlightjs
node scripts/build.mjs     # regen register.js — commit the result
```

## In the rut book

`docs/book.toml` wires the book to the grammar through
`docs/theme/rut-highlight.js` — a byte-copy of the generated
`register.js` (mdbook 0.5 does not copy cross-tree `additional-js` into
the build, so a committed shim inside `docs/` is the least machinery
that survives deployment). Token colors live in
`docs/theme/rut-book.css`, scoped to read well in both the ayu
(default) and light themes, with a `.rut-run` hook struct reserved for
the upcoming in-book run controls. After editing the grammar:

```sh
cd integrations/rut-highlightjs
node scripts/build.mjs
cp register.js ../../docs/theme/rut-highlight.js
```

mdbook only highlights in the browser; the static built HTML ships
without spans. To bake static `hljs-*` spans into `docs/book/` after a
build (no-JS readers, view-source, SEO) run the zero-dependency bake —
it post-processes every `language-rut` block with the SAME grammar:

```sh
mdbook build docs
node integrations/rut-highlightjs/scripts/bake-book.mjs
```

Idempotent: already-baked blocks are skipped.

## Derivation: the compiler tables are the truth

The grammar is transcribed from the compiler's own tables, and where
prose and code disagree the code wins:

- **keywords** — `RESERVED_KW` in `crates/rut-ast/src/parser/mod.rs` (25
  words: `let const if else while for of return when enum struct
  interface requires import export function public static async await
  __builtin_typeof host true false nil`) — this grammar's keyword list
  is that exact set, nothing else. `host` is reserved (listed above), not
  a contextual ordinary identifier. The parser's contextual words
  (`offer`, `primitive`, `self`, `Self`, `as`, `type`) are not in
  `RESERVED_KW` and are NOT listed. The keyword table in
  `docs/src/reference/lexical-structure.md` matches `RESERVED_KW`
  exactly — no conflict there.
- **primitive types** — `is_primitive_ty` / `PRIMITIVE_TYS` in the same
  file (`boolean`, `string`, `bytes`, `nil`, `float32`, `float64`,
  `int8`–`int64`, `uint8`–`uint64`, `map`; `nil` colors as a literal).
  `opaque` is added on top: a real contextual primitive type (the
  erasure box, declared `primitive opaque`) even though the table
  doesn't list it.
- **literal syntax** — `crates/rut-ast/src/lexer/lexer/mod.rs` /
  `literal.rs`: `r"…"`, `f"…"` (`{{`/`}}` literal braces; interpolations
  hold one reference, so string literals inside a hole are refused),
  escapes `\t \n \r \b \f \\ \" \uXXXXXX` (fixed six hex digits; any
  other escape — `\'` and `\0` included — is an `unknown escape`), `_`
  digit separators, `0x`/`0b`/`0o` radices (either case),
  `uint8`–`uint64`/`int8`–`int64`/`float32`/`float64` suffixes.
- **raw strings** — docs agree with the lexer: raw strings process no
  escapes. A level-0 `r"…"` closes at the first `"`; a level-`n`
  `r#"…"#` closes at the first `"` followed by n or more `#`s (exactly
  n consumed; a surplus `#` from a longer closing run stays outside as a
  stray root character, reported as `unexpected character`). The
  grammar highlights the same rule: `end: /"/` for level 0 and
  `r(#+)"[\s\S]*?"\1` for the hash levels.

Cross-check notes worth keeping in mind when editing:

- There is no `loop` keyword — no `loop` anywhere in the parser.
- `in` is not a keyword — an ordinary identifier, like every word the
  grammar does not claim (there is no reserved-word hard-ban; see
  `docs/src/reference/lexical-structure.md`).
- `break`/`continue` are statement keywords in the parser but NOT in
  `RESERVED_KW` (they don't bare-complete) — this grammar's keyword list
  is `RESERVED_KW` alone, so it does not highlight them.
- `default` is not a keyword anywhere — not in `RESERVED_KW`, not in
  the parser, not in the TextMate grammar, not here; a name spelled
  `default` is an ordinary identifier.
