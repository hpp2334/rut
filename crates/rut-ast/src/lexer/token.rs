//! Tokens — one flat exhaustive enum. Keywords are `Ident`s
//! (the parser matches them by interner text); every word lexes as a
//! plain `Ident` and unknown keywords draw the ordinary parser errors.

use super::span::Span;

#[derive(Clone, Debug, PartialEq)]
pub enum Tok {
    // literals
    Int(u64, Option<IntSuffix>),
    Float(u64 /*f64 bits*/, Option<FloatSuffix>),
    Str(String),    // decoded UTF-8, escapes resolved
    RawStr(String), // no escape processing
    FStr(FStrTok),  // parts + lexed interpolation token windows
    Bool(bool),
    Ident(String), // every word — keywords included; the parser matches them by text

    // punctuation & operators — exhaustive, single flat enum
    LParen,
    RParen,
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    Comma,
    Semi,
    Colon,
    Colon2,
    Dot,
    Arrow, // : :: . ->
    Plus,
    Minus,
    Star,
    Slash,
    Percent, // + - * / %
    AmpAmp,
    PipePipe,
    Bang, // && || !
    Eq,
    EqEq,
    NotEq,
    Lt,
    Gt,
    LtEq,
    GtEq, // = == != < > <= >=
    PlusEq,
    MinusEq,
    StarEq,
    SlashEq,
    PercentEq, // += -= *= /= %=
    Amp,
    Pipe,
    Caret,
    Shl,
    Shr, // & | ^ << >>
    AmpEq,
    PipeEq,
    CaretEq,
    ShlEq,
    ShrEq, // &= |= ^= <<= >>=
    Question,

    Eof,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IntSuffix {
    U8,
    U16,
    U32,
    U64,
    I8,
    I16,
    I32,
    I64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FloatSuffix {
    F32,
    F64,
}

/// `f"..."` — interleaved literal chunks and interpolation references.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FStrTok {
    pub parts: Vec<FPart>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum FPart {
    /// decoded like a plain string; `{{`/`}}` -> `{`/`}`
    Lit(String),
    /// one `{ ... }` interpolation: ordinary tokens between the braces
    /// (comments/whitespace are trivia) and no synthetic `Tok::Eof`
    Interpolation(InterpolationTok),
}

/// One interpolation's token window. `span` is brace-inclusive for a
/// closed interpolation and `{`..stop for an unterminated one.
#[derive(Clone, Debug, PartialEq)]
pub struct InterpolationTok {
    pub span: Span,
    pub tokens: Vec<Token>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    pub tok: Tok,
    pub span: Span,
}

/// Move a token — and the interpolation tokens riding an `FStr`
/// interior — by `by` bytes (a suffix shift by an edit's length delta;
/// the splice's one use, recursing the same way).
pub(crate) fn shift_token(t: &mut Token, by: i64) {
    t.span.lo = (t.span.lo as i64 + by) as u32;
    t.span.hi = (t.span.hi as i64 + by) as u32;
    if let Tok::FStr(f) = &mut t.tok {
        for part in &mut f.parts {
            if let FPart::Interpolation(interp) = part {
                interp.span.lo = (interp.span.lo as i64 + by) as u32;
                interp.span.hi = (interp.span.hi as i64 + by) as u32;
                for h in &mut interp.tokens {
                    shift_token(h, by);
                }
            }
        }
    }
}

/// One comment, collected when the caller opts in (`lex_collect`).
/// A SIDE TABLE over the token stream — the parser never sees comments;
/// every comment the one lexer trivia scanner skips is ordinary trivia
/// (including those inside an interpolation). `doc` follows the rustc
/// convention: `///` and `/** … */` are outer doc comments, `//!` and
/// `/*! … */` inner ones (`////` and `/**/` are plain). The interior is
/// a pure view into the document's normalized text via [`Comment::text`]:
/// only the MARKER delimiters are stripped — leading `*`s and spacing
/// stay for the renderer to trim.
#[derive(Clone, Debug, PartialEq)]
pub struct Comment {
    pub span: Span,
    pub doc: bool,
}

impl Comment {
    /// The comment's interior — a borrowed view into `src` with only the
    /// marker delimiters stripped (a closed block's closing `*/`
    /// included). Line comments carry their trailing-space trim in
    /// `span.hi`; the interior's leading space is preserved.
    pub fn text<'a>(&self, src: &'a str) -> &'a str {
        let whole = &src[self.span.lo as usize..self.span.hi as usize];
        let line = whole.starts_with("//");
        let start = (if self.doc { 3 } else { 2 }).min(whole.len());
        let end = if !line && whole.len() >= 4 && whole.ends_with("*/") {
            whole.len() - 2
        } else {
            whole.len()
        };
        if end < start {
            return &whole[whole.len()..];
        }
        &whole[start..end]
    }
}

impl Token {
    /// Human-readable description for diagnostics ("expected X, found Y").
    pub fn describe(&self) -> String {
        use Tok::*;
        match &self.tok {
            Int(v, sfx) => match sfx {
                Some(s) => format!("integer literal `{v:?}{s:?}`"),
                None => format!("integer literal `{v}`"),
            },
            Float(v, _) => format!("float literal `{}`", f64::from_bits(*v)),
            Str(s) | RawStr(s) => format!("string literal {s:?}"),
            FStr(_) => "format string".to_string(),
            Bool(b) => format!("`{b}`"),
            Ident(s) => format!("`{s}`"),
            LParen => "`(`".into(),
            RParen => "`)`".into(),
            LBrace => "`{`".into(),
            RBrace => "`}`".into(),
            LBracket => "`[`".into(),
            RBracket => "`]`".into(),
            Comma => "`,`".into(),
            Semi => "`;`".into(),
            Colon => "`:`".into(),
            Colon2 => "`::`".into(),
            Dot => "`.`".into(),
            Arrow => "`->`".into(),
            Plus => "`+`".into(),
            Minus => "`-`".into(),
            Star => "`*`".into(),
            Slash => "`/`".into(),
            Percent => "`%`".into(),
            AmpAmp => "`&&`".into(),
            PipePipe => "`||`".into(),
            Bang => "`!`".into(),
            Eq => "`=`".into(),
            EqEq => "`==`".into(),
            NotEq => "`!=`".into(),
            Lt => "`<`".into(),
            Gt => "`>`".into(),
            LtEq => "`<=`".into(),
            GtEq => "`>=`".into(),
            PlusEq => "`+=`".into(),
            MinusEq => "`-=`".into(),
            StarEq => "`*=`".into(),
            SlashEq => "`/=`".into(),
            PercentEq => "`%=`".into(),
            Amp => "`&`".into(),
            Pipe => "`|`".into(),
            Caret => "`^`".into(),
            Shl => "`<<`".into(),
            Shr => "`>>`".into(),
            AmpEq => "`&=`".into(),
            PipeEq => "`|=`".into(),
            CaretEq => "`^=`".into(),
            ShlEq => "`<<=`".into(),
            ShrEq => "`>>=`".into(),
            Question => "`?`".into(),
            Eof => "end of file".into(),
        }
    }
}
