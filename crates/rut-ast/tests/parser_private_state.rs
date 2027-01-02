//! Law 7 pins on the Parser: an owner's state is private — the store is
//! reached only through its doors, no frame holds the field.

mod common;

use common::parse;

use rut_ast::ItemRef;

fn crate_source(rel: &str) -> String {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("src")
        .join(rel);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

/// walk every `.rs` file under a directory of the crate's `src/`
fn walk_rs(dir: &str) -> Vec<(String, String)> {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("src")
        .join(dir);
    let mut out = Vec::new();
    let mut stack = vec![root];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap_or_else(|e| panic!("read {}: {e}", d.display())) {
            let p = e.expect("dir entry").path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|x| x == "rs") {
                let text = std::fs::read_to_string(&p)
                    .unwrap_or_else(|e| panic!("read {}: {e}", p.display()));
                out.push((p.display().to_string(), text));
            }
        }
    }
    out
}

/// `needle` as a whole word: the chars on both sides of a hit are not
/// word chars (`p.ast.other` counts; `p.astx` does not)
fn has_word(text: &str, needle: &str) -> bool {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let mut from = 0;
    while let Some(at) = text[from..].find(needle) {
        let lo = from + at;
        let hi = lo + needle.len();
        let before = if lo == 0 {
            None
        } else {
            text[..lo].chars().last()
        };
        let after = text[hi..].chars().next();
        if !before.is_some_and(word) && !after.is_some_and(word) {
            return true;
        }
        from = hi;
    }
    false
}

/// Does `text` contain `p.pos` as a bare field access (whole word, not `p.pos(`)?
fn has_bare_pos_field(text: &str) -> bool {
    let needle = "p.pos";
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let mut from = 0;
    while let Some(at) = text[from..].find(needle) {
        let lo = from + at;
        let hi = lo + needle.len();
        let before = if lo == 0 {
            None
        } else {
            text[..lo].chars().last()
        };
        let after = text[hi..].chars().next();
        if !before.is_some_and(word) && !after.is_some_and(word) && after != Some('(') {
            return true;
        }
        from = hi;
    }
    false
}

/// Walk every `.rs` file under a crate-root-relative directory.
fn walk_crate_rs(dir: &str) -> Vec<(String, String)> {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(dir);
    let mut out = Vec::new();
    let mut stack = vec![root];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap_or_else(|e| panic!("read {}: {e}", d.display())) {
            let p = e.expect("dir entry").path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|x| x == "rs") {
                let text = std::fs::read_to_string(&p)
                    .unwrap_or_else(|e| panic!("read {}: {e}", p.display()));
                out.push((p.display().to_string(), text));
            }
        }
    }
    out
}

#[test]
fn the_store_is_reached_only_through_doors() {
    // the trait replaces the two inherent methods: one door, `p.alloc(node)`
    let handle_rs = crate_source("ast/handle.rs");
    assert!(
        handle_rs.contains("pub(crate) trait Allocate"),
        "the allocation trait lives beside the macros"
    );
    assert!(
        !handle_rs.contains("fn allocate(self"),
        "the inherent `allocate` is retired"
    );
    assert!(
        !handle_rs.contains("fn alloc_plain("),
        "the inherent `alloc_plain` is retired"
    );

    // no caller of the retired spellings remains anywhere under src/
    for (path, text) in walk_rs("") {
        assert!(
            !text.contains(".allocate(") && !text.contains(".alloc_plain("),
            "retired allocation spelling in {path}"
        );
    }

    // no frame holds the field: outside `mod.rs` no `p.ast` read exists
    for (path, text) in walk_rs("parser") {
        if path.ends_with("parser/mod.rs") {
            continue;
        }
        assert!(
            !has_word(&text, "p.ast"),
            "the store field reaches outside its owner in {path}"
        );
    }

    // the owner's three doors exist
    let mod_rs = crate_source("parser/mod.rs");
    for door in [
        "pub(crate) fn alloc<",
        "pub(crate) fn get<",
        "pub(crate) fn expr_span(",
    ] {
        assert!(mod_rs.contains(door), "the Parser door is missing: {door}");
    }

    // behaviour smoke through the public door: the record-entry door
    // (`field_of_key`) and the lambda's type-depth door (`ty_ref_depth`)
    // both run under a clean parse
    let src = "function f() { let r = a::Box::<int32> { v: 1 }; let g = function (x: int32) -> int32 { x }; }";
    let (doc, diags) = parse(src);
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let ast = doc.ast();
    let items = ast.root().items(ast);
    assert_eq!(items.len(), 1, "one root item");
    assert!(
        matches!(items[0], ItemRef::Fn(_)),
        "the root item is the function"
    );
}

#[test]
fn the_parser_has_no_open_field() {
    let mod_rs = crate_source("parser/mod.rs");
    let struct_start = mod_rs
        .find("pub(crate) struct Parser<'a> {")
        .expect("Parser struct declaration");
    let after_head = struct_start + "pub(crate) struct Parser<'a> {".len();
    let struct_end = mod_rs[after_head..]
        .find("\n}")
        .map(|i| after_head + i)
        .expect("Parser struct closing brace");
    let struct_body = &mod_rs[after_head..struct_end];
    for line in struct_body.lines() {
        assert!(
            !line.trim_start().starts_with("pub(crate)"),
            "Parser field must be private: {line}"
        );
    }

    for (path, text) in walk_rs("parser") {
        if path.ends_with("parser/mod.rs") {
            continue;
        }
        for field in [
            "p.prev_end",
            "p.toks",
            "p.depth",
            "p.depth_reported",
            "p.depth_verdict",
            "p.comments",
        ] {
            assert!(
                !has_word(&text, field),
                "private Parser field `{field}` reaches outside its owner in {path}"
            );
        }
        assert!(
            !has_bare_pos_field(&text),
            "raw `p.pos` field reaches outside its owner in {path}"
        );
    }
}

#[test]
fn the_position_is_one_owner_with_two_motion_verbs() {
    let cursor_rs = crate_source("parser/cursor.rs");
    assert!(
        cursor_rs.contains("pub(super) struct Cursor"),
        "cursor.rs owns the Cursor struct"
    );
    assert!(
        cursor_rs.contains("pub(super) fn pos(&self) -> usize"),
        "Cursor exposes its asserted pos() door"
    );
    assert!(
        cursor_rs.contains("the cursor never passes the Eof (pos {}, the stream holds {} tokens)"),
        "Cursor::pos carries the bounds sentence"
    );
    for forbidden in [
        "fn bump",
        "fn skip",
        "fn split",
        "self.pos =",
        "self.pos +=",
    ] {
        assert!(
            !cursor_rs.contains(forbidden),
            "Cursor exposes no motion: `{forbidden}`"
        );
    }

    for (path, text) in walk_rs("parser") {
        if path.ends_with("parser/mod.rs") {
            continue;
        }
        for write in [
            "cursor.pos =",
            "cursor.pos +=",
            "cursor.max_pos =",
            "cursor.pending =",
        ] {
            assert!(
                !text.contains(write),
                "only parser/mod.rs writes the cursor (`{write}` in {path})"
            );
        }
    }

    let mod_rs = crate_source("parser/mod.rs");
    assert!(
        mod_rs.contains("pub(crate) fn bump(&mut self)"),
        "Parser::bump is the first motion verb"
    );
    assert!(
        mod_rs.contains("pub(crate) fn split_shr(&mut self) -> Span"),
        "Parser::split_shr is the second motion verb"
    );
    assert!(
        mod_rs.contains("cursor: Cursor::new(toks.len())"),
        "Parser::new initializes the one cursor owner"
    );
}

#[test]
fn the_depth_budget_is_one_owner_behind_its_doors() {
    let budget_rs = crate_source("parser/depth_budget.rs");
    assert!(
        budget_rs.contains("pub(super) struct DepthBudget {"),
        "depth_budget.rs owns the DepthBudget struct"
    );
    // the one field is private: not even the Parser's file reads it
    let after_head = budget_rs
        .find("pub(super) struct DepthBudget {")
        .expect("DepthBudget struct declaration")
        + "pub(super) struct DepthBudget {".len();
    let struct_body = &budget_rs[after_head..];
    let struct_body = &struct_body[..struct_body.find("\n}").expect("struct closing")];
    assert!(
        struct_body.contains("\n    active: u32,"),
        "the budget's one field is private:\n{struct_body}"
    );
    assert!(
        !struct_body.contains("pub("),
        "no budget field is open:\n{struct_body}"
    );
    // the budget's account grows in exactly one place, behind `admit`'s own comparison
    assert_eq!(
        budget_rs.matches("self.active +=").count(),
        1,
        "the account is charged in one statement"
    );
    assert_eq!(
        budget_rs.matches("self.active -=").count(),
        1,
        "the account is released in one statement"
    );
    assert_eq!(
        budget_rs.matches("> MAX_DEPTH").count(),
        1,
        "the one `>` budget comparison"
    );
    let admit_start = budget_rs
        .find("pub(super) fn admit(&mut self, charge: u32) -> bool")
        .expect("DepthBudget::admit");
    let admit = &budget_rs[admit_start..];
    let admit = &admit[..admit.find("\n    }\n").expect("admit's closing brace")];
    assert!(
        admit
            .find("if self.over_for(0, charge)")
            .expect("admit compares")
            < admit.find("self.active += charge").expect("admit charges"),
        "a charge is taken only after the comparison admits it:\n{admit}"
    );
    for door in [
        "pub(super) fn release(&mut self, charge: u32)",
        "pub(super) fn over_for(&self, charge: u32, local: u32) -> bool",
        "pub(super) fn room(&self, charge: u32, local: u32) -> u32",
        "pub(super) fn is_settled(&self) -> bool",
    ] {
        assert!(
            budget_rs.contains(door),
            "the budget door is missing: {door}"
        );
    }
    // the frames ask the Parser, never the capsule
    let mod_rs = crate_source("parser/mod.rs");
    for door in [
        "pub(crate) fn over_depth_for(&self, charge: u32, local: u32) -> bool",
        "pub(crate) fn depth_room_for(&self, charge: u32, local: u32) -> u32",
    ] {
        assert!(mod_rs.contains(door), "the Parser door is missing: {door}");
    }
    for (path, text) in walk_rs("parser") {
        if path.ends_with("parser/depth_budget.rs") || path.ends_with("parser/mod.rs") {
            continue;
        }
        assert!(
            !text.contains("over_for(") && !text.contains(".room("),
            "a frame reaches past the Parser's depth doors in {path}"
        );
    }
}

#[test]
fn recovery_lookahead_is_a_gate_not_a_table() {
    let mod_rs = crate_source("parser/mod.rs");
    for gone in ["close_ahead_table", "close_ahead_at", "close_ahead:"] {
        assert!(
            !mod_rs.contains(gone),
            "the retired close-ahead table spelling remains: `{gone}`"
        );
    }

    let scan_start = mod_rs
        .find("pub(crate) fn closes_at_own_level_ahead(&self) -> bool")
        .expect("Parser::closes_at_own_level_ahead exists");
    let scan_end = mod_rs[scan_start..]
        .find("\n    }\n")
        .map(|i| scan_start + i)
        .expect("closes_at_own_level_ahead closing brace");
    let scan = &mod_rs[scan_start..scan_end];
    for expected in [
        "Tok::LBrace",
        "Tok::RBrace",
        "Tok::Eof",
        "self.cursor.pos()",
    ] {
        assert!(
            scan.contains(expected),
            "closes_at_own_level_ahead must contain `{expected}`"
        );
    }
    assert!(
        !scan.contains(".rev()"),
        "closes_at_own_level_ahead must be a forward scan"
    );

    let block_rs = crate_source("parser/frame/block.rs");
    assert!(
        block_rs.contains("p.closes_at_own_level_ahead()"),
        "frame/block.rs asks the Parser gate"
    );
    for forbidden in ["fn closes_at_own_level_ahead", "for t in", "p.toks"] {
        assert!(
            !block_rs.contains(forbidden),
            "frame/block.rs must not contain `{forbidden}`"
        );
    }
}

#[test]
fn no_prose_names_the_retired_spellings() {
    let self_path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/parser_private_state.rs")
        .display()
        .to_string();
    for (path, text) in walk_crate_rs("") {
        if path == self_path {
            continue;
        }
        for retired in ["alloc_plain", ".allocate(", "`allocate`"] {
            assert!(
                !text.contains(retired),
                "retired allocation spelling `{retired}` remains in {path}"
            );
        }
    }
}
