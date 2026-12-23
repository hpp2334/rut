//! F-strings: the concat desugaring (parts to registers, one `Nat::Concat`), the accumulator form, and `check_formattable`'s verdict.

use super::*;

impl<'a, 'b> FnCompiler<'a, 'b> {
    pub(crate) fn compile_fstr(
        &mut self,
        parts: Vec<FPartAst>,
        _expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let part_regs = self.compile_fstr_parts(&parts, sp)?;
        // An f-string with a single part needs no concatenation — the part
        // already is the result (`f"{x}"` is `x` after the `Str` above).
        if part_regs.len() == 1 {
            self.code.set_last_reg(part_regs[0]);
            return Ok(TY_STR);
        }
        let dst = self.new_reg(TY_STR);
        {
            let (argv_off, argc) = self.pool_args(&(part_regs));
            self.emit(
                Op::CallNat {
                    nat: Nat::Concat,
                    recv: NOREG,
                    argv_off,
                    argc,
                    dst,
                },
                sp,
            );
        }
        Ok(TY_STR)
    }

    /// The accumulator form `s = f"{s}{..}"`: build the concat with `acc`
    /// (the accumulator's own register) as BOTH the first operand and the
    /// destination. `compile_expr` would otherwise copy the local into a
    /// fresh register, so the VM could never append in place and every step
    /// would copy the whole prefix — O(n^2) for a string built in a loop.
    /// With `dst == args[0]` the VM appends into the uniquely-owned cell
    /// (geometric growth, amortized O(1)). `parts[..skip]` is the
    /// accumulator; `parts[skip..]` are compiled normally.
    pub(crate) fn compile_fstr_into(
        &mut self,
        parts: &[FPartAst],
        skip: usize,
        acc: u16,
        _expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let mut part_regs = vec![acc];
        part_regs.extend(self.compile_fstr_parts(&parts[skip..], sp)?);
        {
            let (argv_off, argc) = self.pool_args(&(part_regs));
            self.emit(
                Op::CallNat {
                    nat: Nat::Concat,
                    recv: NOREG,
                    argv_off,
                    argc,
                    dst: acc,
                },
                sp,
            );
        }
        Ok(TY_STR)
    }

    /// If `value` is `f"{name}{rest..}"` — the accumulator's own name as the
    /// first hole — lower it into `acc` via `compile_fstr_into` and return
    /// `true`. Bails when the name reappears in a later part: it would alias
    /// the cell (defeating the in-place append), and a nested reassignment
    /// would change evaluation order.
    pub(crate) fn try_accumulate_fstr(
        &mut self,
        value: ExprRef,
        name: IdentId,
        acc: u16,
        sp: ModuleFileSpan,
    ) -> TcResult<bool> {
        let ExprRef::FStr(fsh) = value else {
            return Ok(false);
        };
        let parts = fsh.get(self.ast()).parts.clone();
        if parts.len() < 2 {
            return Ok(false);
        }
        let FPartAst::Hole(e0) = &parts[0] else {
            return Ok(false);
        };
        let ExprRef::Path(ph0) = *e0 else {
            return Ok(false);
        };
        let segs = ph0.get(self.ast()).segs.clone();
        if segs.len() != 1 || segs[0].name.ident != name || !segs[0].generics.is_empty() {
            return Ok(false);
        }
        for p in &parts[1..] {
            if let FPartAst::Hole(e) = p {
                let mut names = Vec::new();
                names.extend(capture::referenced_names(
                    self.pkg_scope,
                    self.module(),
                    self.names,
                    self.emit,
                    self.types,
                    self.build,
                    self.env.subst(),
                    *e,
                ));
                if names.contains(&name) {
                    return Ok(false);
                }
            }
        }
        self.compile_fstr_into(&parts, 1, acc, Some(TY_STR), sp)?;
        Ok(true)
    }

    /// Compile f-string parts into registers: a literal becomes a `str`
    /// constant, a hole its value (converted through `Nat::Str` unless it is
    /// already a `str`).
    fn compile_fstr_parts(&mut self, parts: &[FPartAst], sp: ModuleFileSpan) -> TcResult<Vec<u16>> {
        let mut part_regs: Vec<u16> = Vec::new();
        for p in parts {
            match p {
                FPartAst::Lit(s) => {
                    let k = self.konst(ConstVal::Str(s.clone()));
                    let reg = self.new_reg(TY_STR);
                    self.emit(
                        Op::Const {
                            dst: reg,
                            k: k as u32,
                        },
                        sp,
                    );
                    part_regs.push(reg);
                }
                FPartAst::Hole(e) => {
                    // the law: the hole never peels — `{p}` on a
                    // `?T` demands the assert (`f"{p!}"` formats the
                    // payload; the nil trap lands at the hole's own
                    // `!`, not inside the format)
                    let t = self.compile_expr(*e, None)?;
                    self.demand_assert(t, self.at_any(e.any()))?;
                    self.check_formattable(t, self.at_any(e.any()))?;
                    let src = self.code.last_reg();
                    if t == TY_STR {
                        // already a string: `Str` is a pure alias
                        // — skip the call and use the value directly.
                        part_regs.push(src);
                    } else {
                        let sreg = self.new_reg(TY_STR);
                        {
                            let (argv_off, argc) = self.pool_args(&[src]);
                            self.emit(
                                Op::CallNat {
                                    nat: Nat::Str,
                                    recv: NOREG,
                                    argv_off,
                                    argc,
                                    dst: sreg,
                                },
                                sp,
                            );
                        }
                        part_regs.push(sreg);
                    }
                }
            }
        }
        Ok(part_regs)
    }

    pub(crate) fn check_formattable(&mut self, ty: TypeId, sp: ModuleFileSpan) -> TcResult<()> {
        // the quiet-audit law: a poison interpolation already diagnosed
        // at its own failure — the formattable verdict stays silent
        if self.types.is_err(ty) {
            return Ok(());
        }
        // the check's placeholder world: formattability depends on the
        // concrete kind — defer to the instantiating compile
        if self.placeholder_mentions(ty) {
            return Ok(());
        }
        // Table: ints, floats, bool, char, string, enum
        match self.types.table().kind(ty) {
            TyKind::Prim(_) | TyKind::Str | TyKind::Enum { .. } => Ok(()),
            _ => {
                self.build.err(sp, format!(
                    "`{}` is not formattable inside f\"...\" — use `debug.str(x)` or a `to_string()` method",
                    self.types.name(ty)
                ));
                Err(())
            }
        }
    }
}
