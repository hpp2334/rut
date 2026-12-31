//! The compiler's private compiled-language vocabulary: the compiled row
//! label, type ids and tables, semantic ops, primitive-member tables,
//! linkage and the disposal marker. Frontend names (`sym`, `Interner`,
//! `IdentId`) come from `rut_ast`; nothing here is on the crate's public
//! face.

mod id;
mod linkage;
mod name;
pub(crate) mod ops;
pub(crate) mod primitives;
pub(crate) mod types;

pub(crate) use id::TypeId;
pub(crate) use linkage::{Linkage, MARKER_DISPOSAL};
pub(crate) use name::Name;
