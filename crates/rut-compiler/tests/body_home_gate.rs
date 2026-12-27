//! The body-home gate: under `pkg/body/` every concern has one home (the
//! body-home law). Walks the crate's `src/pkg/body` recursively (the same
//! scanner stance as `capsule_gate.rs` — the gates carry their own copy)
//! and fails naming file + line when:
//!
//! - the `.rs` files are not exactly the inventory below (adding a
//!   file is a law change: it adds a row here);
//! - a function's doc-inclusive span exceeds 300 lines — the span runs
//!   from the first leading `///` or `#[…]` line directly above the `fn`
//!   to the closing brace at the `fn`'s indent, brace-matched on comment-
//!   and string-stripped code text;
//! - a file exceeds 800 lines.
//!
//! Both budgets are the law's tripwire: a giant is an allowlist row naming
//! its file/function, its measured lines and its reason. The base tree
//! carries three such rows (the file split's arithmetic and two
//! functions no lane split owns); a new giant must be split or added here
//! by name.

use std::path::{Path, PathBuf};

/// No function under `pkg/body/` exceeds this doc-inclusive span.
const FN_BUDGET: usize = 300;

/// No file under `pkg/body/` exceeds this many lines.
const FILE_BUDGET: usize = 800;

/// The body compiler's file inventory: (path relative to `pkg/body/`,
/// one-line concern), in path order. Adding a file is a law change: it
/// adds a row here.
const INVENTORY: [(&str, &str); 46] = [
    (
        "assign.rs",
        "the assignment target forms (path chain, local, field, index/map entry) and compound `op=` checks",
    ),
    (
        "asyncfn/await.rs",
        "the `await` expression and its future payload type",
    ),
    (
        "asyncfn/block.rs",
        "the `async { }` block: its child-frame body, answer inference and typed IR",
    ),
    (
        "asyncfn/call.rs",
        "the async call shape and the future type",
    ),
    (
        "asyncfn/host.rs",
        "the host thunks and the host future call site",
    ),
    (
        "asyncfn/mod.rs",
        "the async surface: the await expression, the block, the call shape, the host future",
    ),
    (
        "block.rs",
        "blocks and their values: scoped statements under the tail law, if forms, tuple-field binding, fn-body tail",
    ),
    (
        "call/builtin.rs",
        "builtin receivers: `bytes(n)` allocation and the `?T` erasure-box recovery",
    ),
    (
        "call/dispatch.rs",
        "the call dispatch: the fn-value call and its sealed-argument finish",
    ),
    (
        "call/foreign.rs",
        "the imported-function call lane: host rows and imported fns — arity/type-parameter checks and the async splits",
    ),
    (
        "call/foreign_generic.rs",
        "the used-generic-fn lane: placeholder inference against the template row, mirror instantiation and used-struct member projection",
    ),
    (
        "call/foreign_struct.rs",
        "used-struct calls: plain-struct direct binding and the generic struct's mirror instantiation",
    ),
    (
        "call/field.rs",
        "field reads and the union provenance/capability checks that guard them",
    ),
    (
        "call/free.rs",
        "free-function calls and direct method resolution",
    ),
    (
        "call/inherent.rs",
        "an inherent method call on a concrete receiver",
    ),
    (
        "call/method.rs",
        "method dispatch on a value receiver: inherent and registered trait impls, missing-method diagnostic, receiver naming",
    ),
    (
        "call/mod.rs",
        "the calls surface: its lane modules and the `ResolvedHead` re-export",
    ),
    (
        "call/path.rs",
        "the bare-path call ladder: local rung, ambient constructors, own-use and used-fn landings, static-question fold",
    ),
    (
        "call/placeholder.rs",
        "the generic-body check's placeholder-call lane: a member call on the body's own `#<param>` row checks against its bound surface",
    ),
    (
        "call/qualified.rs",
        "the qualified call: a mod-walk head and the dep-module lane",
    ),
    (
        "call/static.rs",
        "the static-call lane: resolve the head, then one match over the head's kind",
    ),
    (
        "call/trait_static.rs",
        "interface statics: the bound-parameter static and the itable-slot call resolution",
    ),
    (
        "closure.rs",
        "the lambda expression: parameter/return resolution and the child body typechecked under a pushed frame",
    ),
    (
        "compile.rs",
        "the function-compilation driver: dispatch an instantiation to the typecheck walk",
    ),
    (
        "expr.rs",
        "the expression dispatch: `compile_expr` and its inner match — typed-IR nodes, nullable coercion, copy-by-value boundary",
    ),
    (
        "flow.rs",
        "the walk's flow capsule: current module, diagnostic span and expression depth",
    ),
    (
        "fn_value.rs",
        "the fn-value lanes: qualified head, dep module, bare fn name — each answers the empty-closure fn type",
    ),
    (
        "fstr.rs",
        "f-strings: concat typecheck, accumulator form and `check_formattable`'s verdict",
    ),
    (
        "generic.rs",
        "generic instantiation by structural unification: explicit arguments, builtin container/fn-type inference, completed substitution",
    ),
    (
        "intrinsic.rs",
        "compiler-lowered intrinsic methods: the numeric primitive bodies typechecked inline at method call sites",
    ),
    (
        "intrinsic/api.rs",
        "the intrinsic typecheck table: each engine item mapped to its result type and call facts",
    ),
    (
        "intrinsic/launcher.rs",
        "the launcher rows' typecheck: the seven intrinsic call shapes and their future results",
    ),
    (
        "lit.rs",
        "scalar and array literals: `load_lit` inference, array literal and `[v; n]` repeat fill",
    ),
    (
        "loop.rs",
        "loops and their analysis: `for..of` destructure check, and the break-binding scan behind `while`",
    ),
    (
        "member.rs",
        "member projection (the member-value law): `MemberProj`, projection walkers and struct-argument inference",
    ),
    (
        "mod.rs",
        "the body compiler surface: module declarations, re-exports and `FnCompiler`",
    ),
    (
        "ops.rs",
        "operators: binary ops, short-circuit forms and optional compare",
    ),
    (
        "path.rs",
        "a path read as a value: bare name, field chain, enum member and member-value lane, plus module-const loads",
    ),
    (
        "record.rs",
        "record and map literals: every-field-covered law, visibility seal, initializers and keyed-table typing",
    ),
    (
        "recorder.rs",
        "the typed-IR Recorder capsule: arena nodes, marks, bindings, spans, assignment plan and call-target facts",
    ),
    (
        "fn_scope.rs",
        "one body's frame chain: bindings, poison set, child frames and binding ordinals",
    ),
    (
        "slice.rs",
        "sequence operations: `s.len()`, indexing and assignment, and `for (x of s)` typecheck over element types",
    ),
    (
        "stmt.rs",
        "the statement dispatch: `compile_stmt` typechecks each statement form and records its node",
    ),
    (
        "tyenv.rs",
        "the type environment capsule: one frame per body — return/Self type, substitution, owner struct and bound tables",
    ),
    (
        "when.rs",
        "`when`: statement/expression typecheck, arm-unification hints, exhaustiveness and pattern tests",
    ),
    (
        "widen.rs",
        "the widening law: boundary coercion verdicts, boxed pass, tuple shape equality and origin counting",
    ),
];

/// The functions over `FN_BUDGET`: (path relative to `pkg/body/`, function
/// name, allowed doc-inclusive lines, reason it stays).
const FN_ALLOW: [(&str, &str, usize, &str); 0] = [];

/// The files over `FILE_BUDGET`: (path relative to `pkg/body/`, allowed
/// lines, reason it stays).
const FILE_ALLOW: [(&str, usize, &str); 1] = [
    (
        "call/static.rs",
        962,
        "the seven resolved-head lanes each carry their own signature, doc and house allow; every function inside is <= 197 (928 after the split's door plumbing, 935 after the per-file asks name their module, 941 after the placeholder-deferral guards — Law 4: a `#<param>` argument's kind verdict defers to the instantiating compile, 957 after the interner and emitter threading, 962 after the async member's mint arm — the parked-stack law's call shape)",
    ),
];

/// The lowering tree's file inventory: (path relative to `pkg/lower/`,
/// one-line concern), in path order. Adding a file is a law change: it
/// adds a row here.
const LOWER_INVENTORY: [(&str, &str); 31] = [
    (
        "async/await.rs",
        "await lowering (D18): the park op over the future cell",
    ),
    (
        "async/block.rs",
        "async-block lowering (D18): the cold future cell and its captured child",
    ),
    (
        "async/host.rs",
        "host-async lowering (D18): the four host thunks and the future cell",
    ),
    (
        "async/mod.rs",
        "the async lowering surface: await, block and host",
    ),
    (
        "call/builtin.rs",
        "builtin receivers, static and ambient calls: the builtin lowering lane",
    ),
    ("call/fn_value.rs", "function-value calls: the CallFn shape"),
    (
        "call/free.rs",
        "free-function calls (D8): direct, generic and host-backed targets",
    ),
    (
        "call/host.rs",
        "host-row calls (D8/D18): declared host rows and host async families",
    ),
    (
        "call/iface.rs",
        "interface method calls (D9/D10): the vtable slot form",
    ),
    (
        "call/intrinsic.rs",
        "intrinsic calls (D5): numeric primitives, engine natives and free rows",
    ),
    (
        "call/intrinsic/utf8.rs",
        "the UTF-8 encode intrinsic walker (D5)",
    ),
    (
        "call/method.rs",
        "the call dispatch and the member-method ladder (D8/D9/D10)",
    ),
    ("call/mod.rs", "the call-lowering surface: its lane modules"),
    (
        "expr.rs",
        "expression lowering: literals, paths, operators, casts, index, field and aggregates",
    ),
    (
        "expr/aggregate.rs",
        "tuple, array, f-string and record/map literal lowering",
    ),
    (
        "flow.rs",
        "the lowering flow capsule: emitted span, loop-label stack and definite-return flag",
    ),
    (
        "frame.rs",
        "the frame stack: a binding resolves to a register or a cell",
    ),
    ("lambda.rs", "closures and their capture parameters (D13)"),
    (
        "mod.rs",
        "the Lowerer capsule and `body` - the per-body driver",
    ),
    (
        "stmt.rs",
        "statement lowering: let, if, when, return and the statement core",
    ),
    (
        "stmt/assign.rs",
        "assignment lowering: target places and compound operators",
    ),
    (
        "stmt/loops.rs",
        "loop lowering: while, C-style and sequence loops",
    ),
    (
        "code.rs",
        "the emitter capsule: register file, op buffer, span table, pools, labels, fixup/peephole tails and `finish`",
    ),
    (
        "opt/copy_fwd.rs",
        "producer forwarding: a single-use temp copy becomes a direct destination op",
    ),
    (
        "opt/def_use.rs",
        "the op-shape readers: jump-target marking, destination-slot lens, def/use read and read-operand rewrite",
    ),
    (
        "opt/fuse.rs",
        "field-array fusion: `getf` feeding `arrget`/`arrset` becomes one fused op",
    ),
    (
        "opt/mod.rs",
        "the post-passes surface: `sroa` and `peephole` over `def_use`'s op-shape readers",
    ),
    (
        "opt/peephole.rs",
        "the peephole driver: copy follow-through, field-array fusion and the primitive-optional fold",
    ),
    (
        "opt/prim.rs",
        "the primitive-optional element fold: boxed elements elided and deref-folded on optional backing stores",
    ),
    (
        "opt/sroa.rs",
        "SROA: scalar replacement of non-escaping record literals",
    ),
    (
        "place.rs",
        "the crossing context PlaceCtx and key placement helpers",
    ),
];

/// Every `.rs` file under `crates/rut-compiler/src/pkg/lower`, recursively:
/// (path relative to `pkg/lower/` with `/`, absolute path), path-sorted.
fn lower_files() -> Vec<(String, PathBuf)> {
    files_under("lower")
}

fn files_under(dir: &str) -> Vec<(String, PathBuf)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src")
        .join("pkg")
        .join(dir);
    let mut out = Vec::new();
    let mut stack = vec![root.clone()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).expect("read dir") {
            let path = entry.expect("dir entry").path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let rel = path
                    .strip_prefix(&root)
                    .expect("file under root")
                    .to_string_lossy()
                    .replace('\\', "/");
                out.push((rel, path));
            }
        }
    }
    out.sort();
    out
}

/// Every `.rs` file under `crates/rut-compiler/src/pkg/body`, recursively:
/// (path relative to `pkg/body/` with `/`, absolute path), path-sorted.
fn body_files() -> Vec<(String, PathBuf)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src")
        .join("pkg")
        .join("body");
    let mut out = Vec::new();
    let mut stack = vec![root.clone()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).expect("read body dir") {
            let path = entry.expect("body dir entry").path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let rel = path
                    .strip_prefix(&root)
                    .expect("body file under pkg/body")
                    .to_string_lossy()
                    .replace('\\', "/");
                out.push((rel, path));
            }
        }
    }
    out.sort();
    assert!(
        out.len() > 20,
        "the walk found the body's files: {}",
        out.len()
    );
    out
}

/// Strip `//` line comments and nested `/* */` block comments; newlines
/// inside block comments are kept so line numbers stay accurate.
fn strip_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let bytes = text.as_bytes();
    let mut i = 0;
    let n = bytes.len();
    while i < n {
        if bytes[i] == b'/' && i + 1 < n && bytes[i + 1] == b'/' {
            while i < n && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if bytes[i] == b'/' && i + 1 < n && bytes[i + 1] == b'*' {
            let mut depth = 1;
            i += 2;
            while i < n && depth > 0 {
                if bytes[i] == b'/' && i + 1 < n && bytes[i + 1] == b'*' {
                    depth += 1;
                    i += 2;
                } else if bytes[i] == b'*' && i + 1 < n && bytes[i + 1] == b'/' {
                    depth -= 1;
                    i += 2;
                } else {
                    if bytes[i] == b'\n' {
                        out.push('\n');
                    }
                    i += 1;
                }
            }
            out.push(' ');
            continue;
        }
        let c = text[i..].chars().next().unwrap();
        out.push(c);
        i += c.len_utf8();
    }
    out
}

/// Blank out string-literal content (newlines kept) so a forbidden word
/// inside a diagnostic string is not mistaken for an identifier.
fn mask_strings(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'"' {
            out.push('"');
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' {
                    out.push(' ');
                    i += 1;
                    if i < bytes.len() {
                        out.push(if bytes[i] == b'\n' { '\n' } else { ' ' });
                        i += 1;
                    }
                    continue;
                }
                if bytes[i] == b'"' {
                    out.push('"');
                    i += 1;
                    break;
                }
                let c = text[i..].chars().next().unwrap();
                out.push(if c == '\n' { '\n' } else { ' ' });
                i += c.len_utf8();
            }
            continue;
        }
        let c = text[i..].chars().next().unwrap();
        out.push(c);
        i += c.len_utf8();
    }
    out
}

/// Comments stripped and string contents blanked: pure code text.
fn code_only(text: &str) -> String {
    mask_strings(&strip_comments(text))
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn line_of(text: &str, offset: usize) -> usize {
    text[..offset].matches('\n').count() + 1
}

/// Every identifier token with its byte range.
fn words(text: &str) -> Vec<(&str, usize, usize)> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if is_ident_byte(bytes[i]) {
            let start = i;
            while i < bytes.len() && is_ident_byte(bytes[i]) {
                i += 1;
            }
            out.push((&text[start..i], start, i));
        } else {
            i += 1;
        }
    }
    out
}

/// One ASCII space byte (a char-boundary-safe whitespace skip).
fn bytes_are_space(code: &str, i: usize) -> bool {
    let b = code.as_bytes()[i];
    b == b' ' || b == b'\t' || b == b'\n' || b == b'\r'
}

/// One `fn` definition's doc-inclusive span: its name, the 1-based line
/// the span opens on (the first leading `///` or `#[…]` line directly
/// above the `fn`, else the `fn` line), and its closing-brace line.
struct FnSpan<'a> {
    name: &'a str,
    first: usize,
    last: usize,
}

impl FnSpan<'_> {
    fn lines(&self) -> usize {
        self.last - self.first + 1
    }
}

/// Every bodied `fn` in `text`, located on its comment- and string-stripped
/// `code` twin (newlines preserved) and brace-matched through to its
/// closing brace; the span opens at the leading doc/attr lines above it.
fn fn_spans<'a>(text: &str, code: &'a str) -> Vec<FnSpan<'a>> {
    let lines: Vec<&str> = text.split('\n').collect();
    let bytes = code.as_bytes();
    let mut out = Vec::new();
    for (word, start, end) in words(code) {
        if word != "fn" {
            continue;
        }
        let mut i = end;
        while i < bytes.len() && bytes_are_space(code, i) {
            i += 1;
        }
        let name_start = i;
        while i < bytes.len() && is_ident_byte(bytes[i]) {
            i += 1;
        }
        if i == name_start {
            continue;
        }
        let name = &code[name_start..i];
        // the body: the first `{` after the name (a signature holds no
        // braces) to its matching brace, on code text
        let mut open = None;
        let mut j = i;
        while j < bytes.len() {
            if bytes[j] == b'{' {
                open = Some(j);
                break;
            }
            if bytes[j] == b';' {
                break;
            }
            j += 1;
        }
        let Some(open) = open else {
            continue;
        };
        let mut depth = 1usize;
        let mut close = open + 1;
        let mut closed = None;
        while close < bytes.len() {
            match bytes[close] {
                b'{' => depth += 1,
                b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        closed = Some(close);
                        break;
                    }
                }
                _ => {}
            }
            close += 1;
        }
        let Some(close) = closed else {
            continue;
        };
        let fn_line = line_of(code, start);
        let mut first = fn_line;
        while first > 1 {
            let above = lines.get(first - 2).copied().unwrap_or("").trim();
            if above.starts_with("///") || above.starts_with("#[") {
                first -= 1;
            } else {
                break;
            }
        }
        let last = line_of(code, close);
        out.push(FnSpan { name, first, last });
    }
    out
}

#[test]
fn the_body_tree_is_the_inventory() {
    let found: Vec<String> = body_files().into_iter().map(|(rel, _)| rel).collect();
    let mut failures = Vec::new();
    for (i, (rel, concern)) in INVENTORY.iter().enumerate() {
        if concern.is_empty() || concern.contains('\n') {
            failures.push(format!(
                "the inventory row `{rel}` needs one non-empty concern line"
            ));
        }
        if INVENTORY[..i].iter().any(|(p, _)| p == rel) {
            failures.push(format!("the inventory row `{rel}` is listed twice"));
        }
        if !found.iter().any(|f| f == rel) {
            failures.push(format!(
                "`pkg/body/{rel}` is in the inventory but missing from the tree"
            ));
        }
    }
    for rel in &found {
        if !INVENTORY.iter().any(|(p, _)| p == rel) {
            failures.push(format!(
                "`pkg/body/{rel}` is under `pkg/body/` but not in the inventory — \
                 adding a file is a law change: add its row to `INVENTORY`"
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "the body tree is the 46-file inventory (the body-home law — one home per concern):\n{}",
        failures.join("\n")
    );
}

#[test]
fn no_function_exceeds_its_budget() {
    let mut failures = Vec::new();
    let mut used = vec![false; FN_ALLOW.len()];
    for (rel, path) in body_files() {
        let text = std::fs::read_to_string(&path).expect("read body file");
        let code = code_only(&text);
        for span in fn_spans(&text, &code) {
            let lines = span.lines();
            if lines <= FN_BUDGET {
                continue;
            }
            match FN_ALLOW
                .iter()
                .enumerate()
                .find(|(_, (p, n, _, _))| *p == rel && *n == span.name)
            {
                Some((idx, (_, _, cap, why))) => {
                    used[idx] = true;
                    if lines > *cap {
                        failures.push(format!(
                            "pkg/body/{rel}:{}: `fn {}` is {lines} lines (doc-inclusive) — \
                             grew past its allowlist entry of {cap} ({why})",
                            span.first, span.name
                        ));
                    }
                }
                None => failures.push(format!(
                    "pkg/body/{rel}:{}: `fn {}` is {lines} lines (doc-inclusive) — \
                     over FN_BUDGET = {FN_BUDGET}",
                    span.first, span.name
                )),
            }
        }
    }
    for (i, (rel, name, _, _)) in FN_ALLOW.iter().enumerate() {
        if !used[i] {
            failures.push(format!(
                "the allowlist entry `{rel}` `{name}` is unused — no function over \
                 FN_BUDGET = {FN_BUDGET} needs it"
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "no function under `pkg/body/` exceeds {FN_BUDGET} lines (doc-inclusive span — \
         from the first leading `///`/`#[…]` line through the closing brace):\n{}",
        failures.join("\n")
    );
}

#[test]
fn no_file_exceeds_its_budget() {
    let mut failures = Vec::new();
    let mut used = vec![false; FILE_ALLOW.len()];
    for (rel, path) in body_files() {
        let text = std::fs::read_to_string(&path).expect("read body file");
        let lines = text.lines().count();
        if lines <= FILE_BUDGET {
            continue;
        }
        match FILE_ALLOW
            .iter()
            .enumerate()
            .find(|(_, (p, _, _))| *p == rel)
        {
            Some((idx, (_, cap, why))) => {
                used[idx] = true;
                if lines > *cap {
                    failures.push(format!(
                        "pkg/body/{rel}: {lines} lines — grew past its allowlist entry \
                         of {cap} ({why})"
                    ));
                }
            }
            None => failures.push(format!(
                "pkg/body/{rel}: {lines} lines — over FILE_BUDGET = {FILE_BUDGET}"
            )),
        }
    }
    for (i, (rel, _, _)) in FILE_ALLOW.iter().enumerate() {
        if !used[i] {
            failures.push(format!(
                "the allowlist entry `{rel}` is unused — no file over \
                 FILE_BUDGET = {FILE_BUDGET} needs it"
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "no file under `pkg/body/` exceeds {FILE_BUDGET} lines:\n{}",
        failures.join("\n")
    );
}
#[test]
fn the_lower_tree_is_the_inventory() {
    let found: Vec<String> = lower_files().into_iter().map(|(rel, _)| rel).collect();
    let mut failures = Vec::new();
    for (i, (rel, concern)) in LOWER_INVENTORY.iter().enumerate() {
        if concern.is_empty() || concern.contains('\n') {
            failures.push(format!(
                "the lower inventory row `{rel}` needs one non-empty concern line"
            ));
        }
        if LOWER_INVENTORY[..i].iter().any(|(p, _)| p == rel) {
            failures.push(format!("the lower inventory row `{rel}` is listed twice"));
        }
        if !found.iter().any(|f| f == rel) {
            failures.push(format!(
                "`pkg/lower/{rel}` is in the inventory but missing from the tree"
            ));
        }
    }
    for rel in &found {
        if !LOWER_INVENTORY.iter().any(|(p, _)| p == rel) {
            failures.push(format!(
                "`pkg/lower/{rel}` is under `pkg/lower/` but not in the inventory —                  adding a file is a law change: add its row to `LOWER_INVENTORY`"
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "the lowering tree is the {}-file inventory (one home per concern):\n{}",
        LOWER_INVENTORY.len(),
        failures.join("\n")
    );
}

#[test]
fn no_lower_function_exceeds_its_budget() {
    let mut failures = Vec::new();
    for (rel, path) in lower_files() {
        let text = std::fs::read_to_string(&path).expect("read lower file");
        let code = code_only(&text);
        for span in fn_spans(&text, &code) {
            let lines = span.lines();
            if lines > FN_BUDGET {
                failures.push(format!(
                    "pkg/lower/{rel}:{}: `fn {}` is {lines} lines (doc-inclusive) —                      over FN_BUDGET = {FN_BUDGET}",
                    span.first, span.name
                ));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "no function under `pkg/lower/` exceeds {FN_BUDGET} lines (doc-inclusive span):\n{}",
        failures.join("\n")
    );
}

#[test]
fn no_lower_file_exceeds_its_budget() {
    let mut failures = Vec::new();
    for (rel, path) in lower_files() {
        let text = std::fs::read_to_string(&path).expect("read lower file");
        let lines = text.lines().count();
        if lines > FILE_BUDGET {
            failures.push(format!(
                "pkg/lower/{rel}: {lines} lines — over FILE_BUDGET = {FILE_BUDGET}"
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "no file under `pkg/lower/` exceeds {FILE_BUDGET} lines:\n{}",
        failures.join("\n")
    );
}
