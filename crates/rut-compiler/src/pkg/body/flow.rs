//! The walk's flow capsule: the span the walk arms its diagnostics
//! with, the expression nesting depth (`enter`/`leave`), the
//! loop-label stack and the definite-return flag — one sealed file
//! (BC2).

use super::*;

const NEST_MAX: u32 = 1024;

/// The walk's flow state: `span` is the current statement/expression's
/// position (each dispatch arm sets it before lowering), `depth` the
/// expression nesting (`enter`/`leave`), `loops` the stack of
/// `(continue label, break label)` pairs (`break`/`continue` aim at the
/// innermost), and `terminated` the definite-return verdict.
pub(crate) struct Flow {
    span: ModuleFileSpan,
    depth: u32,
    loops: Vec<(u32, u32)>, // (continue label, break label)
    /// Definite-return analysis: the last statement compiled cannot
    /// fall through (`return`, real `break`/`continue`, an if/else
    /// whose arms both terminate, an exhaustive `when` whose arms all
    /// terminate). compile_fn reads it after the body: a non-nil fn
    /// with the flag still clear has a path reaching the body's end —
    /// the "checked loosely" comment, now a diagnostic. Sticky by
    /// design: statements after a terminating one are dead code that
    /// still compiles, and the flag never flips back on their account.
    terminated: bool,
}

impl Flow {
    pub(crate) fn at(at: ModuleFileSpan) -> Flow {
        Flow {
            span: at,
            depth: 0,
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

impl<'a, 'b> FnCompiler<'a, 'b> {
    pub(crate) fn enter(&mut self) -> bool {
        self.flow.depth += 1;
        if self.flow.depth > NEST_MAX {
            self.ctx.err(
                self.flow
                    .span
                    .range(self.flow.span.value.lo, self.flow.span.value.lo + 1),
                "expression nesting too deep",
            );
            return false;
        }
        true
    }
    pub(crate) fn leave(&mut self) {
        self.flow.depth -= 1;
    }
}
