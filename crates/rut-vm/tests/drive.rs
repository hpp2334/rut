//! The driving protocol's door-level tests (the plan's Phase-4 matrix is its
//! own session; these pin the DOORS on a hand-minted machine): the fixture,
//! the two wait policies, the clock lane, the row marshal lane, cancellation,
//! and the kind law's poll-set pins.

#[path = "drive/block.rs"]
mod block;
#[path = "drive/cancel.rs"]
mod cancel;
#[path = "drive/clock.rs"]
mod clock;
#[path = "drive/fixture.rs"]
mod fixture;
#[path = "drive/kind.rs"]
mod kind;
#[path = "drive/marshal.rs"]
mod marshal;
#[path = "drive/nonblock.rs"]
mod nonblock;
