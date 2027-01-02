//! The token cursor — the parser's position in its window, and nothing
//! else: the slice index, the forward-only witness, and the pending virtual
//! `Gt` of a split `>>`. It exposes no motion method; `Parser`'s gates
//! (`bump`/`split_shr`) write the state through the internal field update —
//! the lexer's cursor law. The byte end of the last consumed token is the
//! Parser's (the span anchor), not the cursor's: it is the tree's span law,
//! invisible from an index alone.

use crate::lexer::token::Token;

pub(super) struct Cursor {
    pub(super) pos: usize,
    pub(super) len: usize,
    /// debug monotone-cursor witness (C4)
    pub(super) max_pos: usize,
    /// the second `Gt` of a split `Tok::Shr`, standing ahead of the slice
    pub(super) pending: Option<Token>,
}

impl Cursor {
    pub(super) fn new(len: usize) -> Cursor {
        Cursor {
            pos: 0,
            len,
            max_pos: 0,
            pending: None,
        }
    }

    /// The slice index the cursor resumes at. The stream ends in `Eof`,
    /// which `bump` never passes: `pos` always names a real token.
    pub(super) fn pos(&self) -> usize {
        debug_assert!(
            self.pos < self.len,
            "the cursor never passes the Eof (pos {}, the stream holds {} tokens)",
            self.pos,
            self.len
        );
        self.pos
    }

    pub(super) fn len(&self) -> usize {
        self.len
    }
}
