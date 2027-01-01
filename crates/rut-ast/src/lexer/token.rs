//! Tokens — one flat exhaustive enum. Keywords are `Ident`s (the
//! parser matches them by their source slice); `true`/`false` lex as
//! `Bool`, and every other word lexes as a plain `Ident` — unknown
//! keywords draw the ordinary parser errors.

use super::span::Span;

#[derive(Clone, Debug, PartialEq)]
pub enum Tok {
    // literals
    Int(u64, Option<IntSuffix>),
    Float(u64 /*f64 bits*/, Option<FloatSuffix>),
    Str(String),    // decoded UTF-8, escapes resolved; raw line breaks become '\n'
    RawStr(String), // no escape processing; raw line breaks become '\n'
    FormattedString(FormattedStringTok), // parts + lexed interpolation token windows
    Bool(bool),
    Ident, // every word except true/false — keywords included; text is read from the source span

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
pub struct FormattedStringTok {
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
/// closed interpolation and `{`..stop for an unterminated one. Quote/EOF
/// unterminated windows are preserved as `FPart::Interpolation`; a
/// level-0 raw newline unwinds the enclosing format literal and discards
/// its pending interpolation window (no `InterpolationTok` is emitted,
/// so the lexer's `unterminated format string` row is the only row and
/// no parser row follows).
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

/// One comment — always recorded by the lexer's side table; the parser
/// never sees source for comments and every comment is ordinary trivia.
/// The interior is a pure view into the document's raw text via
/// [`Comment::text`]: only the marker delimiters are stripped, with a
/// line comment's trailing ASCII space/tab trimmed off `span.hi`.
///
/// The same row also carries the parser's chain metadata: `next_code`
/// is the first byte at or after `span.hi` outside the ASCII layout gap
/// (space, tab, `\n`, `\r`; `u32::MAX` at end of file), `nl_after`
/// counts the logical raw line breaks (`\n`, `\r\n`, lone `\r`) in
/// that gap, and `attachable` marks a `//` comment whose raw-line prefix
/// after the optional leading BOM is empty or only ASCII space/tab.
/// Non-ASCII whitespace (NBSP, U+3000) and controls are code bytes, not
/// layout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Comment {
    /// the comment's span, marker included
    pub span: Span,
    /// first byte outside the ASCII layout gap at/after the comment's end
    pub next_code: u32,
    /// logical raw line breaks in the ASCII gap before `next_code`
    pub nl_after: u32,
    /// a line comment whose line prefix (after optional BOM) is empty or ASCII space/tab
    pub attachable: bool,
}

impl Comment {
    /// The comment's interior — a borrowed view into `src` with only the
    /// marker delimiters stripped (`//`, or `/*` plus a closing `*/`).
    pub fn text<'a>(&self, src: &'a str) -> &'a str {
        comment_interior(self.span, src)
    }
}

/// The one comment-interior rule: strip only the opening `//` (line) or
/// the `/*` opener plus a closing `*/` when present (block). No leading
/// trim and no doc-comment special case. The span must be a char-boundary
/// range beginning at a comment marker.
pub fn comment_interior(span: Span, src: &str) -> &str {
    let start = span.lo as usize;
    let end = span.hi as usize;
    debug_assert!(
        start <= end && end <= src.len(),
        "comment span {start}..{end} escapes source of {} bytes",
        src.len()
    );
    debug_assert!(
        src.is_char_boundary(start) && src.is_char_boundary(end),
        "comment span {start}..{end} is not on char boundaries"
    );
    let whole = &src[start..end];
    if let Some(rest) = whole.strip_prefix("//") {
        rest
    } else if let Some(rest) = whole.strip_prefix("/*") {
        let bytes = rest.as_bytes();
        if bytes.len() >= 2 && bytes[bytes.len() - 2] == b'*' && bytes[bytes.len() - 1] == b'/' {
            &rest[..rest.len() - 2]
        } else {
            rest
        }
    } else {
        unreachable!("comment span must begin with `//` or `/*`: {whole:?}")
    }
}

impl Tok {
    /// Source-less description of an expected token for diagnostics
    /// ("expected X, found Y"). Exhaustive over every token variant and
    /// never reads a span; `Token::describe` is the source-span reading
    /// path for genuine lexed tokens.
    pub fn describe_expected(&self) -> String {
        use Tok::*;
        match self {
            Int(..) => "integer literal".into(),
            Float(..) => "float literal".into(),
            Str(_) => "string literal".into(),
            RawStr(_) => "raw string literal".into(),
            FormattedString(_) => "format string".into(),
            Bool(b) => format!("`{b}`"),
            Ident => "identifier".into(),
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

impl Token {
    /// The token's own source spelling — the span×src join, debug-asserted
    /// in bounds, on char boundaries, and non-empty (a genuine lexed token
    /// always spans source bytes; no synthetic span describes a source
    /// token).
    fn span_text<'a>(&self, src: &'a str) -> &'a str {
        let lo = self.span.lo as usize;
        let hi = self.span.hi as usize;
        debug_assert!(
            lo < hi && hi <= src.len(),
            "token span {lo}..{hi} escapes source of {} bytes or is empty",
            src.len()
        );
        debug_assert!(
            src.is_char_boundary(lo) && src.is_char_boundary(hi),
            "token span {lo}..{hi} is not on char boundaries"
        );
        &src[lo..hi]
    }

    /// Human-readable description for diagnostics ("expected X, found Y").
    /// Numeric literals and identifier text are read from `src` through
    /// the token's own span, so radix/underscore/suffix spellings survive
    /// verbatim (`255uint32`, `0xFF_uint32`, `1.0float64`).
    pub fn describe(&self, src: &str) -> String {
        use Tok::*;
        match &self.tok {
            Int(..) => format!("integer literal `{}`", self.span_text(src)),
            Float(..) => format!("float literal `{}`", self.span_text(src)),
            Str(s) | RawStr(s) => format!("string literal {s:?}"),
            FormattedString(_) => "format string".to_string(),
            Bool(b) => format!("`{b}`"),
            Ident => format!("`{}`", self.span_text(src)),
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
