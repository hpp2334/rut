//! The `async { }` block: its body is typechecked under a child frame on
//! the same compiler; the two-pass answer inference runs there, and the
//! final typed IR rides the `AsyncBlock` node (lowering mints the cold
//! future over the block's body).

use super::*;
use crate::pkg::state::TypeComposing;

/// The async block call site (`ExprKind::AsyncBlock`): captures by value
/// per the frame chain, the two-pass answer inference, and a value typed
/// `Future<T>` — the lowering emits the cold `MakeFuture`.
///
/// The answer type: the expected type's element in an annotated
/// position (`let f: Future<str> = async { .. }`, a `select2` arm),
/// else the unified `return` types of an inference pass. `return` in
/// the block is the FUTURE's answer, not any enclosing fn's.
pub(crate) fn compile_async_block(
    c: &mut FnCompiler,
    node: InFile<Handle<AsyncBlockNode>>,
    expected: Option<TypeId>,
    sp: ModuleFileSpan,
) -> TcResult<TypeId> {
    let m = c.recorder.mark();
    let ty = match compile_async_block_inner(c, node, expected, sp) {
        Ok(t) => t,
        Err(e) => {
            c.recorder.abort(m);
            return Err(e);
        }
    };
    let child = c
        .recorder
        .take_async_child()
        .unwrap_or_else(|| unreachable!("async block typecheck notes its child"));
    let kind = crate::typed::Kind::AsyncBlock { child };
    c.recorder.node(kind, c.types.key_of(ty), m, sp);
    Ok(ty)
}

fn child_env(c: &mut FnCompiler, _ret: TypeId, infer: bool) -> TyEnv {
    TyEnv::new(
        c.pkg_scope,
        c.names,
        c.inputs,
        c.hosts,
        c.types,
        c.build,
        TyEnvIn {
            subst: c.env.subst().to_vec(),
            self_ty: None,
            current_struct: None,
            bounds: Vec::new(),
            is_async: true,
            block_infer: infer,
        },
    )
}

fn compile_async_block_inner(
    c: &mut FnCompiler,
    node: InFile<Handle<AsyncBlockNode>>,
    expected: Option<TypeId>,
    sp: ModuleFileSpan,
) -> TcResult<TypeId> {
    let body = node.get(c.pkg_scope.files()).body;
    let expected_elem = expected.and_then(|e| c.types.future_elem(e));
    let node_sp = node.span(c.pkg_scope.files());
    let diags_before = c.build.diags().len();
    let elem = match expected_elem {
        Some(e) => {
            let env = child_env(c, e, false);
            let save = c.enter_child(env, node_sp.range(0, 0), node.file);
            let outcome: TcResult<()> = (|| {
                c.env.set_ret(e);
                let tail_ty = c.compile_block_value(body, Some(e))?;
                if let Some(t) = tail_ty {
                    c.check_body_tail(body, t, e);
                }
                if !c.recorder.terminated() && e != TY_NIL && !c.types.is_err(e) {
                    c.build.err(
                        c.at(body),
                        format!(
                            "missing return: the `async {{ }}` block is `-> {}` but a path reaches the end of the body",
                            c.ty_name(e)
                        ),
                    );
                }
                Ok(())
            })();
            let recorder = c.leave_child(save);
            outcome?;
            let ir = c.finish_child_ir(recorder, e).ok_or(())?;
            note_child(c, node, ir);
            e
        }
        None => {
            // pass 1: infer the returns' found types
            let env = child_env(c, TY_NIL, true);
            let save = c.enter_child(env, node_sp.range(0, 0), node.file);
            let outcome: TcResult<()> = (|| {
                c.env.set_ret(TY_NIL);
                let tail_ty = c.compile_block_value(body, None)?;
                if let Some(t) = tail_ty {
                    c.env.note_block_founded(t);
                }
                Ok(())
            })();
            let founds = c.env.take_block_founds();
            let _ = c.leave_child(save);
            outcome?;
            if c.build.diags().len() > diags_before {
                return Err(());
            }
            let mut first: Option<TypeId> = None;
            let mut bad: Option<(TypeId, TypeId)> = None;
            for f in founds {
                match first {
                    None => first = Some(f),
                    Some(t) if t != f => {
                        bad = Some((t, f));
                        break;
                    }
                    _ => {}
                }
            }
            if let Some((a, b)) = bad {
                if !c.types.is_err(a) && !c.types.is_err(b) {
                    c.build.err(sp, format!(
                        "an async block's returns disagree — `{}` and `{}` (the answer is ONE type; annotate the binding to pin it)",
                        c.ty_name(a),
                        c.ty_name(b)
                    ));
                    return Err(());
                }
            }
            let elem = first.unwrap_or(TY_NIL);
            // pass 2: the found answer re-checks with the answer armed
            let env = child_env(c, elem, false);
            let save = c.enter_child(env, node_sp.range(0, 0), node.file);
            let outcome: TcResult<()> = (|| {
                c.env.set_ret(elem);
                let tail_ty = c.compile_block_value(body, Some(elem))?;
                if let Some(t) = tail_ty {
                    c.check_body_tail(body, t, elem);
                }
                if !c.recorder.terminated() && elem != TY_NIL && !c.types.is_err(elem) {
                    c.build.err(
                        c.at(body),
                        format!(
                            "missing return: the `async {{ }}` block is `-> {}` but a path reaches the end of the body",
                            c.ty_name(elem)
                        ),
                    );
                }
                Ok(())
            })();
            let recorder = c.leave_child(save);
            outcome?;
            if c.build.diags().len() > diags_before {
                return Err(());
            }
            let ir = c.finish_child_ir(recorder, elem).ok_or(())?;
            note_child(c, node, ir);
            elem
        }
    };
    let fut_ty = TypeComposing::future(elem).intern(c.types, c.names);
    Ok(fut_ty)
}

fn note_child(c: &mut FnCompiler, node: InFile<Handle<AsyncBlockNode>>, ir: crate::typed::TypedIr) {
    let node_key = c.pkg_scope.node_key(node.file, node.value.any());
    c.recorder.note_async_child(crate::typed::ChildIr {
        node: node_key,
        ir: Box::new(ir),
    });
}
