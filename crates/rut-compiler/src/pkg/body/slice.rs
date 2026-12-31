//! Sequence surfaces: `s.length()`, `s[i]`, `s[i] = v`, `for (x of s)` —
//! the typecheck half; lowering expands the fused element ops.

use super::*;

#[derive(Clone)]
pub(crate) enum SliceSource {
    Array,
    Str,
    Bytes,
}

#[derive(Clone)]
pub(crate) struct SliceInfo {
    pub(crate) source: SliceSource,
    pub(crate) elem: TypeId,
}

impl<'a, 'b> FnCompiler<'a, 'b> {
    pub(crate) fn slice_info(&mut self, ty: TypeId) -> Option<SliceInfo> {
        match self.compile.types.table().kind(ty).clone() {
            TyKind::Array { elem } => Some(SliceInfo {
                source: SliceSource::Array,
                elem,
            }),
            TyKind::Str => Some(SliceInfo {
                source: SliceSource::Str,
                elem: TY_STR,
            }),
            TyKind::Bytes => Some(SliceInfo {
                source: SliceSource::Bytes,
                elem: TY_U8,
            }),
            _ => None,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn compile_sequence_member(
        &mut self,
        rt: TypeId,
        _rreg: u16,
        name: IdentId,
        name_text: &str,
        args: &[ExprRef],
        generics: &[TyRef],
        sp: ModuleFileSpan,
    ) -> TcResult<Option<TypeId>> {
        let res = self.compile_sequence_member_inner(rt, name, name_text, args, generics, sp)?;
        if res.is_some() {
            self.note_builtin_target(name);
        }
        Ok(res)
    }

    #[allow(clippy::too_many_arguments)]
    fn compile_sequence_member_inner(
        &mut self,
        rt: TypeId,
        name: IdentId,
        name_text: &str,
        args: &[ExprRef],
        generics: &[TyRef],
        sp: ModuleFileSpan,
    ) -> TcResult<Option<TypeId>> {
        if name == sym::LEN && args.is_empty() && self.slice_info(rt).is_some() {
            self.check_method_generics(name_text, 0, generics)?;
            return Ok(Some(TY_I32));
        }
        if name == sym::SLICE && args.len() == 2 {
            if let Some(info) = self.slice_info(rt) {
                self.check_method_generics(name_text, 0, generics)?;
                match &info.source {
                    SliceSource::Array => {
                        let ft = self.compile_expr(args[0], Some(TY_I32))?;
                        if ft != TY_I32 && !self.placeholder_mentions(ft) {
                            self.compile
                                .build
                                .err(sp, "slice(from, to) takes `int32` bounds");
                            return Err(());
                        }
                        let tt = self.compile_expr(args[1], Some(TY_I32))?;
                        if tt != TY_I32 && !self.placeholder_mentions(tt) {
                            self.compile
                                .build
                                .err(sp, "slice(from, to) takes `int32` bounds");
                            return Err(());
                        }
                        return Ok(Some(rt));
                    }
                    _ => {
                        self.compile
                            .build
                            .err(sp, "`slice` on this sequence is not supported");
                        return Err(());
                    }
                }
            }
        }
        if let Some(info) = self.slice_info(rt) {
            if matches!(info.source, SliceSource::Array) {
                if name == sym::PUSH {
                    if args.len() != 1 {
                        self.compile.build.err(
                            sp,
                            format!(
                                "`push` takes one argument — `a.push(v)` (got {})",
                                args.len()
                            ),
                        );
                        return Err(());
                    }
                    self.check_method_generics(name_text, 0, generics)?;
                    let at = self.compile_expr(args[0], Some(info.elem))?;
                    if !self.widens_val(args[0], at, info.elem) {
                        self.compile.build.err(
                            self.at_any(args[0].any()),
                            format!(
                                "argument 1 is `{}`, `{}` expected",
                                self.ty_name(at),
                                self.ty_name(info.elem)
                            ),
                        );
                    }
                    return Ok(Some(TY_NIL));
                }
                if name == sym::POP {
                    if !args.is_empty() {
                        self.compile
                            .build
                            .err(sp, format!("`pop` takes no arguments (got {})", args.len()));
                        return Err(());
                    }
                    self.check_method_generics(name_text, 0, generics)?;
                    return Ok(Some(info.elem));
                }
            }
        }
        Ok(None)
    }
}
