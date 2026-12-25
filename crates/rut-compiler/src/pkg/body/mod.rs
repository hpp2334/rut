//! Body compilation — fused into one walk (M1
//! simplification: bidirectional inference + emission together; the
//! separate SSA-ish HIR is a later pass). Output: typed
//! register bytecode per function, monomorphized.

use crate::filed::InFile;
use crate::graph::Emitter;
use crate::module_tree::ModuleId;
use crate::pkg::build::Build;
use crate::pkg::scope::PkgScope;
use crate::pkg::state::{FnKey, Inst, TcResult, Types};
use crate::session::files::ModuleFileSpan;
use rut_ast::*;
use rut_ir::ops::*;
use rut_ir::program::ConstVal;
use rut_ir::sym;
use rut_ir::types::*;
use rut_ir::Interner;
use std::collections::HashMap;

mod assign;
pub(crate) mod asyncfn;
mod block;
mod call;
mod capture;
mod closure;
mod code;
mod compile;
mod expr;
mod flow;
mod fn_value;
mod fstr;
mod generic;
// crate-internal (never public — `pkg::body::intrinsic::api` is sealed)
mod fn_scope;
pub(crate) mod intrinsic;
mod lit;
mod r#loop;
mod member;
mod ops;
mod opt;
mod path;
mod record;
mod slice;
mod stmt;
mod tyenv;
mod utf8;
mod when;
mod widen;

use asyncfn::weave::Weave;
use call::Splice;
pub(crate) use capture::Capture;
use capture::Captures;
use code::Code;
pub(crate) use code::Pools;
use flow::Flow;
use fn_scope::FnScope;
pub(crate) use tyenv::LambdaSig;
use tyenv::{TyEnv, TyEnvIn};

pub(crate) struct FnCompiler<'a, 'b, 'r> {
    /// the binding table: the scope stack of locals — level 0 of the
    /// scope chain, sealed in `body/fn_scope.rs`
    fn_scope: FnScope,
    /// the package's name world, levels 1–4 — a body READS it, by
    /// shared borrow (an `import` is a root item, so level 1 is finished
    /// before the first body — a body never binds; the borrow checker
    /// is the proof). Every question takes the module it asks in —
    /// the walk's own (Flow's), never a cursor on the scope.
    pkg_scope: &'b PkgScope<'a>,
    /// the type rows: identity, layout, instantiations — they grow
    /// while bodies compile
    types: &'b mut Types,
    /// the emit sink: the code, the diagnostics, the instantiation
    /// slots and queue, the ledgers, the lambda tables —
    /// appended through `pkg::build`'s doors onto the program it
    /// borrows (`pkg/sink.rs`)
    build: &'b mut Build<'a, 'r>,
    /// the session's name table — a parameter of every door that
    /// interns or looks a name up (two compiles intern at once)
    names: &'b mut Interner,
    /// the one capability a body holds on the graph: an instantiation
    /// met is asked for and emitted where it is met
    emit: &'b mut Emitter<'a>,
    /// the emitter capsule: the register file, the op buffer, the span
    /// table, the pools, the label table and the two peephole tails —
    /// sealed in `body/code.rs`
    code: Code,
    /// the capture law's state: the pre-pass sets, the cell mint —
    /// sealed in `body/capture.rs`
    captures: Captures,
    /// the type environment: the body's frame — the return type, the
    /// `Self` type, the substitution, the owner struct and the two
    /// bound tables — sealed in `body/tyenv.rs`
    env: TyEnv,
    /// the inliner's splice: the result slot + end label a spliced
    /// body's `return` aims at, the `self` receiver register, and the
    /// recursion guard — sealed in `call/inline.rs`
    splice: Splice,
    /// the async weave's frame edge and the infer pass's harvest —
    /// sealed in `asyncfn/weave.rs`
    weave: Weave,
    /// the walk's flow state: the module the walk reads (the one
    /// current file), the span the walk arms its diagnostics with,
    /// the expression nesting depth, the loop-label stack and the
    /// definite-return flag — sealed in `flow.rs`
    flow: Flow,
}

impl<'a, 'b, 'r> FnCompiler<'a, 'b, 'r> {
    /// A body compiler over the package scope, type rows and build sink:
    /// the environment of the
    /// body about to compile, its weave (plain bodies pass
    /// `Weave::new(false)`), and the span the walk starts at. The
    /// walk reads module `m` — its decl's own file.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        pkg_scope: &'b PkgScope<'a>,
        types: &'b mut Types,
        build: &'b mut Build<'a, 'r>,
        names: &'b mut Interner,
        emit: &'b mut Emitter<'a>,
        env: TyEnv,
        weave: Weave,
        at: ModuleFileSpan,
        m: ModuleId,
    ) -> FnCompiler<'a, 'b, 'r> {
        FnCompiler {
            fn_scope: FnScope::new(),
            pkg_scope,
            types,
            build,
            names,
            emit,
            code: Code::new(),
            captures: Captures::new(),
            env,
            splice: Splice::new(),
            weave,
            flow: Flow::at(at, m),
        }
    }
}
