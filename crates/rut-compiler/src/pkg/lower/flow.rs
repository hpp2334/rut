//! The lowering flow capsule: the span ops carry, the loop-label stack
//! (`break`/`continue` aim at the innermost) and the definite-return flag.

use crate::session::files::ModuleFileSpan;

/// The lowering flow state: `span` is the current emitted op's position,
/// `loops` the stack of `(continue label, break label)` pairs, and
/// `terminated` the definite-return verdict (the last emitted path cannot
/// fall through).
pub(crate) struct Flow {
    span: ModuleFileSpan,
    loops: Vec<(u32, u32)>,
    terminated: bool,
}

impl Flow {
    pub(crate) fn at(span: ModuleFileSpan) -> Flow {
        Flow {
            span,
            loops: Vec::new(),
            terminated: false,
        }
    }

    pub(crate) fn span(&self) -> ModuleFileSpan {
        self.span
    }

    pub(crate) fn set_span(&mut self, sp: ModuleFileSpan) {
        self.span = sp;
    }

    pub(crate) fn push_loop(&mut self, continue_label: u32, break_label: u32) {
        self.loops.push((continue_label, break_label));
    }

    pub(crate) fn pop_loop(&mut self) {
        self.loops.pop();
    }

    /// The innermost loop's `(continue label, break label)`.
    pub(crate) fn loop_labels(&self) -> Option<(u32, u32)> {
        self.loops.last().copied()
    }

    pub(crate) fn terminated(&self) -> bool {
        self.terminated
    }

    pub(crate) fn set_terminated(&mut self, verdict: bool) {
        self.terminated = verdict;
    }

    pub(crate) fn or_terminated(&mut self, saved: bool) {
        self.terminated |= saved;
    }
}
