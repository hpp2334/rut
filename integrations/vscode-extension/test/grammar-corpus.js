// Standalone TextMate grammar gate — the extension-side corpus lock.
// Drives syntaxes/rut.tmLanguage.json through vscode-textmate +
// vscode-oniguruma (the same engine VS Code uses) directly over the repo
// corpus: pkgs/ + crates/rut-driver/builtin/ + examples/ +
// demo/src/examples/ + benches/workloads/.
//
// Phase-2 scope decision: this gate asserts the GRAMMAR ONLY — it does
// not load rut-lsp.wasm (that binary is rebuilt by the parallel task and
// the through-wasm e2e gate is phase 3; see docs/lsp-survey-extension.md
// §7). No VS Code host needed: plain node, runs in milliseconds.
//
// Asserts the M1-M8 alignment invariants from docs/lsp-survey-extension.md
// against RFC ground truth (crates/rut-ast/src/parser `RESERVED_KW` /
// `is_primitive_ty`, RFCs 0009 v1.1, 0042, 0043, 0044).

const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');
const tg = require('vscode-textmate');
const oniguruma = require('vscode-oniguruma');

const EXT = path.join(__dirname, '..');
const REPO = path.join(EXT, '..', '..');
const GRAMMAR_PATH = path.join(EXT, 'syntaxes', 'rut.tmLanguage.json');

// corpus roots, mirroring crates/rut-lsp/tests/corpus.rs
const CORPUS_ROOTS = [
    'pkgs',
    path.join('crates', 'rut-driver', 'builtin'),
    'examples',
    path.join('demo', 'src', 'examples'),
    path.join('benches', 'workloads'),
];
const MIN_CORPUS_FILES = 50; // 53 today — guards against a silently empty walk

function* rutFiles(dir) {
    for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
        const p = path.join(dir, entry.name);
        if (entry.isDirectory()) yield* rutFiles(p);
        else if (entry.name.endsWith('.rut')) yield p;
    }
}

async function makeGrammar(grammarPath) {
    const wasmBin = fs.readFileSync(
        path.join(path.dirname(require.resolve('vscode-oniguruma')), 'onig.wasm'),
    );
    await oniguruma.loadWASM(
        wasmBin.buffer.slice(wasmBin.byteOffset, wasmBin.byteOffset + wasmBin.byteLength),
    );
    const registry = new tg.Registry({
        onigLib: Promise.resolve({
            createOnigScanner: (sources) => new oniguruma.OnigScanner(sources),
            createOnigString: (s) => new oniguruma.OnigString(s),
        }),
        loadGrammar: async (scopeName) => {
            if (scopeName === 'source.rut') {
                return tg.parseRawGrammar(fs.readFileSync(grammarPath, 'utf8'), grammarPath);
            }
            return null;
        },
    });
    const grammar = await registry.loadGrammar('source.rut');
    assert.ok(grammar, 'source.rut grammar failed to load');
    return grammar;
}

// tokenize a whole document, flattening to {file, line, start, text, scopes}
function tokenizeDoc(grammar, file, source) {
    const out = [];
    let ruleStack = tg.INITIAL;
    const lines = source.split(/\r?\n/);
    for (let i = 0; i < lines.length; i++) {
        const { tokens, ruleStack: next } = grammar.tokenizeLine(lines[i], ruleStack);
        ruleStack = next;
        for (const t of tokens) {
            out.push({
                file,
                line: i + 1,
                start: t.startIndex,
                text: lines[i].slice(t.startIndex, t.endIndex),
                scopes: t.scopes,
            });
        }
    }
    return out;
}

const hasScope = (tok, prefix) =>
    tok.scopes.some((s) => s === prefix || s.startsWith(`${prefix}.`));
const inComment = (tok) => hasScope(tok, 'comment');
const inString = (tok) => hasScope(tok, 'string');
const isCode = (tok) => !inComment(tok) && !inString(tok);

// M3: the full primitive spellings are the type vocabulary; the retired
// short names stay ordinary identifiers and must never get a type scope.
const FULL_PRIMITIVES = [
    'boolean',
    'string',
    'bytes',
    'int8',
    'int16',
    'int32',
    'int64',
    'uint8',
    'uint16',
    'uint32',
    'uint64',
    'float32',
    'float64',
];
const OLD_SHORT_TYPES = new Set([
    'str',
    'bool',
    'i8',
    'i16',
    'i32',
    'i64',
    'u8',
    'u16',
    'u32',
    'u64',
    'f32',
    'f64',
]);

// ---- checks -------------------------------------------------------------
// Each check walks tokens and pushes human-readable violations.

function checkDeadWords(tok, bad) {
    // M1/M2: `dataclass` and `class` (ordinary identifiers — never
    // keywords) and `where` (removed, RFC 0043) must NEVER carry a
    // keyword scope. `implement` is a HEAD-CONTEXTUAL keyword (the
    // declared-conformance clause) — it colors only there, never as a
    // binding name; the corpus never spells it as a name, so any
    // keyword-scoped `implement` in the corpus is a head clause (legal).
    if (
        (tok.text === 'dataclass' || tok.text === 'class' || tok.text === 'where') &&
        hasScope(tok, 'keyword')
    ) {
        bad.push(
            `${tok.file}:${tok.line} dead word '${tok.text}' is keyword-scoped (scopes: ${tok.scopes.join(' ')})`,
        );
    }
    // M3: old short type names must never be primitive/builtin-scoped.
    if (OLD_SHORT_TYPES.has(tok.text) && hasScope(tok, 'storage.type')) {
        bad.push(`${tok.file}:${tok.line} '${tok.text}' is storage.type-scoped — not a rut type`);
    }
}

function checkCodeWord(tok, bad, word, wantScope, label) {
    if (tok.text !== word || !isCode(tok)) return;
    if (!hasScope(tok, wantScope)) {
        bad.push(
            `${tok.file}:${tok.line} '${word}' (${label}) not scoped ${wantScope} (scopes: ${tok.scopes.join(' ')})`,
        );
    }
}

function checkTypeAliasLine(line, i, file, toks, bad) {
    // M5: `type X = …;` at decl head — the introducer must be keyword-scoped.
    if (!/^\s*type\s+[A-Za-z_]/.test(line)) return;
    const hit = toks.some((t) => t.text === 'type' && hasScope(t, 'keyword.other.rut'));
    if (!hit) {
        bad.push(`${file}:${i + 1} 'type' alias introducer not keyword-scoped`);
    }
}

// ---- smoke snippets (what the corpus cannot exercise) --------------------
const SNIPPETS = [
    // M1: `dataclass` is an ordinary identifier — the grammar must not endorse it.
    {
        name: 'M1 dataclass not keyword',
        src: 'let dataclass = 1;',
        text: 'dataclass',
        notScope: 'keyword',
    },
    // M2: `where` left RESERVED_KW (RFC 0043) — now a legal identifier.
    { name: 'M2 where not keyword', src: 'let where = 1;', text: 'where', notScope: 'keyword' },
    // The member-home law left `impl` unclaimed off the type head; there
    // it is an ordinary identifier.
    {
        name: 'M1 implement not keyword',
        src: 'let implement = 1;',
        text: 'implement',
        notScope: 'keyword',
    },
    // M1: `class` is an ordinary identifier now (the one-record form is
    // spelled `struct`).
    // The declared-conformance head clause: `impl` colors where a type
    // name follows it.
    {
        name: 'implement head keyword',
        src: 'struct P implement Shape { x: int32 }',
        text: 'implement',
        scope: 'keyword.other.rut',
    },
    // M1: struct decls color.
    {
        name: 'M1 class not keyword',
        src: 'let class = 1;',
        text: 'class',
        notScope: 'keyword',
    },
    // M3: the full primitive spellings color as storage.type.primitive.
    {
        name: 'M3 string primitive',
        src: 'function f(s: string, b: bytes, ok: boolean, n: int32, u: uint8, x: float64) -> boolean;',
        text: 'string',
        scope: 'storage.type.primitive.rut',
    },
    {
        name: 'M3 bytes primitive',
        src: 'function f(s: string, b: bytes, ok: boolean, n: int32, u: uint8, x: float64) -> boolean;',
        text: 'bytes',
        scope: 'storage.type.primitive.rut',
    },
    {
        name: 'M3 boolean primitive',
        src: 'function f(s: string, b: bytes, ok: boolean, n: int32, u: uint8, x: float64) -> boolean;',
        text: 'boolean',
        scope: 'storage.type.primitive.rut',
    },
    ...[
        'int8',
        'int16',
        'int32',
        'int64',
        'uint8',
        'uint16',
        'uint32',
        'uint64',
        'float32',
        'float64',
    ].map((word) => ({
        name: `M3 ${word} primitive`,
        src: `function f(x: ${word}) -> ${word};`,
        text: word,
        scope: 'storage.type.primitive.rut',
    })),
    // M3 full numeric suffixes lex as one number token.
    {
        name: 'M3 uint8 numeric suffix',
        src: 'let n = 10uint8;',
        text: '10uint8',
        scope: 'constant.numeric.rut',
    },
    {
        name: 'M3 float64 numeric suffix',
        src: 'let x = 1.5float64;',
        text: '1.5float64',
        scope: 'constant.numeric.rut',
    },
    // M3 negative: the old short names are ordinary identifiers, not types.
    ...['str', 'bool', 'i8', 'i16', 'i32', 'i64', 'u8', 'u16', 'u32', 'u64', 'f32', 'f64'].map(
        (word) => ({
            name: `M3 ${word} not a type`,
            src: `let v: ${word} = 0;`,
            text: word,
            notScope: 'storage.type',
        }),
    ),
    // M3: opaque (boot primitive, RFC 0014) colors in type position;
    // call-shaped uses keep one readable scope too (survey §2 M3).
    {
        name: 'M3 opaque builtin',
        src: 'function g(o: opaque) -> opaque;',
        text: 'opaque',
        scope: 'storage.type.builtin.rut',
    },
    // M4: nullable `?` gets a type affordance (prefix; `[?T]` and `?[T]`).
    {
        name: 'M4 ?T nullable',
        src: 'function h(p: ?T) -> ?T;',
        text: '?',
        scope: 'storage.type.nullable.rut',
    },
    {
        name: 'M4 ?[T] nullable array',
        src: 'let na: ?[int32] = nil;',
        text: '?',
        scope: 'storage.type.nullable.rut',
    },
    // M5: contextual `type` alias introducer (anchored, not blanket).
    {
        name: 'M5 type alias introducer',
        src: 'type Meters = int64;',
        text: 'type',
        scope: 'keyword.other.rut',
    },
    // M5 negative: `type` as an identifier stays plain.
    {
        name: 'M5 type identifier stays plain',
        src: 'let type = 3;',
        text: 'type',
        notScope: 'keyword',
    },
    // the edge keywords: `import`/`export` color at a decl head; an
    // identifier spelled `mod` stays plain (`mod` is no keyword).
    {
        name: 'M5 import introducer',
        src: 'import { Logger } from "ink";',
        text: 'import',
        scope: 'keyword.other.rut',
    },
    {
        name: 'M5 export introducer',
        src: 'export * as theme from "./theme";',
        text: 'export',
        scope: 'keyword.other.rut',
    },
    {
        name: 'M5 mod identifier stays plain',
        src: 'let mod = 3;',
        text: 'mod',
        notScope: 'keyword',
    },
    // M6: the operator row mirrors the lexer's LONGEST_MATCH — the live
    // compound assignments are one operator token each (`..` is NOT a
    // token; the deleted range spelling), a single `.` stays punctuation.
    {
        name: 'M6 compound assignment operator',
        src: 'let x = 1;\nx += 1;',
        text: '+=',
        scope: 'keyword.operator.rut',
    },
    {
        name: 'M6 shift assignment operator',
        src: 'let x = 1;\nx <<= 2;',
        text: '<<=',
        scope: 'keyword.operator.rut',
    },
    {
        name: 'M6 inequality operator',
        src: 'let b = a != c;',
        text: '!=',
        scope: 'keyword.operator.rut',
    },
    {
        name: 'M6 return arrow operator',
        src: 'offer function main() -> nil {}',
        text: '->',
        scope: 'keyword.operator.rut',
    },
    {
        name: 'M6 single dot punctuation',
        src: 'let n = v.length;',
        text: '.',
        scope: 'punctuation.separator.rut',
    },
    // M8: the boot item head colors; prose/comment mentions do not.
    {
        name: 'M8 primitive keyword',
        src: 'primitive opaque {',
        text: 'primitive',
        scope: 'keyword.other.rut',
    },
    {
        name: 'M8 primitive identifier stays plain',
        src: 'let primitive = 3;',
        text: 'primitive',
        notScope: 'keyword',
    },
    {
        name: 'M8 prelude identifier stays plain',
        src: 'let prelude = 3;',
        text: 'prelude',
        notScope: 'keyword',
    },
    {
        name: 'M8 builtin in comment plain',
        src: '// builtin container note',
        text: 'builtin',
        notScope: 'keyword',
    },
    // aligned-already guards: f-string interpolations re-enter source.rut; comments win.
    {
        name: 'f-string interpolation embedded',
        src: 'let t = f"{x}";',
        text: 'x',
        scope: 'meta.embedded.line.rut',
    },
    {
        name: 'comment rule wins',
        src: '// struct dataclass where string opaque ?',
        text: 'struct',
        scope: 'comment.line.double-slash.rut',
    },
    // hash-leveled multi-line literals — the grammar tracks the lexer's
    // law: the `#` run sets the level, the close is `"` + the same run,
    // and shorter-run quotes are content.
    {
        name: 'hash raw multi-line',
        src: 'let s = r#"\n  select id\n  from users\n"#;',
        text: 'select id',
        scope: 'string.quoted.other.rut',
    },
    {
        name: 'hash raw embedded quotes',
        src: 'let q = r#"she said "never""#;',
        text: 'she said "never"',
        scope: 'string.quoted.other.rut',
    },
    {
        name: 'hash raw level 2',
        src: 'let f = r##"flag = "# done"##;',
        text: 'done',
        scope: 'string.quoted.other.rut',
    },
    {
        name: 'hash f-string multi-line',
        src: 'let t = f#"row {n}\nend"#;',
        text: 'row',
        scope: 'string.interpolated.rut',
    },
    {
        name: 'hash f-string interpolation embedded',
        src: 'let t = f#"row {n}\nend"#;',
        text: 'n',
        scope: 'meta.embedded.line.rut',
    },
    // phase-3: the fallback mirrors the semantic classifier's use-line law —
    // path segments: capitalized -> type, lowercase -> namespace; brace
    // imports: capitalized -> type, lowercase -> function — plus the
    // text-based `offer` keyword fold.
    {
        name: 'offer keyword',
        src: 'offer function main() { }',
        text: 'offer',
        scope: 'keyword.other.rut',
    },
    {
        name: 'import specifier is a string',
        src: 'import { http_send } from "http_host";',
        text: '"http_host"',
        scope: 'string',
    },
    {
        name: 'import capitalized name',
        src: 'import { Net } from "pkg";',
        text: 'Net',
        scope: 'entity.name.type.rut',
    },
    {
        name: 'import imported type',
        src: 'import { Flow } from "flow";',
        text: 'Flow',
        scope: 'entity.name.type.rut',
    },
    {
        name: 'import imported function',
        src: 'import { sleep } from "builtin";',
        text: 'sleep',
        scope: 'entity.name.function.rut',
    },
    {
        name: 'import multi-line brace list',
        src: 'import { EncodeJsonError, JsonWriter } from "json";',
        text: 'JsonWriter',
        scope: 'entity.name.type.rut',
    },
    // import-line rescues: token-owned words keep their class on the edges
    // (`owned_by_tokens` — `opaque` stays the boot primitive's builtin type).
    {
        name: 'import opaque stays builtin',
        src: 'import { opaque } from "builtin";',
        text: 'opaque',
        scope: 'storage.type.builtin.rut',
    },
    // `export … from` — the re-export: the keyword colors, and the
    // clause/specifier rules classify unchanged beneath it.
    {
        name: 're-export keyword colors',
        src: 'export { PI } from "builtin";',
        text: 'export',
        scope: 'keyword.other.rut',
    },
    {
        name: 're-export imported const shape',
        src: 'export { PI } from "builtin";',
        text: 'PI',
        scope: 'entity.name.type.rut',
    },
];

function checkSnippets(grammar, bad) {
    const isWordChar = (c) => /[A-Za-z0-9_]/.test(c);
    const occurrences = (src, word) => {
        const at = [];
        const wordStart = isWordChar(word[0]);
        const wordEnd = isWordChar(word[word.length - 1]);
        for (let i = src.indexOf(word); i !== -1; i = src.indexOf(word, i + word.length)) {
            const before = i > 0 ? src[i - 1] : '';
            const after = i + word.length < src.length ? src[i + word.length] : '';
            // word-boundary guard only where the searched text has word chars
            // ('str' must not hit inside 'struct'; '?'/'.' need no guard)
            if (wordStart && isWordChar(before)) continue;
            if (wordEnd && isWordChar(after)) continue;
            at.push(i);
        }
        return at;
    };
    for (const s of SNIPPETS) {
        const toks = tokenizeDoc(grammar, `<${s.name}>`, s.src);
        const at = occurrences(s.src, s.text);
        if (!at.length) {
            bad.push(
                `smoke '${s.name}': '${s.text}' not found whole-word in ${JSON.stringify(s.src)}`,
            );
            continue;
        }
        // multi-line snippets: token offsets are line-relative — lift them onto
        // document offsets before the interval test below (line 1 maps to
        // itself, so single-line snippets are unaffected).
        const lineStarts = [0];
        let lineAcc = 0;
        for (const l of s.src.split(/\r?\n/)) {
            lineStarts.push(lineAcc + l.length + 1);
            lineAcc += l.length + 1;
        }
        for (const pos of at) {
            const end = pos + s.text.length;
            // TextMate emits tokens only where a rule matched; unmatched runs are
            // gaps — i.e. plain text with no scope of their own. So: a positive
            // scope claim needs an intersecting token carrying it; a negative
            // claim fails only if some intersecting token carries the scope.
            const covering = toks.filter((t) => {
                const dStart = lineStarts[t.line - 1] + t.start;
                return dStart < end && dStart + t.text.length > pos;
            });
            if (s.scope && !covering.some((t) => hasScope(t, s.scope))) {
                const got = covering.map((t) => t.scopes.join(' ')).join(' | ') || '<gap>';
                bad.push(`smoke '${s.name}': '${s.text}' lacks ${s.scope} (covering: ${got})`);
            }
            if (s.notScope && covering.some((t) => hasScope(t, s.notScope))) {
                const got = covering.map((t) => t.scopes.join(' ')).join(' | ');
                bad.push(
                    `smoke '${s.name}': '${s.text}' must not carry ${s.notScope} (covering: ${got})`,
                );
            }
        }
    }
}

// ---- main ----------------------------------------------------------------
async function main() {
    const grammar = await makeGrammar(GRAMMAR_PATH);
    const bad = [];

    const files = [];
    for (const root of CORPUS_ROOTS) files.push(...rutFiles(path.join(REPO, root)));
    files.sort();
    assert.ok(
        files.length >= MIN_CORPUS_FILES,
        `corpus walk found only ${files.length} .rut files (expected >= ${MIN_CORPUS_FILES})`,
    );

    let tokens = 0;
    for (const file of files) {
        const rel = path.relative(REPO, file);
        const toks = tokenizeDoc(grammar, rel, fs.readFileSync(file, 'utf8'));
        tokens += toks.length;
        const lines = fs.readFileSync(file, 'utf8').split(/\r?\n/);
        for (const tok of toks) {
            checkDeadWords(tok, bad);
            checkCodeWord(tok, bad, 'struct', 'keyword.other.rut', 'M1 decl');
            for (const ty of FULL_PRIMITIVES) {
                checkCodeWord(tok, bad, ty, 'storage.type.primitive.rut', 'M3 primitive');
            }
            checkCodeWord(tok, bad, 'opaque', 'storage.type.builtin.rut', 'M3 boot primitive');
            // `builtin` is the engine PACKAGE name, not a decl-head
            // keyword: on the use tier it is a namespace
            // (`use builtin::{ .. }`), so no keyword check applies.
        }
        // M4: every code-position `?` is the nullable prefix (RFC 0044 — prefix
        // only; corpus has no other `?` shape).
        for (const tok of toks) {
            if (
                tok.text.startsWith('?') &&
                isCode(tok) &&
                !hasScope(tok, 'storage.type.nullable.rut')
            ) {
                bad.push(
                    `${tok.file}:${tok.line} '${tok.text}' in code position is not nullable-scoped (scopes: ${tok.scopes.join(' ')})`,
                );
            }
        }
        // M5 per-line introducer check
        for (let i = 0; i < lines.length; i++) {
            const lineToks = toks.filter((t) => t.line === i + 1);
            checkTypeAliasLine(lines[i], i, rel, lineToks, bad);
        }
    }

    checkSnippets(grammar, bad);

    if (bad.length) {
        console.error(
            `grammar-corpus: ${bad.length} violation(s):\n  ${bad.slice(0, 40).join('\n  ')}${bad.length > 40 ? `\n  … (+${bad.length - 40} more)` : ''}`,
        );
        process.exit(1);
    }
    console.log(
        `grammar-corpus: PASS — ${files.length} corpus files, ${tokens} tokens, ${SNIPPETS.length} smoke assertions, 0 violations`,
    );
}

main().catch((e) => {
    console.error('grammar-corpus: FAILED —', e);
    process.exit(1);
});
