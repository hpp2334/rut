//! Body compilation — fused into one walk (M1
//! simplification: bidirectional inference + emission together; the
//! separate SSA-ish HIR is a later pass). Output: typed
//! register bytecode per function, monomorphized.

use crate::filed::InFile;
use crate::pkg::state::{Ctx, FnKey, Inst, TcResult};
use crate::session::files::{ModuleFileId, ModuleFileSpan};
use rut_ast::*;
use rut_ir::ops::*;
use rut_ir::program::ConstVal;
use rut_ir::sym;
use rut_ir::types::*;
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
pub(crate) mod intrinsic;
mod lit;
mod r#loop;
mod member;
mod ops;
mod opt;
mod path;
mod record;
mod scope;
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
use scope::Scope;
pub(crate) use tyenv::LambdaSig;
use tyenv::{TyEnv, TyEnvIn};

pub(crate) struct FnCompiler<'a, 'b> {
    ctx: &'b mut Ctx<'a>,
    /// the emitter capsule: the register file, the op buffer, the span
    /// table, the pools, the label table and the two peephole tails —
    /// sealed in `body/code.rs`
    code: Code,
    /// the binding table: the scope stack of locals — sealed in
    /// `body/scope.rs`
    scope: Scope,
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
    /// the walk's flow state: the span the walk arms its diagnostics
    /// with, the expression nesting depth, the loop-label stack and the
    /// definite-return flag — sealed in `flow.rs`
    flow: Flow,
}

impl<'a, 'b> FnCompiler<'a, 'b> {
    /// A body compiler over `ctx`: the environment of the body about to
    /// compile, its weave (plain bodies pass `Weave::new(false)`), and
    /// the span the walk starts at.
    pub(crate) fn new(
        ctx: &'b mut Ctx<'a>,
        env: TyEnv,
        weave: Weave,
        at: ModuleFileSpan,
    ) -> FnCompiler<'a, 'b> {
        FnCompiler {
            ctx,
            code: Code::new(),
            scope: Scope::new(),
            captures: Captures::new(),
            env,
            splice: Splice::new(),
            weave,
            flow: Flow::at(at),
        }
    }
}
