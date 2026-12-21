//! The package-pipeline gate: a package's compile is ONE ordered list of
//! named stages — `PkgCompiler::run` (`pkg/pipeline.rs`) is the only
//! place the order lives, no stage calls another, and the schedule
//! never regrows into a body. Walks this crate's `src` (the same
//! scanner stance as `capsule_gate.rs` — the gates carry their own
//! copy) and fails naming file + line when:
//!
//! - `pkg/pipeline.rs` is missing, the retired `src/compile/`
//!   directory still exists, a retired spelling of the old body
//!   (`compile_program_inner`, `compile_program`, `PkgCompiler::new`)
//!   is still spelled anywhere under `src`, a pipeline stage file
//!   silences a lint or appends a second diagnostic list, or a file
//!   outside the stage files names the pipeline;
//! - any `fn` body in a pipeline stage file exceeds 300 lines (L10,
//!   the tripwire — the failure names the file, the line and the fn);
//! - `.seeds` is read anywhere in a stage file outside the body
//!   of `fn attach_seeds` (L4: the one reader, below the seam);
//! - `build_vtables(` or `drain_queue(` is called outside the stage
//!   files — save the one `drain_queue` inside
//!   `Ctx::compile_queue` (`pkg/mono.rs`), the root-compile door
//!   the async weave rides; a definition line is not a call.

use std::path::{Path, PathBuf};

/// the tripwire (L10): no `fn` body in a pipeline stage file exceeds this
const MAX_FN_BODY_LINES: usize = 300;

/// Every `.rs` file under `crates/rut-compiler/src`.
fn src_files() -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut out = Vec::new();
    let mut stack = vec![root];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).expect("read src dir") {
            let entry = entry.expect("src dir entry");
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
    }
    out.sort();
    assert!(
        out.len() > 20,
        "the walk found the crate's sources: {}",
        out.len()
    );
    out
}

/// The pipeline's stage files: the `.rs` files DIRECTLY under
/// `src/pkg` — no descent (`src/pkg` holds four directories that are
/// not the pipeline).
fn pipeline_files() -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src")
        .join("pkg");
    let mut out = Vec::new();
    for entry in std::fs::read_dir(&root).expect("read pkg dir") {
        let entry = entry.expect("pkg dir entry");
        let path = entry.path();
        if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
    out.sort();
    assert!(
        out.len() >= 8,
        "the walk found the pipeline's files: {}",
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
/// A `fn <name>` definition's body — `struct_body`'s fn twin (the
/// same scanner stance): the body is the first `{` after the name (a
/// signature holds no braces) to its matching brace, on code text.
/// Answers `(fn keyword offset, name, body-open offset, body)` per
/// definition; a bodiless declaration (`fn f(..);`) is skipped.
fn fn_bodies(code: &str) -> Vec<(usize, &str, usize, &str)> {
    let bytes = code.as_bytes();
    let mut out = Vec::new();
    for (word, start, end) in words(code) {
        if word != "fn" {
            continue;
        }
        // the definition's own identifier follows the keyword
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
        // the body: the first `{` after the name — unless the `;` of a
        // bodiless declaration comes first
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
        while close < bytes.len() {
            match bytes[close] {
                b'{' => depth += 1,
                b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        out.push((start, name, open, &code[open..=close]));
                        break;
                    }
                }
                _ => {}
            }
            close += 1;
        }
    }
    out
}

#[test]
fn the_package_compiles_as_one_schedule() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    assert!(
        src.join("pkg").join("pipeline.rs").is_file(),
        "pkg/pipeline.rs — the schedule's home — is missing"
    );
    assert!(
        !src.join("compile").exists(),
        "src/compile — the retired pipeline directory — still exists"
    );
    let mut hits = Vec::new();
    // the retired spellings, raw text (comments included)
    for file in src_files() {
        let text = std::fs::read_to_string(&file).expect("read src file");
        for retired in [
            "compile_program_inner",
            "compile_program",
            "PkgCompiler::new",
        ] {
            if text.contains(retired) {
                hits.push(format!("{}: the retired `{retired}`", file.display()));
            }
        }
    }
    // no lint silence and no second diagnostic list in a stage file
    for file in pipeline_files() {
        let text = std::fs::read_to_string(&file).expect("read src file");
        for banned in ["too_many_arguments", "diags.append("] {
            if text.contains(banned) {
                hits.push(format!("{}: `{banned}`", file.display()));
            }
        }
    }
    // nothing outside the stage files names the pipeline — the
    // schedule's stages are called from the schedule only (`seeds`
    // and `uses` are legitimately named by `graph/` and `pkg/declare/`)
    let stage_files = pipeline_files();
    for file in src_files() {
        if stage_files.iter().any(|p| p == &file) {
            continue;
        }
        let text = std::fs::read_to_string(&file).expect("read src file");
        for stage in [
            "crate::pkg::pipeline",
            "crate::pkg::imports",
            "crate::pkg::exports",
            "crate::pkg::bodies",
        ] {
            if text.contains(stage) {
                hits.push(format!("{}: `{stage}`", file.display()));
            }
        }
    }
    assert!(
        hits.is_empty(),
        "the package compiles as one schedule — a retired spelling, a lint \
         silence, a second diagnostic list, or a misrouted stage call \
         drifted back:\n{}",
        hits.join("\n")
    );
}

#[test]
fn no_stage_exceeds_300_lines() {
    let mut failures = Vec::new();
    for file in pipeline_files() {
        let text = std::fs::read_to_string(&file).expect("read src file");
        let code = code_only(&text);
        for (fn_at, name, _open, body) in fn_bodies(&code) {
            let lines = body.matches('\n').count() + 1;
            if lines > MAX_FN_BODY_LINES {
                failures.push(format!(
                    "{}:{}: `fn {name}`'s body is {lines} lines — the tripwire \
                     is {MAX_FN_BODY_LINES}",
                    file.display(),
                    line_of(&code, fn_at)
                ));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "no function in the pipeline's stage files exceeds 300 lines — the \
         schedule cannot regrow into a body:\n{}",
        failures.join("\n")
    );
}

#[test]
fn the_seeds_have_one_reader() {
    let mut homes: Vec<(PathBuf, usize, usize)> = Vec::new();
    let mut failures = Vec::new();
    for file in pipeline_files() {
        let text = std::fs::read_to_string(&file).expect("read src file");
        let code = code_only(&text);
        if let Some((_, _, open, body)) = fn_bodies(&code)
            .into_iter()
            .find(|(_, name, _, _)| *name == "attach_seeds")
        {
            homes.push((file.clone(), open, open + body.len()));
        }
        // every `.seeds` occurrence on code text (the next byte not an
        // identifier byte — `.seeded` is not `.seeds`)
        let bytes = code.as_bytes();
        let mut i = 0;
        while let Some(rel) = code[i..].find(".seeds") {
            let at = i + rel;
            let after = at + ".seeds".len();
            if after < bytes.len() && is_ident_byte(bytes[after]) {
                i = at + 1;
                continue;
            }
            let inside = homes
                .iter()
                .any(|(f, open, close)| *f == file && *open <= at && at <= *close);
            if !inside {
                failures.push(format!(
                    "{}:{}: `.seeds` read outside `fn attach_seeds`",
                    file.display(),
                    line_of(&code, at)
                ));
            }
            i = at + 1;
        }
    }
    assert_eq!(
        homes.len(),
        1,
        "`fn attach_seeds` — the ONE reader of the seeds — moved or died"
    );
    assert!(
        failures.is_empty(),
        "the seeds have one reader: `.seeds` is read inside `attach_seeds` \
         only:\n{}",
        failures.join("\n")
    );
}

#[test]
fn the_drains_are_scheduled_in_one_home() {
    let stage_files = pipeline_files();
    // the ONE exception: the drain inside `Ctx::compile_queue`
    // (`pkg/mono.rs`) — the root-compile door the async weave rides
    let mut exceptions = 0usize;
    let mut failures = Vec::new();
    for file in src_files() {
        let text = std::fs::read_to_string(&file).expect("read src file");
        let code = code_only(&text);
        let in_pipeline = stage_files.iter().any(|p| p == &file);
        let queue = fn_bodies(&code)
            .into_iter()
            .find(|(_, name, _, _)| *name == "compile_queue");
        for (word, word_at, end) in words(&code) {
            if word != "build_vtables" && word != "drain_queue" {
                continue;
            }
            // a definition line (`fn drain_queue(`) is not a call
            let prevs = words(&code[..word_at]);
            if prevs.last().map(|(w, _, _)| *w) == Some("fn") {
                continue;
            }
            // a call: the name immediately followed by `(`
            let bytes = code.as_bytes();
            let mut i = end;
            while i < bytes.len() && bytes_are_space(&code, i) {
                i += 1;
            }
            if i >= bytes.len() || bytes[i] != b'(' {
                continue;
            }
            // the one exception counts wherever `compile_queue`'s body
            // lives; every other call must sit in a stage file
            match &queue {
                Some((_, _, open, body)) if *open <= word_at && word_at <= *open + body.len() => {
                    exceptions += 1;
                    continue;
                }
                _ => {}
            }
            if in_pipeline {
                continue;
            }
            failures.push(format!(
                "{}:{}: `{word}(` called outside the pipeline's stage files",
                file.display(),
                line_of(&code, word_at)
            ));
        }
    }
    assert_eq!(
        exceptions, 1,
        "the one drain outside the stage files is `Ctx::compile_queue`'s — its \
         body moved or grew a second one"
    );
    assert!(
        failures.is_empty(),
        "the drains are scheduled in one home — `build_vtables`/`drain_queue` \
         calls live in the pipeline's stage files:\n{}",
        failures.join("\n")
    );
}
