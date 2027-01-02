//! The depth budget — the parser's one cap over structural AST parents
//! (`MAX_DEPTH`) beside the account of those active on the frame stack,
//! and nothing else. It exposes no field: the driver admits and releases
//! a frame's charge (`Frame::depth_cost`) and the frames' height questions
//! arrive through `Parser`'s two doors, so no arithmetic over the budget
//! exists outside this file. The hand-off record a frame carries (`Depth`)
//! lives beside `Frame`; the once-only verdict (`Parser::report_depth`)
//! beside the panel.

use crate::lexer::span::MAX_DEPTH;

pub(super) struct DepthBudget {
    /// the account: the structural AST parents active on the frame stack
    /// — never past `MAX_DEPTH`, because a charge is taken only under
    /// `admit`'s own comparison
    active: u32,
}

impl DepthBudget {
    pub(super) const fn new() -> DepthBudget {
        DepthBudget { active: 0 }
    }

    /// Take a frame's charge if the budget holds it — the driver's one
    /// push gate; answer whether it did. A refused charge is never taken.
    pub(super) fn admit(&mut self, charge: u32) -> bool {
        if self.over_for(0, charge) {
            return false;
        }
        self.active += charge;
        true
    }

    /// Hand a popping frame's charge back.
    pub(super) fn release(&mut self, charge: u32) {
        debug_assert!(
            self.active >= charge,
            "a popped frame's charge is on the account ({} < {charge})",
            self.active
        );
        self.active -= charge;
    }

    /// Is a frame on the stack past the budget with the local AST-parent
    /// height `local` — completed, or prospective (one more prefix or
    /// postfix link)? `charge` is the asking frame's own charge: it is on
    /// the account, and the frame's real parents replace it.
    pub(super) fn over_for(&self, charge: u32, local: u32) -> bool {
        Self::over(self.total(charge, local))
    }

    /// How many more AST parents fit under the budget for a frame whose
    /// local height `local` the budget holds.
    pub(super) fn room(&self, charge: u32, local: u32) -> u32 {
        let total = self.total(charge, local);
        debug_assert!(
            total <= MAX_DEPTH,
            "room is asked of a height the budget holds ({total})"
        );
        MAX_DEPTH - total
    }

    /// The module frame popped: nothing is charged.
    pub(super) fn is_settled(&self) -> bool {
        self.active == 0
    }

    /// THE one total: the active structural parents, minus the asking
    /// frame's own charge (it is on the account), plus the local height.
    fn total(&self, charge: u32, local: u32) -> u32 {
        debug_assert!(
            self.active >= charge,
            "the asking frame's charge is on the account ({} < {charge})",
            self.active
        );
        self.active - charge + local
    }

    /// THE one `>` budget comparison.
    fn over(total: u32) -> bool {
        total > MAX_DEPTH
    }
}
