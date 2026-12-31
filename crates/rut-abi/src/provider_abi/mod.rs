//! Provider seam: host/provider contract, capability catalog and boundary handles.

pub mod capabilities;
pub mod provider;
#[cfg(feature = "alloc")]
pub mod refs;
