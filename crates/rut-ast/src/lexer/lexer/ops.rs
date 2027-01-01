//! Compile-time operator and numeric-suffix DFAs: one declarative table
//! per vocabulary, one fixed-size trie built at compile time, and one
//! `longest_match` door. No heap, no lazy init, no runtime table copies.

use super::super::token::{FloatSuffix, IntSuffix, Tok};

/// The one punctuation/operator spelling table.
pub(super) const OPS: &[(&[u8], Tok)] = &[
    (b"<<=", Tok::ShlEq),
    (b">>=", Tok::ShrEq),
    (b"<<", Tok::Shl),
    (b">>", Tok::Shr),
    (b"->", Tok::Arrow),
    (b"::", Tok::Colon2),
    (b"==", Tok::EqEq),
    (b"!=", Tok::NotEq),
    (b"<=", Tok::LtEq),
    (b">=", Tok::GtEq),
    (b"&&", Tok::AmpAmp),
    (b"||", Tok::PipePipe),
    (b"+=", Tok::PlusEq),
    (b"-=", Tok::MinusEq),
    (b"*=", Tok::StarEq),
    (b"/=", Tok::SlashEq),
    (b"%=", Tok::PercentEq),
    (b"&=", Tok::AmpEq),
    (b"|=", Tok::PipeEq),
    (b"^=", Tok::CaretEq),
    (b"(", Tok::LParen),
    (b")", Tok::RParen),
    (b"{", Tok::LBrace),
    (b"}", Tok::RBrace),
    (b"[", Tok::LBracket),
    (b"]", Tok::RBracket),
    (b",", Tok::Comma),
    (b";", Tok::Semi),
    (b":", Tok::Colon),
    (b".", Tok::Dot),
    (b"+", Tok::Plus),
    (b"-", Tok::Minus),
    (b"*", Tok::Star),
    (b"/", Tok::Slash),
    (b"%", Tok::Percent),
    (b"&", Tok::Amp),
    (b"|", Tok::Pipe),
    (b"^", Tok::Caret),
    (b"!", Tok::Bang),
    (b"=", Tok::Eq),
    (b"<", Tok::Lt),
    (b">", Tok::Gt),
    (b"?", Tok::Question),
];

/// A numeric-literal suffix value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Suffix {
    Int(IntSuffix),
    Float(FloatSuffix),
}

/// The one numeric-suffix spelling table.
pub(super) const SUFFIXES: &[(&[u8], Suffix)] = &[
    (b"uint8", Suffix::Int(IntSuffix::U8)),
    (b"uint16", Suffix::Int(IntSuffix::U16)),
    (b"uint32", Suffix::Int(IntSuffix::U32)),
    (b"uint64", Suffix::Int(IntSuffix::U64)),
    (b"int8", Suffix::Int(IntSuffix::I8)),
    (b"int16", Suffix::Int(IntSuffix::I16)),
    (b"int32", Suffix::Int(IntSuffix::I32)),
    (b"int64", Suffix::Int(IntSuffix::I64)),
    (b"float32", Suffix::Float(FloatSuffix::F32)),
    (b"float64", Suffix::Float(FloatSuffix::F64)),
];

const ALPHABET: usize = 128;
const MAX_STATES: usize = 64;
const NO_STATE: u8 = u8::MAX;

/// Fixed-size ASCII trie over the operator spellings; `accept` stores
/// the OPS index, never a token copy.
pub(super) struct OpDfa {
    next: [[u8; ALPHABET]; MAX_STATES],
    accept: [u8; MAX_STATES],
    states: u8,
}

impl OpDfa {
    /// The longest operator accepted on a prefix of `bytes`.
    pub(super) fn longest_match(&self, bytes: &[u8]) -> Option<(&'static Tok, usize)> {
        let (idx, len) = self.match_index(bytes)?;
        debug_assert!(idx < OPS.len(), "accepted operator index is in OPS");
        Some((&OPS[idx].1, len))
    }

    fn match_index(&self, bytes: &[u8]) -> Option<(usize, usize)> {
        let mut state = 0usize;
        let mut best: Option<(usize, usize)> = None;
        let mut i = 0usize;
        while i < bytes.len() {
            let b = bytes[i];
            if b as usize >= ALPHABET {
                break;
            }
            let next = self.next[state][b as usize];
            if next == NO_STATE {
                break;
            }
            state = next as usize;
            let accept = self.accept[state];
            if accept != NO_STATE {
                best = Some((accept as usize, i + 1));
            }
            i += 1;
        }
        best
    }
}

// The build-time assertions below are compile-time table-capacity
// boundaries (the artifact must fail to compile if a table outgrows its
// fixed sizing), so they stay `assert!` rather than `debug_assert!`.
const fn build_op_dfa() -> OpDfa {
    let mut next = [[NO_STATE; ALPHABET]; MAX_STATES];
    let mut accept = [NO_STATE; MAX_STATES];
    let mut states = 1u8;
    let mut i = 0usize;
    while i < OPS.len() {
        let spelling = OPS[i].0;
        let mut state = 0usize;
        let mut j = 0usize;
        while j < spelling.len() {
            let b = spelling[j] as usize;
            assert!(b < ALPHABET, "operator spelling is ASCII");
            let slot = next[state][b];
            if slot == NO_STATE {
                assert!(
                    (states as usize) < MAX_STATES,
                    "operator DFA exceeds MAX_STATES"
                );
                let created = states as usize;
                next[state][b] = created as u8;
                state = created;
                states += 1;
            } else {
                state = slot as usize;
            }
            j += 1;
        }
        assert!(
            i < NO_STATE as usize,
            "operator table fits the u8 accept index"
        );
        accept[state] = i as u8;
        i += 1;
    }
    OpDfa {
        next,
        accept,
        states,
    }
}

pub(super) static OPS_DFA: OpDfa = build_op_dfa();

/// Fixed-size ASCII trie over the numeric-suffix spellings.
pub(super) struct SuffixDfa {
    next: [[u8; ALPHABET]; MAX_STATES],
    accept: [u8; MAX_STATES],
    states: u8,
}

impl SuffixDfa {
    /// The longest suffix accepted on a prefix of `bytes`.
    pub(super) fn longest_match(&self, bytes: &[u8]) -> Option<(&'static Suffix, usize)> {
        let (idx, len) = self.match_index(bytes)?;
        debug_assert!(idx < SUFFIXES.len(), "accepted suffix index is in SUFFIXES");
        Some((&SUFFIXES[idx].1, len))
    }

    fn match_index(&self, bytes: &[u8]) -> Option<(usize, usize)> {
        let mut state = 0usize;
        let mut best: Option<(usize, usize)> = None;
        let mut i = 0usize;
        while i < bytes.len() {
            let b = bytes[i];
            if b as usize >= ALPHABET {
                break;
            }
            let next = self.next[state][b as usize];
            if next == NO_STATE {
                break;
            }
            state = next as usize;
            let accept = self.accept[state];
            if accept != NO_STATE {
                best = Some((accept as usize, i + 1));
            }
            i += 1;
        }
        best
    }
}

const fn build_suffix_dfa() -> SuffixDfa {
    let mut next = [[NO_STATE; ALPHABET]; MAX_STATES];
    let mut accept = [NO_STATE; MAX_STATES];
    let mut states = 1u8;
    let mut i = 0usize;
    while i < SUFFIXES.len() {
        let spelling = SUFFIXES[i].0;
        let mut state = 0usize;
        let mut j = 0usize;
        while j < spelling.len() {
            let b = spelling[j] as usize;
            assert!(b < ALPHABET, "suffix spelling is ASCII");
            let slot = next[state][b];
            if slot == NO_STATE {
                assert!(
                    (states as usize) < MAX_STATES,
                    "suffix DFA exceeds MAX_STATES"
                );
                let created = states as usize;
                next[state][b] = created as u8;
                state = created;
                states += 1;
            } else {
                state = slot as usize;
            }
            j += 1;
        }
        assert!(
            i < NO_STATE as usize,
            "suffix table fits the u8 accept index"
        );
        accept[state] = i as u8;
        i += 1;
    }
    SuffixDfa {
        next,
        accept,
        states,
    }
}

pub(super) static SUFFIX_DFA: SuffixDfa = build_suffix_dfa();

// Compile-time proof that both DFAs fit their fixed tables.
const _: () = {
    assert!(OPS_DFA.states as usize <= MAX_STATES);
    assert!(SUFFIX_DFA.states as usize <= MAX_STATES);
};
