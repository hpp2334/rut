//! The Source laws — `Edit::between`'s reproduction and minimality,
//! the incremental line table ≡ a cold recount, the line-start door.
//! Moved verbatim from the in-crate block (all doors pub).

use rut_ast::lexer::source::{Edit, Source};

/// build a Source the way the lex lane does — table from a recount
fn src_of(text: &str) -> Source {
    let mut ls = vec![0u32];
    for (i, b) in text.bytes().enumerate() {
        if b == b'\n' {
            ls.push(i as u32 + 1);
        }
    }
    Source::new(text.to_string(), ls)
}

fn assert_edits(old: &str, new: &str) {
    let e = Edit::between(old, new);
    let mut check = old.to_string();
    check.replace_range(e.start as usize..e.old_end as usize, &e.text);
    assert_eq!(check, new, "between({old:?}, {new:?}) must reproduce");
}

#[test]
fn between_reproduces_on_shape_pairs() {
    for (old, new) in [
        ("", ""),
        ("", "x"),
        ("x", ""),
        ("abc", "abc"),
        ("abc", "abcd"),
        ("abc", "ab"),
        ("aab", "ab"),
        ("let a = 1;\nlet b = 2;\n", "let a = 1;\nlet b = 23;\n"),
        (
            "let a = 1;\nlet b = 2;\n",
            "let a = 1;\nlet b = 2;\nlet c = 3;\n",
        ),
        ("a\nb\nc", "a\nb\ncd"),
        ("héllo", "hell"),
        ("héllo", "héllo"),
        ("é", "ê"),
        ("é", "e"),
        ("xé", "yx"),
    ] {
        assert_edits(old, new);
    }
}

#[test]
fn between_is_minimal_where_bytes_allow() {
    let e = Edit::between("let a = 1;\nlet b = 2;\n", "let a = 1;\nlet b = 23;\n");
    assert_eq!(e.start, 20);
    assert_eq!(e.old_end, 20, "appending after `2` is a pure insertion");
    assert_eq!(e.text, "3");
    // pure insertion: start == old_end
    let e = Edit::between("ab", "abx");
    assert_eq!((e.start, e.old_end), (2, 2));
    assert_eq!(e.text, "x");
    // pure deletion: empty replacement
    let e = Edit::between("abx", "ab");
    assert_eq!((e.start, e.old_end), (2, 3));
    assert_eq!(e.text, "");
    // identical input: a no-op edit at EOF
    let e = Edit::between("same", "same");
    assert_eq!((e.start, e.old_end), (4, 4));
    assert_eq!(e.text, "");
}

#[test]
fn source_edit_maintains_the_line_table() {
    let mut s = src_of("a\nb\nc");
    assert_eq!(s.line_starts(), [0, 2, 4]);
    // insertion carrying newlines
    s.edit(&Edit::between("a\nb\nc", "a\nx\nyb\nc"));
    assert_eq!(s.text(), "a\nx\nyb\nc");
    assert_eq!(s.line_starts(), [0, 2, 4, 7]);
    // deletion of a newline
    s.edit(&Edit::between("a\nx\nyb\nc", "a\nx\nybc"));
    assert_eq!(s.text(), "a\nx\nybc");
    assert_eq!(s.line_starts(), [0, 2, 4]);
    // multi-line replacement collapses and reopens lines
    s.edit(&Edit::between("a\nx\nybc", "a\nZ\nW\nybc"));
    assert_eq!(s.text(), "a\nZ\nW\nybc");
    assert_eq!(s.line_starts(), [0, 2, 4, 6]);
    // append at EOF without a newline: no new line
    s.edit(&Edit::between("a\nZ\nW\nybc", "a\nZ\nW\nybc!"));
    assert_eq!(s.line_starts(), [0, 2, 4, 6]);
    // append with a trailing newline: the empty last line opens
    s.edit(&Edit::between("a\nZ\nW\nybc!", "a\nZ\nW\nybc!\n"));
    assert_eq!(s.text(), "a\nZ\nW\nybc!\n");
    assert_eq!(s.line_starts(), [0, 2, 4, 6, 11]);
}

#[test]
fn source_edit_matches_a_cold_recount_over_random_shapes() {
    // the incremental table ≡ a recount, on every hand shape the
    // lane can produce (the corpus-scale property test rides the
    // splice suite)
    let shapes = [
        ("", "x"),
        ("a\nb", "a\nb\nc\n"),
        ("a\nb\nc", ""),
        ("line one\nline two\nline three\n", "line one\nline three\n"),
        ("x = \"a\\nb\"\ny = 2\n", "x = \"a\\nb\"\nz = 3\ny = 2\n"),
        (
            "function f() {\n    r#\"\nbody\n\"#\n}\n",
            "function f() {\n    r#\"\nbody2\n\"#\n}\n",
        ),
    ];
    for (old, new) in shapes {
        let mut s = src_of(old);
        s.edit(&Edit::between(old, new));
        assert_eq!(s.text(), new);
        assert_eq!(s.line_starts(), src_of(new).line_starts(), "{new:?}");
    }
}

#[test]
fn line_start_of_finds_the_containing_line() {
    // "ab\ncd\n": the newline byte itself closes its line — line 2
    // starts at 3, the empty last line at 6
    let s = src_of("ab\ncd\n");
    assert_eq!(s.line_start_of(0), 0);
    assert_eq!(s.line_start_of(2), 0);
    assert_eq!(s.line_start_of(3), 3);
    assert_eq!(s.line_start_of(4), 3);
    assert_eq!(s.line_start_of(5), 3);
    assert_eq!(s.line_start_of(6), 6);
}
