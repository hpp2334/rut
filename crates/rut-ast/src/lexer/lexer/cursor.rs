//! The cursor — raw byte position and length only. It exposes no motion
//! method; the `Lexer`'s `skip()`/`skip_inline(n)` write the offset
//! through the internal field update.

pub(super) struct Cursor {
    pub(super) pos: usize,
    pub(super) len: usize,
}

impl Cursor {
    pub(super) fn new(len: usize) -> Cursor {
        Cursor { pos: 0, len }
    }

    pub(super) fn pos(&self) -> usize {
        debug_assert!(self.pos <= self.len, "cursor position escapes its source");
        self.pos
    }

    pub(super) fn len(&self) -> usize {
        self.len
    }

    pub(super) fn is_eof(&self) -> bool {
        debug_assert!(self.pos <= self.len, "cursor position escapes its source");
        self.pos == self.len
    }
}
