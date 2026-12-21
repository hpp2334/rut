//! The declaration stage: the package's own items enter the checker's
//! tables — collection (the passes over the root items) and the member
//! walk (`members`).

mod collect;
mod gates;
mod members;

use rut_ast::*;
use rut_ir::sym;
use rut_ir::types::*;

use crate::filed::InFile;
use crate::session::files::{ModuleFileId, ModuleFileSpan};

// `Inst` — the checker's instantiation record; named explicitly so it
// outranks `rut_ir::types::Inst` (both globs export a name of the spelling)
use crate::pkg::state::Inst;
use crate::pkg::state::*;
use crate::pkg::uses::UseIndex;
