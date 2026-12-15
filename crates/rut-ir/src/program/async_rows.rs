use crate::types::TypeId;

// ---- the async-row registry ----
//
// The engine mints one family of types per async weave — the frame
// record (`TyKind::AsyncFrame`), the checkpoint enum, and the
// `Future<answer>` struct — and until
// now only NAME conventions said which rows belonged together: the
// engine side re-derived the spelling (`#hframe@...`) to find them.
// The registry replaces that with data. The compiler records what it
// minted while the rows are still in hand, the program carries the
// rows on the wire, and every consumer looks a weave up by
// (kind, key) ids — no name is matched, nothing is re-derived.

/// Which engine-minted weave a [`AsyncRow`] records. The kind is the
/// lookup's first half; the second is the row's answer-type `key`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AsyncKind {
    /// the `sleep` lane — one timer, no answer key
    Sleep,
    /// `select2` — the two-answer race (`[a_ans, b_ans]`)
    Select2,
    /// `select_all` — the n-answer join (`[t_ans]`)
    SelectAll,
    /// the completer lane (`[t_ans]`)
    Completer,
}

/// One weave's minted rows, id-keyed (the registry law): the
/// compiler's record of what it minted for one async weave, carried
/// on the wire so the engine side looks the family up by
/// (kind, key) — never by re-deriving a name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AsyncRow {
    /// which weave shape the row records
    pub kind: AsyncKind,
    /// the answer-type key: `Sleep` carries none, `Select2` the two
    /// raced answers, `SelectAll`/`Completer` the one joined answer
    pub key: Vec<TypeId>,
    /// the weave's frame record (the `TyKind::AsyncFrame` row)
    pub frame_ty: TypeId,
    /// the checkpoint enum row (one variant per await point)
    pub ckpt_ty: TypeId,
    /// the `Future<answer>` struct row — the row the engine's
    /// name-spelling lookup (`find_ty`) answered with before the
    /// registry existed
    pub fut_ty: TypeId,
}
