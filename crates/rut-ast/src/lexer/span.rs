//! Spans — byte ranges into the normalized source; the shared nesting
//! budget.

/// Byte range into the (normalized) source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub lo: u32,
    pub hi: u32,
}

impl Span {
    pub fn new(lo: u32, hi: u32) -> Span {
        Span { lo, hi }
    }
    /// THE JOIN (the artifact law): the text a span indexes, sliced
    /// out of the CALLER's src — the exact normalized text the
    /// document owns (`Doc::text` is the join door), never a raw
    /// input.
    pub fn text(self, src: &str) -> &str {
        &src[self.lo as usize..self.hi as usize]
    }
    pub fn to(self, other: Span) -> Span {
        Span {
            lo: self.lo.min(other.lo),
            hi: self.hi.max(other.hi),
        }
    }
}

/// THE nesting budget shared by the lexer's bracket/f-string depth and
/// every parser/type/expression structural parent. Exceeding it is one
/// `nesting too deep` diagnostic and a shallow fence, never a host stack
/// overflow.
pub const MAX_DEPTH: u32 = 64;
