//! The resolution stage: a naming position resolves to a type —
//! primitives, builtins, user types (including generic structs),
//! interface objects, fn types; the alias validator.

mod bounds;
mod inst;
mod ty;

use rut_ast::*;
use rut_ir::program::IfaceDesc;
use rut_ir::sym;
use rut_ir::types::*;

use crate::module_tree::ModuleId;
use crate::session::files::ModuleFileSpan;

use crate::pkg::build::Build;

pub(crate) use bounds::{bound_ty_str, BoundMember, MemberSrc};
