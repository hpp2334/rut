/*! rut-highlightjs v0.1.0 — register.js
 * GENERATED from src/grammar.js by scripts/build.mjs — do not edit by hand.
 * Regen: cd integrations/rut-highlightjs && node scripts/build.mjs
 *
 * Plain <script> entry for the rut grammar: registers it on a global
 * `hljs` (highlight.js) and highlights every `pre code.language-rut`
 * block. Without a global `hljs` it fails LOUDLY: exposes
 * `window.rutHljsGrammar` and warns on the console.
 */
(function (global) {
'use strict';

/**
 * highlight.js language definition for rut — pure data, zero dependencies.
 *
 * Derived from the compiler's own tables (the code is the truth):
 *   - keywords:  `crates/rut-ast/src/parser/mod.rs` `RESERVED_KW` — the
 *     one canonical reserved set (`let const if else while for of
 *     return when enum struct interface requires import export
 *     function public static async await __builtin_typeof host true
 *     false nil`); `offer`, `primitive`, `self`, `as`, `type` and
 *     `break`/`continue` are contextual words the parser matches by
 *     token text and are NOT reserved.
 *   - primitive types: `is_primitive_ty` / `PRIMITIVE_TYS` in the same
 *     file (`nil` is in the table but colors as a literal); `opaque` is
 *     added on top — a real contextual primitive type (the erasure box,
 *     declared `primitive opaque`) that the table doesn't list.
 *   - literals: `crates/rut-ast/src/lexer/lexer/mod.rs` / `literal.rs` —
 *     `"…"` with `\t \n \r \b \f \\ \" \uXXXXXX` escapes (fixed six hex
 *     digits; any other escape — `\'` and `\0` included — is an
 *     unknown-escape diagnostic), `r"…"` raw (no escapes; the first `"`
 *     closes level 0), `r#"…"#` hash levels are multi-line (level n
 *     closes at `"` followed by n or more `#`s, consuming exactly n; a
 *     surplus `#` stays outside as a stray character), `f"…"` format
 *     strings with `{reference}` interpolations (`{{`/`}}` are literal
 *     braces, string literals inside a hole are refused), `inf` (the
 *     float-infinity literal, folded from the ident), numbers with `_`
 *     separators, `0x`/`0b`/`0o` radices and `uint8..uint64`/`int8..int64`/
 *     `float32`/`float64` suffixes.
 * If a word is absent from those tables it does not belong here — see
 * README.md for the full derivation notes and cross-check results.
 *
 * The default export is the definition function highlight.js expects:
 *
 *   import rut from 'rut-highlightjs';
 *   hljs.registerLanguage('rut', rut);
 *
 * scripts/build.mjs splices this single `export default` function into
 * the plain-JS `register.js` script-tag entry — keep this file
 * import-free and single-export so that splice stays trivial.
 */

const KEYWORDS = {
  // `$` is an ordinary identifier character in rut (`on_click$`,
  // `$temp`) — the keyword pattern accepts it, like the lexer does.
  $pattern: /[A-Za-z_$][A-Za-z0-9_$]*/,

  keyword:
    // RESERVED_KW — the grammar's one canonical reserved set
    'let const if else while for of return when ' +
    'enum struct interface requires import export function public ' +
    'static async await __builtin_typeof host true false nil',

  // PRIMITIVE_TYS + `opaque`; `literal` follows so `nil` colors as a literal
  type: 'boolean string bytes nil float32 float64 int8 int16 int32 int64 uint8 uint16 uint32 uint64 map opaque',

  literal: 'true false nil',
};

// `scope` is what highlight.js ≥10.3/11 reads; `className` is the same
// name for highlight.js ≤10.2 — notably mdbook's bundled 10.1.1, which
// ignores `scope` entirely. Setting both keeps one grammar correct on
// every engine; unknown keys are ignored.
function mode(scope, spec) {
  return { scope, className: scope, ...spec };
}

// `\u01F600` plus the single-char escapes the lexer accepts
// (`\t \n \r \b \f \\ \"`; `\u` takes exactly six hex digits)
const ESCAPE = mode('', { begin: /\\(?:[tnrbf\\"]|u[0-9a-fA-F]{6})/ });

// Member access: `.name(` is a call, any other `.name` a field. The dot
// rides along in the span (compact-grammar convention).
const MEMBER_CALL = mode('title', { begin: /\.[A-Za-z_$][A-Za-z0-9_$]*(?=\s*\()/ });
const MEMBER_FIELD = mode('property', { begin: /\.[A-Za-z_$][A-Za-z0-9_$]*/ });

// Import lines — `import { Logger } from "ink";` — mirror the
// classifier's law (`crates/rut-lsp/src/doc/names.rs`, ItemKind::Import):
// the imported names read as the leaf members (capitalized = a type,
// lowercase = a function), the spec string as its own literal. Scope
// mapping, on the grammar's single-segment convention (title/property
// above): capitalized → `type`, imported lowercase → `title` (the
// callable slot, like MEMBER_CALL), lowercase segments → `meta` — the
// palette's qualifier slot. The natural hljs scope for a module would
// be `namespace`, but the book's two stylesheets (mdbook's bundled
// highlight.css and theme/rut-book.css) only carry single-segment
// scopes and neither knows `.hljs-namespace`; `meta` is styled by both.
//
// No container mode: one beginning at `import`/`export` would swallow
// the keyword into its begin match (plain in the baked book — the book
// baker emits begin text verbatim). Instead each ident carries a
// lookbehind keying it to its import-line slot, so the keyword itself
// stays with the keyword machinery and every ident is one whole span.
// `self` is excluded — a keyword word keeps its keyword color,
// matching the classifier's `owned_by_tokens` carve-out. Text outside
// import lines is untouched: the lookbehind needs a `\bimport\s` (or
// `export\s`, the re-export's spelling) with no `;` before the ident
// (`;` closes every import item), braces split names from the
// specifier, and comments/strings consume their own text first.

// imported names — between the `{` of a named list and its `}`
const USE_SEGMENT = mode('meta', {
  begin: /(?<=\b(?:import|export)\s[^;{}]*?)(?<![A-Za-z0-9_$])(?!self\b)[a-z_$][A-Za-z0-9_$]*/,
});
const USE_SEGMENT_TYPE = mode('type', {
  begin: /(?<=\b(?:import|export)\s[^;{}]*?)(?<![A-Za-z0-9_$])(?!Self\b)[A-Z][A-Za-z0-9_$]*/,
});

// imported names — between the `{` of an import list and its `}`
const USE_IMPORT_TYPE = mode('type', {
  begin: /(?<=\b(?:import|export)\s[^;]*\{[^}]*?)(?<![A-Za-z0-9_$])(?!Self\b)[A-Z][A-Za-z0-9_$]*/,
});
const USE_IMPORT_FUNCTION = mode('title', {
  begin: /(?<=\b(?:import|export)\s[^;]*\{[^}]*?)(?<![A-Za-z0-9_$])(?!self\b)[a-z_$][A-Za-z0-9_$]*/,
});

// Suffix included in the match, so `10uint8`, `1.5float32`, `0xFFuint64`
// color as one number the way the lexer tokenizes them; a suffix is
// swallowed only when followed by a non-suffix-boundary byte (`10uint32`
// is whole, `10u32` colors just `10`). `inf` joins the family: the parser
// folds the ident to the float-infinity literal in expression position
// (expr.rs, the `true`/`false` precedent; tmLanguage has `\binf\b` as
// constant.numeric).
const NUMBER = mode('number', {
  begin: /(?<![A-Za-z0-9_$])(?:inf(?![A-Za-z0-9_$])|(?:0[xX][0-9a-fA-F_]+|0[bB][01_]+|0[oO][0-7_]+|\d[\d_]*(?:\.[\d_]+)?(?:[eE][+-]?\d+)?)(?:(?:u?int(?:8|16|32|64)|float(?:32|64))(?![A-Za-z0-9_$])|))/,
});

// `f"…{reference}…"` — the hole is highlighted as `subst`; it recurses
// for nested braces and carries the keywords so reference paths color.
// The body tiles are shared with the hash-leveled levels below.
const FSTRING_TILES = [
  // `{{`/`}}` are literal braces; the same escape set as plain
  // strings — including `\uXXXXXX`, which carries no brace
  mode('', { begin: /\{\{|\}\}|\\(?:[tnrbf\\"]|u[0-9a-fA-F]{6})/ }),
  mode('subst', {
    begin: /\{/,
    end: /\}/,
    keywords: KEYWORDS,
    contains: ['self', NUMBER, MEMBER_CALL, MEMBER_FIELD],
  }),
];

const FSTRING = mode('string', {
  begin: /f"/,
  end: /"/,
  illegal: /\n/, // rut strings are single-line
  contains: FSTRING_TILES,
});

// `f#"…"#` / `f##"…"##` — the multi-line levels: newlines are content,
// the body closes at the first `"` followed by the opening `#` run
// (n or more `#`s; exactly n consumed, surplus stays outside).
// begin/end are compiled as SEPARATE regexes here, so tmLanguage's
// `f(#+)"` … `"\1` backreference pairing is unavailable — the two live
// levels enumerate (the fixed prefixes keep the begins unambiguous).
// `multiline` marks the level for the book baker (plain string scopes
// bake single-line; hljs itself ignores the extra key).
const FSTRING_HASH1 = mode('string', {
  begin: /f#"/,
  end: /"#/,
  contains: FSTRING_TILES,
  multiline: true,
});
const FSTRING_HASH2 = mode('string', {
  begin: /f##"/,
  end: /"##/,
  contains: FSTRING_TILES,
  multiline: true,
});

// `r"…"` — raw strings process no escapes; level 0 closes at the first `"`
const RAW_STRING = mode('string', {
  begin: /r"/,
  end: /"/,
  illegal: /\n/,
});

// `r#"…"#` — hash-leveled raw: multi-line, no escapes, closes at the
// first `"` followed by n or more `#`s (exactly n consumed; shorter
// `#`-run quotes are content and the surplus `#`s of a longer closer
// stay outside as stray source). ONE regex — group + backref inside the
// same pattern — is exact for every level.
const RAW_STRING_HASH = mode('string', {
  begin: /r(#+)"[\s\S]*?"\1/,
});

const STRING = mode('string', {
  begin: /"/,
  end: /"/,
  illegal: /\n/,
  contains: [ESCAPE],
});

/** highlight.js language definition (pure data — no hljs helpers). */
function rutLanguage() {
  return {
    name: 'rut',
    case_insensitive: false,
    keywords: KEYWORDS,
    contains: [
      // `//` line (and `///` doc) comments; `/* … */` — rut block
      // comments do NOT nest
      mode('comment', { begin: /\/\//, end: /(?=\n)/ }),
      mode('comment', { begin: /\/\*/, end: /\*\// }),
      FSTRING_HASH2,
      FSTRING_HASH1,
      FSTRING,
      RAW_STRING_HASH,
      RAW_STRING,
      STRING,
      NUMBER,
      MEMBER_CALL,
      MEMBER_FIELD,
      USE_SEGMENT,
      USE_SEGMENT_TYPE,
      USE_IMPORT_TYPE,
      USE_IMPORT_FUNCTION,
    ],
  };
}


function boot(hljs) {
  hljs.registerLanguage('rut', rutLanguage);
  // hljs 10.1+ has highlightElement; hljs <= 10.0 and mdbook's bundle
  // call it highlightBlock.
  var highlight = hljs.highlightElement || hljs.highlightBlock;
  var blocks = document.querySelectorAll('pre code.language-rut');
  Array.prototype.forEach.call(blocks, function (el) {
    // mdbook's book.js adds the `hljs` struct to EVERY code block — even
    // ones it could not highlight — so neither `:not(.hljs)` nor the
    // struct alone can mean "already done". Skip only blocks our own pass
    // already handled, or that verifiably carry rut spans.
    if (el.getAttribute('data-rut-hljs')) return;
    if (el.querySelector('.hljs-keyword, .hljs-literal, .hljs-type, .hljs-string, .hljs-comment, .hljs-number, .hljs-subst')) return;
    highlight.call(hljs, el);
    el.setAttribute('data-rut-hljs', '1');
  });
}

function start() {
  if (!global.hljs) {
    // No silent no-op: keep the grammar available and say what is missing.
    global.rutHljsGrammar = rutLanguage;
    console.warn(
      "[rut-highlightjs] no global 'hljs' found — loaded the rut grammar " +
      'as window.rutHljsGrammar instead of registering it. Load highlight.js ' +
      'BEFORE this script, or register manually: ' +
      "hljs.registerLanguage('rut', window.rutHljsGrammar)."
    );
    return;
  }
  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', function () { boot(global.hljs); });
  } else {
    boot(global.hljs);
  }
}

start();
})(typeof window !== 'undefined' ? window : this);
