//! The driving protocol's door-level tests (the plan's Phase-4 matrix is its
//! own session; these pin the DOORS on a hand-minted machine): the fixture,
//! the two wait policies, the clock lane, the row marshal lane, cancellation,
//! and the kind law's poll-set pins.

mod block;
mod cancel;
mod clock;
mod fixture;
mod kind;
mod marshal;
mod nonblock;
