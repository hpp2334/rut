//! The operator/suffix DFA law: one declarative table per vocabulary,
//! longest-match results identical to the table reference, and exact
//! lexer behavior on standalone spellings and boundaries. Everything is
//! exercised through the public lexer door; the expected tables live
//! here, not behind a test-only public ops module.

mod common;

use rut_ast::lexer::token::{FloatSuffix, IntSuffix, Tok};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Suffix {
    Int(IntSuffix),
    Float(FloatSuffix),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SuffixClass {
    Int,
    Float,
}

const OPS: &[(&str, Tok)] = &[
    ("<<=", Tok::ShlEq),
    (">>=", Tok::ShrEq),
    ("<<", Tok::Shl),
    (">>", Tok::Shr),
    ("->", Tok::Arrow),
    ("::", Tok::Colon2),
    ("==", Tok::EqEq),
    ("!=", Tok::NotEq),
    ("<=", Tok::LtEq),
    (">=", Tok::GtEq),
    ("&&", Tok::AmpAmp),
    ("||", Tok::PipePipe),
    ("+=", Tok::PlusEq),
    ("-=", Tok::MinusEq),
    ("*=", Tok::StarEq),
    ("/=", Tok::SlashEq),
    ("%=", Tok::PercentEq),
    ("&=", Tok::AmpEq),
    ("|=", Tok::PipeEq),
    ("^=", Tok::CaretEq),
    ("(", Tok::LParen),
    (")", Tok::RParen),
    ("{", Tok::LBrace),
    ("}", Tok::RBrace),
    ("[", Tok::LBracket),
    ("]", Tok::RBracket),
    (",", Tok::Comma),
    (";", Tok::Semi),
    (":", Tok::Colon),
    (".", Tok::Dot),
    ("+", Tok::Plus),
    ("-", Tok::Minus),
    ("*", Tok::Star),
    ("/", Tok::Slash),
    ("%", Tok::Percent),
    ("&", Tok::Amp),
    ("|", Tok::Pipe),
    ("^", Tok::Caret),
    ("!", Tok::Bang),
    ("=", Tok::Eq),
    ("<", Tok::Lt),
    (">", Tok::Gt),
    ("?", Tok::Question),
];

const SUFFIXES: &[(&str, Suffix)] = &[
    ("uint8", Suffix::Int(IntSuffix::U8)),
    ("uint16", Suffix::Int(IntSuffix::U16)),
    ("uint32", Suffix::Int(IntSuffix::U32)),
    ("uint64", Suffix::Int(IntSuffix::U64)),
    ("int8", Suffix::Int(IntSuffix::I8)),
    ("int16", Suffix::Int(IntSuffix::I16)),
    ("int32", Suffix::Int(IntSuffix::I32)),
    ("int64", Suffix::Int(IntSuffix::I64)),
    ("float32", Suffix::Float(FloatSuffix::F32)),
    ("float64", Suffix::Float(FloatSuffix::F64)),
];

fn reference_longest<'a>(
    table: &'a [(&'static str, Tok)],
    input: &[u8],
) -> Option<(&'a Tok, usize)> {
    let mut best: Option<(&'a Tok, usize)> = None;
    for (spelling, tok) in table {
        let bytes = spelling.as_bytes();
        let len = bytes.len();
        if len <= input.len()
            && &input[..len] == bytes
            && best.is_none_or(|(_, best_len)| len > best_len)
        {
            best = Some((tok, len));
        }
    }
    best
}

fn reference_ops_tokens(bytes: &[u8]) -> Vec<(Tok, usize)> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        let rest = &bytes[i..];
        let (tok, len) = reference_longest(OPS, rest).expect("safe alphabet is all operators");
        out.push((tok.clone(), len));
        i += len;
    }
    out
}

fn for_all_strings(alphabet: &[u8], max_len: usize, f: &mut impl FnMut(&[u8])) {
    fn rec(alphabet: &[u8], max_len: usize, buf: &mut Vec<u8>, f: &mut impl FnMut(&[u8])) {
        if !buf.is_empty() {
            f(buf);
        }
        if buf.len() == max_len {
            return;
        }
        for &b in alphabet {
            buf.push(b);
            rec(alphabet, max_len, buf, f);
            buf.pop();
        }
    }
    rec(alphabet, max_len, &mut Vec::new(), f);
}

#[test]
fn every_ops_entry_lexes_standalone() {
    for (spelling, tok) in OPS {
        let (out, budget) = common::lex(spelling);
        let toks = out.toks;
        let diags = budget.rows();
        assert!(diags.is_empty(), "{spelling:?}: {diags:?}");
        assert_eq!(toks.len(), 2, "{spelling:?}: one token plus Eof: {toks:?}");
        assert_eq!(&toks[0].tok, tok, "{spelling:?}: lexed token");
        assert_eq!(
            (toks[0].span.lo, toks[0].span.hi),
            (0, spelling.len() as u32),
            "{spelling:?}: raw span"
        );
        assert_eq!(toks[1].tok, Tok::Eof);
    }
}

#[test]
fn punctuation_maximal_munch_and_boundaries() {
    let cases: &[(&str, &[Tok])] = &[
        ("<", &[Tok::Lt]),
        ("<=", &[Tok::LtEq]),
        ("<<", &[Tok::Shl]),
        ("<<=", &[Tok::ShlEq]),
        ("<x", &[Tok::Lt, Tok::Ident]),
        (">", &[Tok::Gt]),
        (">>=", &[Tok::ShrEq]),
        (">x", &[Tok::Gt, Tok::Ident]),
        ("!", &[Tok::Bang]),
        ("!=", &[Tok::NotEq]),
        ("-", &[Tok::Minus]),
        ("->", &[Tok::Arrow]),
        ("-=", &[Tok::MinusEq]),
        (":", &[Tok::Colon]),
        ("::", &[Tok::Colon2]),
        ("&&&", &[Tok::AmpAmp, Tok::Amp]),
        ("||=", &[Tok::PipePipe, Tok::Eq]),
        ("==x", &[Tok::EqEq, Tok::Ident]),
        ("++=", &[Tok::Plus, Tok::PlusEq]),
    ];
    for (src, want) in cases {
        let (out, budget) = common::lex(src);
        let toks = out.toks;
        let diags = budget.rows();
        assert!(diags.is_empty(), "{src:?}: {diags:?}");
        let kinds: Vec<Tok> = toks.into_iter().map(|t| t.tok).collect();
        let mut expected = want.to_vec();
        expected.push(Tok::Eof);
        assert_eq!(kinds, expected, "{src:?}");
    }
}

fn reference_suffix_case(word: &str, class: SuffixClass) -> (Vec<Tok>, bool) {
    let mut matched: Option<(Suffix, usize)> = None;
    for (spelling, suffix) in SUFFIXES {
        let bytes = spelling.as_bytes();
        let len = bytes.len();
        if len <= word.len()
            && &word.as_bytes()[..len] == bytes
            && matched.is_none_or(|(_, best_len)| len > best_len)
        {
            matched = Some((*suffix, len));
        }
    }
    let suffix = matched.and_then(|(suffix, len)| {
        let class_ok = matches!(
            (class, suffix),
            (SuffixClass::Int, Suffix::Int(_)) | (SuffixClass::Float, Suffix::Float(_))
        );
        if !class_ok {
            return None;
        }
        // The next byte must not continue an identifier.
        if word
            .as_bytes()
            .get(len)
            .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_' || *b == b'$')
        {
            return None;
        }
        Some(suffix)
    });
    let (head, suffix) = match class {
        SuffixClass::Int => (
            Tok::Int(
                10,
                match suffix {
                    Some(Suffix::Int(s)) => Some(s),
                    Some(Suffix::Float(_)) => unreachable!(),
                    None => None,
                },
            ),
            suffix,
        ),
        SuffixClass::Float => (
            Tok::Float(
                (1.0f64).to_bits(),
                match suffix {
                    Some(Suffix::Float(s)) => Some(s),
                    Some(Suffix::Int(_)) => unreachable!(),
                    None => None,
                },
            ),
            suffix,
        ),
    };
    let mut toks = vec![head];
    let bad_suffix = suffix.is_none() && !word.is_empty();
    if bad_suffix {
        toks.push(Tok::Ident);
    }
    toks.push(Tok::Eof);
    (toks, bad_suffix)
}

fn check_suffix_word(word: &str) {
    for (class, prefix, base) in [
        (SuffixClass::Int, "10", 2u32),
        (SuffixClass::Float, "1.0", 3u32),
    ] {
        let src = format!("{prefix}{word}");
        let (out, budget) = common::lex(&src);
        let toks = out.toks;
        let diags = budget.rows();
        let (want_toks, want_diag) = reference_suffix_case(word, class);
        assert_eq!(
            toks.iter().map(|t| t.tok.clone()).collect::<Vec<_>>(),
            want_toks,
            "{src:?}: tokens"
        );
        assert_eq!(
            diags.len(),
            usize::from(want_diag),
            "{src:?}: diagnostics {diags:?}"
        );
        if want_diag {
            assert!(
                diags[0].message.contains("invalid numeric suffix"),
                "{src:?}: {diags:?}"
            );
            assert_eq!(diags[0].span.lo, 0, "{src:?}: suffix row starts at literal");
            assert_eq!(
                diags[0].span.hi, base,
                "{src:?}: suffix row spans the numeric head"
            );
        } else if !word.is_empty() {
            assert_eq!(
                (toks[0].span.lo, toks[0].span.hi),
                (0, base + word.len() as u32),
                "{src:?}: suffix is one token span"
            );
        }
    }
}

#[test]
fn every_suffix_entry_lexes_and_boundary_is_refused() {
    for (spelling, suffix) in SUFFIXES {
        match suffix {
            Suffix::Int(sfx) => {
                let src = format!("10{spelling}");
                let (out, budget) = common::lex(&src);
                let toks = out.toks;
                let diags = budget.rows();
                assert!(diags.is_empty(), "{src:?}: {diags:?}");
                assert_eq!(toks.len(), 2, "{src:?}: {toks:?}");
                assert_eq!(toks[0].tok, Tok::Int(10, Some(*sfx)), "{src:?}");
                assert_eq!(
                    (toks[0].span.lo, toks[0].span.hi),
                    (0, src.len() as u32),
                    "{src:?}"
                );
            }
            Suffix::Float(sfx) => {
                let src = format!("1.0{spelling}");
                let (out, budget) = common::lex(&src);
                let toks = out.toks;
                let diags = budget.rows();
                assert!(diags.is_empty(), "{src:?}: {diags:?}");
                assert_eq!(toks.len(), 2, "{src:?}: {toks:?}");
                assert_eq!(
                    toks[0].tok,
                    Tok::Float((1.0f64).to_bits(), Some(*sfx)),
                    "{src:?}"
                );
                assert_eq!(
                    (toks[0].span.lo, toks[0].span.hi),
                    (0, src.len() as u32),
                    "{src:?}"
                );
            }
        }

        // A suffix followed by an identifier character is refused and
        // leaves the trailing word to the lexer.
        let word = format!("{spelling}x");
        check_suffix_word(&word);
        check_suffix_word(spelling);
    }

    // Wrong-class suffixes are not suffix matches for the literal kind.
    check_suffix_word("int32");
    check_suffix_word("float32");
    check_suffix_word("");
    let (out, budget) = common::lex("1.0float32");
    let toks = out.toks;
    let diags = budget.rows();
    assert!(diags.is_empty(), "{diags:?}");
    assert_eq!(
        toks[0].tok,
        Tok::Float((1.0f64).to_bits(), Some(FloatSuffix::F32))
    );
    let src = "10uint8x";
    let (out, budget) = common::lex(src);
    let toks = out.toks;
    let diags = budget.rows();
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert!(diags[0].message.contains("invalid numeric suffix"));
    assert_eq!(toks[0].tok, Tok::Int(10, None));
    assert_eq!(toks[1].tok, Tok::Ident);
    assert_eq!(
        &src[toks[1].span.lo as usize..toks[1].span.hi as usize],
        "uint8x"
    );
}

#[test]
fn longest_match_cross_check_against_table_reference() {
    let mut op_alphabet: Vec<u8> = OPS
        .iter()
        .flat_map(|(spelling, _)| spelling.bytes())
        // `/` can begin a comment; this punctuation sweep keeps every
        // generated byte string a pure operator sequence.
        .filter(|&b| b != b'/')
        .collect();
    op_alphabet.sort_unstable();
    op_alphabet.dedup();
    for_all_strings(&op_alphabet, 3, &mut |bytes| {
        let src = std::str::from_utf8(bytes).expect("operator alphabet is ASCII");
        let (out, budget) = common::lex(src);
        let toks = out.toks;
        let diags = budget.rows();
        assert!(diags.is_empty(), "{src:?}: {diags:?}");
        let want = reference_ops_tokens(bytes);
        assert_eq!(toks.len(), want.len() + 1, "{src:?}: tokens {toks:?}");
        let mut off = 0u32;
        for (i, (want_tok, want_len)) in want.iter().enumerate() {
            assert_eq!(&toks[i].tok, want_tok, "{src:?}: token {i}");
            assert_eq!(
                (toks[i].span.lo, toks[i].span.hi),
                (off, off + *want_len as u32),
                "{src:?}: token {i} span"
            );
            off += *want_len as u32;
        }
        assert_eq!(toks.last().map(|t| &t.tok), Some(&Tok::Eof));
    });
    for (spelling, _) in OPS {
        let bytes = spelling.as_bytes();
        for cut in 1..=bytes.len() {
            let src = std::str::from_utf8(&bytes[..cut]).expect("ASCII");
            let (out, budget) = common::lex(src);
            let toks = out.toks;
            let diags = budget.rows();
            assert!(diags.is_empty(), "{src:?}: {diags:?}");
            let want = reference_ops_tokens(&bytes[..cut]);
            assert_eq!(
                toks.iter().map(|t| t.tok.clone()).collect::<Vec<_>>(),
                want.iter()
                    .map(|(t, _)| t.clone())
                    .chain([Tok::Eof])
                    .collect::<Vec<_>>(),
                "{src:?}"
            );
        }
    }

    let mut suffix_letters: Vec<char> = SUFFIXES
        .iter()
        .flat_map(|(spelling, _)| spelling.chars())
        .filter(|c| c.is_ascii_alphabetic())
        .collect();
    suffix_letters.sort_unstable();
    suffix_letters.dedup();
    let alphabet: Vec<u8> = suffix_letters.into_iter().map(|c| c as u8).collect();
    for_all_strings(&alphabet, 3, &mut |bytes| {
        let word = std::str::from_utf8(bytes).expect("suffix alphabet is ASCII");
        check_suffix_word(word);
    });
    for (spelling, _) in SUFFIXES {
        for cut in 0..=spelling.len() {
            check_suffix_word(&spelling[..cut]);
        }
    }
}
