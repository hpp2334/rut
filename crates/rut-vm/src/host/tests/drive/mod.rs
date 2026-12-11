//! The driving protocol's door-level tests (the plan's Phase-4 matrix is its
//! own session; these pin the DOORS on a hand-minted machine): the fixture,
//! the two wait policies, the clock lane, and cancellation.

mod block;
mod cancel;
mod clock;
mod fixture;
mod nonblock;
