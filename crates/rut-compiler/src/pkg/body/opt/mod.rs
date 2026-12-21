//! The post-passes: `sroa` (scalar replacement of record literals) and `peephole` (the driver: copy follow-through, fusion, the primitive-optional fold) over `def_use`'s op-shape readers.
use super::*;

mod copy_fwd;
mod def_use;
mod fuse;
pub(crate) mod peephole;
mod prim;
pub(crate) mod sroa;
