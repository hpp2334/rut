//! The parser's doors state their relations (the invariants plan, 2A):
//! the token stream is audited once at [`Parser::new`] (the receiving
//! boundary's own statement of the facts the lexer's audit states at
//! the producing boundary), the tree is audited once at the end of
//! [`Parser::parse`], and every cursor/span/panel/depth door asserts
//! the relation it relies on, in words, with its values. The behavior
//! pins ride the corpus and the shared fuzz stream: in a debug build
//! every `Doc::parse` runs both audits and every door's assert, so a
//! completing parse is a passing audit.

mod common;

use common::{corpus_files, parse};
use rut_ast::{Doc, Interner};

fn parser_source(name: &str) -> String {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("src/parser")
        .join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

/// The whole `fn new` body — from its signature line to the first
/// `\n    }` line that closes it (the house slice).
fn constructor_body(mod_rs: &str) -> &str {
    let start = mod_rs
        .find("pub(crate) fn new(")
        .expect("Parser::new exists");
    let end = mod_rs[start..]
        .find("\n    }\n")
        .map(|i| start + i)
        .expect("the constructor's closing boundary");
    &mod_rs[start..end]
}

/// The whole `fn parse` body, sliced the same way.
fn parse_body(mod_rs: &str) -> &str {
    let start = mod_rs
        .find("pub(crate) fn parse(mut self) -> crate::Ast")
        .expect("Parser::parse exists");
    let end = mod_rs[start..]
        .find("\n    }\n")
        .map(|i| start + i)
        .expect("the verb's closing boundary");
    &mod_rs[start..end]
}

#[test]
fn the_constructor_audits_the_stream_it_receives() {
    // WHY NO NEGATIVE PIN: a bad stream cannot be built through a
    // public door. The parse-entry law gives the parser exactly one
    // caller (`Doc::parse`) and the stream exactly one producer (the
    // lexer), whose own audit (`Lexer::audit_tokens`) states the same
    // facts in the same words before `run` answers its list; no test
    // or production code can hand `Parser::new` a hand-built token
    // list. The audit's teeth are the source pins here (it runs, where
    // the law says) plus every completing parse below (in a debug
    // build it runs on every input).
    let mod_rs = parser_source("mod.rs");
    let ctor = constructor_body(&mod_rs);
    assert!(
        ctor.contains("audit_tokens(src, toks)"),
        "the constructor audits the stream it receives"
    );
    assert!(
        ctor.contains("cursor: Cursor::new(toks.len())"),
        "the constructor builds the one position owner and nothing else"
    );
    let audit = &mod_rs[mod_rs
        .find("fn audit_tokens(src: &str, toks: &[Token])")
        .expect("the stream audit is the constructor's private fn beside the table builder")..];
    for sentence in [
        "the stream ends in Eof — it is never empty",
        "token span {lo}..{hi} escapes source of {len} bytes",
        "token span {lo}..{hi} is not on char boundaries",
        "tokens are ordered and non-overlapping: {}..{}",
        "the stream ends in Eof at [{len}, {len}]",
    ] {
        assert!(
            audit.contains(sentence),
            "the stream audit states the lexer's sentence verbatim: `{sentence}`"
        );
    }
}

#[test]
fn the_verb_audits_the_tree_at_its_end() {
    let mod_rs = parser_source("mod.rs");
    let verb = parse_body(&mod_rs);
    let root_at = verb
        .find("ast.set_root(root)")
        .expect("the verb plants the root");
    let errors_at = verb
        .find("ast.set_errors(self.diags.finish())")
        .expect("the verb seals the panel");
    let audit_at = verb
        .find("audit_tree(&ast, root, src, overflowed)")
        .expect("the verb audits the finished tree");
    assert!(
        root_at < errors_at && errors_at < audit_at,
        "the whole-tree audit is the verb's last act: {verb}"
    );
    // the parse tail keeps the account closes and carries no second
    // stream audit: the Eof-tail asserts died with amendment B5(i) —
    // the audit at `Parser::new` is the stream's one boundary check,
    // and the lossy `as u32` died with them
    for gone in [
        "the lexer emits an Eof token",
        "the lexer terminates with Eof",
        "Eof spans the end of the raw text",
    ] {
        assert!(
            !mod_rs.contains(gone),
            "the retired Eof-tail sentence remains: `{gone}`"
        );
    }
    assert!(
        !verb.contains("as u32"),
        "the parse tail carries no lossy cast: {verb}"
    );
    let audit = &mod_rs[mod_rs
        .find("fn audit_tree(ast: &crate::Ast, root: Handle<ModuleNode>, src: &str, overflowed: bool)")
        .expect("the whole-tree audit is the verb's private fn")..];
    for sentence in [
        "the module root covers the whole source",
        "escapes source of {len} bytes",
        "is not on char boundaries",
        // THE ENVELOPE LAW's edge (task 1A) and THE FAULT-ROW LAW's row
        // carrier with its overflow case (tasks 3A and A12)
        "escapes its parent",
        "an Error node carries at least one diagnostic row — only an overflowed panel may land one without ({lo}..{hi})",
    ] {
        assert!(
            audit.contains(sentence),
            "the tree audit states its sentence: `{sentence}`"
        );
    }
    assert!(
        audit.contains("offset_u32(len)"),
        "the root check converts through the one loud door, never `as u32`"
    );
}

#[test]
fn every_door_states_its_relation_in_words() {
    let mod_rs = parser_source("mod.rs");
    let cursor_rs = parser_source("cursor.rs");
    let frame = parser_source("frame/mod.rs");
    let recover = parser_source("recover.rs");
    let head = parser_source("head.rs");
    let cursor_pos = &cursor_rs[cursor_rs
        .find("pub(super) fn pos(&self) -> usize")
        .expect("Cursor::pos")..];
    let closes_at_own_level_ahead = &mod_rs[mod_rs
        .find("pub(crate) fn closes_at_own_level_ahead(&self) -> bool")
        .expect("closes_at_own_level_ahead")..];
    let bump = &mod_rs[mod_rs.find("pub(crate) fn bump(&mut self)").expect("bump")..];
    let span_from = &mod_rs[mod_rs
        .find("pub(crate) fn span_from(&self, lo: u32)")
        .expect("span_from")..];
    let diags_since = &mod_rs[mod_rs
        .find("pub(crate) fn diags_since(&self, mark: usize)")
        .expect("diags_since")..];
    let fence = &mod_rs[mod_rs
        .find("pub(crate) fn fence(&mut self, start: usize, mark: usize)")
        .expect("fence")..];
    let fence_value = &mod_rs[mod_rs
        .find("pub(crate) fn fence_value(&self, span: Span, rows: Vec<Diag>)")
        .expect("fence_value")..];
    let drive = &mod_rs[mod_rs
        .find("fn drive(&mut self, pre_items: Vec<ItemRef>) -> Handle<ModuleNode>")
        .expect("drive")..];
    let refuse_depth = &mod_rs[mod_rs
        .find("fn refuse_depth(&mut self, child: &Frame)")
        .expect("refuse_depth")..];
    let scope_after_head = &head[head
        .find("pub(crate) fn scope_after_head(&mut self, head: &'static str)")
        .expect("scope_after_head")..];
    let depth_new = &frame[frame
        .find("pub(crate) fn new(n: u32, at: Span)")
        .expect("Depth::new")..];
    let recover_step = &recover[recover
        .find("pub(super) fn step(&mut self, p: &mut Parser)")
        .expect("RecoverFrame::step")..];
    let budget = parser_source("depth_budget.rs");
    let release = &budget[budget
        .find("pub(super) fn release(&mut self, charge: u32)")
        .expect("DepthBudget::release")..];
    let budget_total = &budget[budget
        .find("fn total(&self, charge: u32, local: u32) -> u32")
        .expect("DepthBudget::total")..];
    let room = &budget[budget
        .find("pub(super) fn room(&self, charge: u32, local: u32) -> u32")
        .expect("DepthBudget::room")..];
    let parse = parse_body(&mod_rs);

    // (door file, door slice, the sentence the brief gives it)
    let pins: [(&str, &str, &str); 21] = [
        (
            "Cursor::pos",
            cursor_pos,
            "the cursor never passes the Eof (pos {}, the stream holds {} tokens)",
        ),
        (
            "closes_at_own_level_ahead",
            closes_at_own_level_ahead,
            "the scan starts at the cursor: no virtual token stands ahead of the slice",
        ),
        ("bump", bump, "the stream ends in Eof — it is never empty"),
        (
            "bump",
            bump,
            "the cursor only moves forward: pos {} is never below max_pos {}",
        ),
        (
            "bump",
            bump,
            "tokens are ordered: {lo} starts at or after the previous token's end {prev_end}",
        ),
        (
            "span_from",
            span_from,
            "a span starts at a token the cursor consumed past or still stands on",
        ),
        (
            "diags_since",
            diags_since,
            "a mark is an index into the panel in progress (mark {mark}, rows {})",
        ),
        ("fence", fence, "a fence starts at or behind the cursor"),
        ("fence_value", fence_value, "a fence span is ordered"),
        (
            "fence_value",
            fence_value,
            "a fence carries its fault's row — only an overflowed panel may refuse it ({lo}..{hi})",
        ),
        (
            "parse",
            parse,
            "the depth account closes with the module frame",
        ),
        (
            "DepthBudget::release",
            release,
            "a popped frame's charge is on the account ({} < {charge})",
        ),
        (
            "DepthBudget::total",
            budget_total,
            "the asking frame's charge is on the account ({} < {charge})",
        ),
        (
            "DepthBudget::room",
            room,
            "room is asked of a height the budget holds ({total})",
        ),
        ("drive", drive, "a popped result is delivered once"),
        (
            "refuse_depth",
            refuse_depth,
            "a refusal hands off a poisoned depth",
        ),
        (
            "scope_after_head",
            scope_after_head,
            "a visibility head is `export` or `public` (got {head})",
        ),
        ("Depth::new", depth_new, "a depth anchor is an ordered span"),
        (
            "RecoverFrame::step",
            recover_step,
            "a recovery fence hands off Depth::ZERO",
        ),
        (
            "RecoverFrame::step",
            recover_step,
            "a skim never moves the cursor backwards",
        ),
        (
            "audit_tokens",
            &mod_rs[mod_rs.find("fn audit_tokens(").expect("audit_tokens")..],
            "the stream ends in Eof at [{len}, {len}]",
        ),
    ];
    for (door, src, sentence) in pins {
        assert!(
            src.contains(sentence),
            "{door} must state its relation in the brief's words: `{sentence}`"
        );
    }
    // each mandated sentence names no door other than its own
    assert_eq!(
        mod_rs.matches("a popped result is delivered once").count(),
        1,
        "the delivery-once sentence is stated once"
    );
    assert_eq!(
        mod_rs.matches("the cursor only moves forward: pos").count(),
        1,
        "the forward-only sentence is stated once"
    );
    // the retired message tag is gone
    assert!(
        !mod_rs.contains("cursor moved backwards"),
        "the forward-only assert's old `(C4)` tag is gone"
    );
}

#[test]
fn the_retired_fallbacks_are_gone() {
    let mod_rs = parser_source("mod.rs");
    let frame = parser_source("frame/mod.rs");
    // peek's silent fallback became the stated rule over the asserted
    // clamp; the driver's dead cursor read died with the field
    assert!(
        !mod_rs.contains("let _ = slot.entry.pos"),
        "the driver's dead `entry.pos` read is gone"
    );
    assert!(
        !mod_rs.contains(".last().unwrap()"),
        "peek's silent `.last().unwrap()` fallback is gone"
    );
    let entry_start = frame.find("pub(crate) struct FrameEntry {").unwrap();
    let entry_end = frame[entry_start..].find("\n}").unwrap() + entry_start;
    assert!(
        !frame[entry_start..entry_end].contains("pos:"),
        "FrameEntry carries no `pos` field"
    );
    assert!(
        !frame.contains("pos: p.pos"),
        "FrameEntry::capture writes no cursor copy"
    );
    assert!(
        !mod_rs.contains("pending: Option<Token>"),
        "the position fields live in the cursor"
    );
    assert!(
        !mod_rs.contains("close_ahead"),
        "the recovery table is gone"
    );
}

#[test]
fn corpus_completes_under_the_audits() {
    let files = corpus_files();
    assert!(!files.is_empty(), "the corpus roots must exist");
    for path in &files {
        let src = std::fs::read_to_string(path).expect("corpus file is readable");
        // in a debug build the constructor's stream audit and the
        // verb's tree audit run inside this parse; a firing assert is
        // a found bug — report it with this input
        let (doc, _) = parse(&src);
        assert_eq!(
            doc.len() as usize,
            src.len(),
            "{}: the parse answers a doc covering its source",
            path.display()
        );
    }
}

#[test]
fn fuzz_completes_under_the_audits() {
    // the tree-golden's one stream (one generator, one fragment table):
    // the same inputs the golden and the tree oracle ride
    for (key, src) in common::fuzz_inputs(500) {
        // both audits run inside every debug parse — completion is the
        // pin; a firing assert names the law that fell
        let (doc, _) = parse(&src);
        assert_eq!(
            doc.len() as usize,
            src.len(),
            "{key}: the parse answers a doc covering its source"
        );
    }
}

#[test]
fn every_parse_answers_a_root_covering_the_source() {
    // the tree audit's root fact, restated as behavior over both
    // input families through the public door
    let mut inputs: Vec<(String, String)> = corpus_files()
        .into_iter()
        .map(|p| {
            let src = std::fs::read_to_string(&p).expect("corpus file is readable");
            (p.display().to_string(), src)
        })
        .collect();
    inputs.extend(common::fuzz_inputs(200));
    for (key, src) in inputs {
        let doc = Doc::parse(src.clone(), &mut Interner::new());
        let span = doc.span();
        assert_eq!(
            (span.lo, span.hi),
            (0, src.len() as u32),
            "{key}: the module root must cover the whole source"
        );
    }
}
