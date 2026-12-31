//! The resolution stage: a naming position resolves to a type —
//! primitives, builtins, user types (including generic structs),
//! interface objects, fn types; the alias validator.

mod bounds;
mod inst;
mod ty;

use crate::keyed::IfaceDesc;
use crate::vocab::types::*;
use rut_ast::sym;
use rut_ast::*;

use crate::module_tree::ModuleId;
use crate::session::files::ModuleFileSpan;

use crate::pkg::build::Build;

pub(crate) use bounds::{bound_ty_str, BoundMember, MemberSrc};
