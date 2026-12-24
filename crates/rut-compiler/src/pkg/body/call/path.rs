//! The bare-path call ladder: the local rung, the ambient constructors, the own-use and used-fn landings, and the static-question fold.

use crate::pkg::body::*;
use crate::pkg::state::TcResult;
use rut_ir::sym;

impl<'a, 'b, 'r> FnCompiler<'a, 'b, 'r> {
    /// The static type question's call-site fold (`builtin::ty::is_same_type`):
    /// both type arguments concrete → the call IS the answer — one
    /// `ConstRaw` of `same_ty`, the pruning tail re-marked (the if
    /// lowerings drop the dead arm per instantiation, exactly like the
    /// `==` fold's). `None` when the name is not the question or an
    /// argument is a template placeholder — an ordinary call rides the
    /// generic lane into the body (the template law: the body's `==`
    /// remaps its const rows per materialization, so the runtime
    /// compare answers per instantiation).
    pub(super) fn fold_is_same_type(
        &mut self,
        name: IdentId,
        generics: &[TyRef],
        sp: ModuleFileSpan,
    ) -> Option<TcResult<TypeId>> {
        if name != sym::IS_SAME_TYPE {
            return None;
        }
        if generics.len() != 2 {
            self.build
                .err(sp, "`is_same_type<T, U>()` takes two type arguments");
            return Some(Err(()));
        }
        let a = self.resolve_type_now(generics[0]);
        let b = self.resolve_type_now(generics[1]);
        // a placeholder side keeps the runtime compare (the
        // generic-body check compiles once against `#<param>` rows)
        if self.types.is_own_placeholder(a) || self.types.is_own_placeholder(b) {
            return None;
        }
        let bits = a == b;
        let dst = self.new_reg(TY_BOOL);
        self.emit(
            Op::ConstRaw {
                dst,
                bits: bits as u64,
            },
            sp,
        );
        self.mark_cond_fold(dst, bits);
        Some(Ok(TY_BOOL))
    }

    pub(crate) fn compile_path_call(
        &mut self,
        segs: Vec<PathSeg>,
        args: Vec<ExprRef>,
        expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        // the two-segment lane: the qualified call (`layout::mk(..)`)
        // rides first, then the static head form (`Type::member(..)`)
        if let Some(r) = self.compile_seged_path_call(&segs, &args, expected, sp)? {
            return Ok(r);
        }
        if segs.len() >= 3 {
            // `pkg::a::Type::member(..)` — the unified mod walk, then the
            // leaf or the static form on the walked module's type
            if let Some(r) = self.compile_qualified_call(
                &segs[..segs.len() - 1],
                segs[segs.len() - 1].name.ident,
                segs[segs.len() - 1].name,
                &segs[segs.len() - 1].generics,
                &args,
                expected,
                sp,
                self.name_at(segs[segs.len() - 1].name),
            ) {
                return r;
            }
            if self.pkg_scope.used_pkg_head(segs[0].name.ident) {
                self.package_head_error(&segs[..segs.len() - 1], segs[segs.len() - 1].name, sp);
                return Err(());
            }
            self.build.err(
                sp,
                format!(
                    "unknown call path `{}` — calls go through a module (`mod::fn(..)`) or a type (`Type::member(..)`)",
                    segs.iter().map(|s| self.spelling(s.name).to_string()).collect::<Vec<_>>().join("::")
                ),
            );
            return Err(());
        }
        let src_name = segs[0].name;
        let name = src_name.ident;
        let generics = segs[0].generics.clone();
        // THE LOCAL RUNG comes first (the layer law: local → file
        // scope → ambient, inner wins). The engine's prelude/native
        // spellings below are the AMBIENT layer — the fallback a file
        // scope shadows (`fn panic` binds its own, and the call is
        // the user's). A name the file declares can never be
        // use-bound here (the one-name law refuses that pairing), so
        // this rung reorders nothing else. Retired prelude spellings
        // (`assert`, `print`, `i32(x)`, …) are ordinary identifiers:
        // they fall to the resolution miss at the bottom and
        // diagnose as the unknown names they are.
        if self.pkg_scope.fn_is_here(self.module(), name) {
            // a local bodyless intrinsic fn (the engine package's own
            // source calling its engine rows, e.g. `builtin::reflect`)
            // lowers from the table/host lane — never the bodyless stub.
            let local_intrinsic = self.pkg_scope.fn_nodes_iter().any(|(n, h)| {
                n.id == name
                    && h.get(self.pkg_scope.files()).linkage() == rut_ast::Linkage::Intrinsic
            });
            if local_intrinsic {
                if let Some(r) = self.lower_intrinsic_free(name, &args, sp) {
                    return r;
                }
            }
            return self.compile_free_fn_call(src_name, generics, args, expected, sp);
        }
        // the static type question's fold rides FIRST: the bare
        // spelling answers at the site when both arguments are
        // concrete; a placeholder falls through to the ordinary
        // generic call into the body
        if let Some(r) = self.fold_is_same_type(name, &generics, sp) {
            return r;
        }
        // the ambient constructors: the engine's prelude/native
        // spellings (`opaque`, `unopaque`, `str`) answered at the call
        // site; `None` — an ordinary name rides the rungs below
        if let Some(r) = self.compile_ambient_call(name, &generics, &args, sp)? {
            return Ok(r);
        }
        // an own-package use binding (the intra-package import): the
        // name resolves through the TARGET module's fn — names are
        // package-unique, so the ordinary free-fn call lowers it, the
        // crossing predicate gating at the use site
        if let Some(target) = self.pkg_scope.own_use_target(self.module(), name) {
            if let Some(fnode) = self.pkg_scope.fn_in(target, name) {
                let from = self.module();
                let vis = fnode.get(self.pkg_scope.files()).vis();
                if !self.pkg_scope.vis_crosses(from, target, vis) {
                    self.build.err(
                        sp,
                        format!(
                            "`{}::{}` — {}",
                            self.pkg_scope.modules().key(target),
                            self.spelling(src_name),
                            self.pkg_scope
                                .vis_hint(self.spelling(src_name), from, target, vis)
                        ),
                    );
                    return Err(());
                }
                return self.compile_free_fn_call(src_name, generics, args, expected, sp);
            }
        }
        // used function: the ONE call lane (the compile law) — the
        // row's `(params, ret)` from the exports, the bodyless thunk
        // inst ensured, the args type-checked against the value
        // signature, one linked type id per declared type parameter
        // prepended, `Op::Call` at the thunk. A consumer call passes
        // the packed `(row_scope, local)`; the boot join binds it
        // through the thunk's `host`.
        if let Some(ef) = self.pkg_scope.find_foreign_fn(self.module(), name).cloned() {
            return self.compile_foreign_call(name, &ef, generics, args, expected, sp);
        }
        // a used GENERIC fn: the body
        // lives per argument list in the owner — infer the type
        // arguments against the placeholder signature, mint the mirror
        // instantiation, and ask the emitter for the body. Per-file key = the gate.
        if let Some(gf) = self
            .pkg_scope
            .find_foreign_generic_fn(self.module(), name)
            .cloned()
        {
            return self.compile_foreign_generic_fn_call(name, &gf, generics, args, expected, sp);
        }
        // builtin bytes type-call: `bytes(n)` zeroed
        if name == sym::BYTES {
            return self.compile_bytes_alloc(args, sp);
        }
        // the weak box's retired type-call spelling: construction is a
        // struct method now — `Weak.new(v)` (the Weak arm in
        // compile_static_call carries the semantics). The loud,
        // actionable diagnostic names the fix.
        if name == sym::WEAK {
            self.build.err(
                sp,
                "`Weak(v)` is not a function — construction is a struct method: `Weak::new(v)`",
            );
            return Err(());
        }
        // the local type-call spelling (`JsonI64(64)`) — REFUSED in the
        // CURRENT module: a struct has no call form (the newtype mint
        // died with the positional grammar, the v31 marker cut retired
        // `[constructor]`); construction is a struct method or a visible
        // record literal.
        if self.pkg_scope.data_in(self.module(), name).is_some() {
            self.build.err(sp, format!(
                "`{0}` is not callable — construct through a struct method (`{0}::new(..)`) or a record literal (`{0} {{ .. }}`) where every field is visible",
                self.spelling(src_name)
            ));
            return Err(());
        }
        // a used type's miss — a known name, a known fix: a braced
        // struct constructs through a struct method or a visible
        // record literal (no call form). An unknown name keeps the
        // ordinary miss below.
        // Per-file key = the gate.
        if self
            .pkg_scope
            .find_foreign_type(self.module(), name)
            .is_some()
        {
            self.build.err(sp, format!(
                "`{0}` is not callable — construct through a struct method (`{0}::new(..)`) or a record literal (`{0} {{ .. }}`) where every field is visible",
                self.spelling(src_name)
            ));
            return Err(());
        }
        let msg = self
            .pkg_scope
            .builtin_spelling_err(self.module(), src_name)
            .or_else(|| self.pkg_scope.not_in_prelude_scope(self.module(), src_name))
            .or_else(|| self.pkg_scope.use_elsewhere_hint(self.module(), src_name))
            .or_else(|| self.pkg_scope.unbound_hint(self.module(), src_name))
            .or_else(|| self.pkg_scope.elsewhere_hint(self.module(), src_name))
            .unwrap_or_else(|| format!("unknown function `{}`", self.spelling(src_name)));
        self.build.err(sp, msg);
        Err(())
    }

    /// The two-segment lane of the bare-path call ladder: the qualified
    /// call (`layout::mk(..)`) rides first — the head names a child mod
    /// of the current module or of an ancestor, and `None` from that
    /// walk falls to the static-call form (`Type::member(..)`) — the
    /// type/enum/namespace lane that always answers. `Ok(None)` — the
    /// path is not two segments; the caller's rungs carry on.
    fn compile_seged_path_call(
        &mut self,
        segs: &[PathSeg],
        args: &[ExprRef],
        expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<Option<TypeId>> {
        if segs.len() == 2 {
            // the qualified call (`layout::mk(..)`) rides FIRST: the
            // head names a child mod of the current module or of an
            // ancestor. `None` falls to the static-call form
            // (`Type::member(..)`) — the type/enum/namespace lane.
            if let Some(r) = self.compile_qualified_call(
                &segs[..1],
                segs[1].name.ident,
                segs[1].name,
                &segs[1].generics,
                args,
                expected,
                sp,
                self.name_at(segs[1].name),
            ) {
                return r.map(Some);
            }
            let base = segs[0].name.ident;
            let member = segs[1].name.ident;
            // a used package's name as the head: uses are the only
            // cross-package door — the diagnostic names the use fix
            if self.pkg_scope.used_pkg_head(segs[0].name.ident) {
                self.package_head_error(&segs[..1], segs[1].name, sp);
                return Err(());
            }
            // the static head is a bare type name: it resolves in the
            // current module (phase 3). A type of another module names
            // its qualified spelling.
            if let Some(home) = self.pkg_scope.type_home(base) {
                if home != self.module() {
                    let home_key = self.pkg_scope.modules().key(home);
                    let q = home_key.replace('/', "::");
                    let prefix = if q.is_empty() {
                        String::new()
                    } else {
                        format!("{q}::")
                    };
                    self.build.err(
                        sp,
                        format!(
                            "`{}` is declared in module `{home_key}` ({}) — bind it with `use {q}::{{ {} }}` (or qualify: `{}{}::{}`(..))",
                            self.spelling(segs[0].name),
                            self.pkg_scope.modules().display(home),
                            self.spelling(segs[0].name),
                            prefix,
                            self.spelling(segs[0].name),
                            self.spelling(segs[1].name),
                        ),
                    );
                    return Err(());
                }
            }
            // an in-scope TYPE PARAMETER as the static head (the
            // rut-json batch phase 1's sanctioned checker gap 2):
            // `T::decode(r)` — the trait's Self param spelled by name
            // (the no-self law). The body compiles per
            // instantiation, so the parameter names its substituted
            // concrete type here; the trait impl on THAT type answers.
            if segs[0].generics.is_empty() {
                if let Some(&concrete) = self
                    .env
                    .subst()
                    .iter()
                    .find(|(n, _)| n.id == base)
                    .map(|(_, t)| t)
                {
                    let ifaces = self.env.ifaces_of(base).map(<[u32]>::to_vec);
                    return self
                        .compile_bound_param_static_call(
                            concrete,
                            ifaces,
                            member,
                            segs[1].name,
                            args.to_vec(),
                            expected,
                            sp,
                        )
                        .map(Some);
                }
            }
            let base_generics = segs[0].generics.clone();
            let member_generics = segs[1].generics.clone();
            return self
                .compile_static_call(
                    base,
                    segs[0].name,
                    base_generics,
                    member,
                    segs[1].name,
                    member_generics,
                    args.to_vec(),
                    expected,
                    sp,
                    // each stage's miss at its own segment's name span
                    self.name_at(segs[0].name),
                    self.name_at(segs[1].name),
                )
                .map(Some);
        }
        Ok(None)
    }

    /// The ambient constructors of the bare-path call ladder: the
    /// engine's prelude/native spellings answered at the call site —
    /// `opaque(v)` the erasure box, `unopaque<T>(b)` the bad-cast
    /// recovery, `str(x)` the formatting native. `Ok(None)` — the name
    /// is none of the ambient spellings; the caller's rungs carry on.
    fn compile_ambient_call(
        &mut self,
        name: IdentId,
        generics: &[TyRef],
        args: &[ExprRef],
        sp: ModuleFileSpan,
    ) -> TcResult<Option<TypeId>> {
        match name {
            sym::OPAQUE => {
                // `opaque(v)`: the erasure box. The payload IS `v` —
                // a record/str/bytes binding shares its cell, a primitive
                // is copied, and a `?T` binding stores the nullable box
                // (the old `&v`-then-box shape, one spelling shorter).
                // An interface object seals too — the box records the
                // object's spelling (the reflect plan's seal amendment:
                // `Value::of(c: J)` rides this lane, and the typed
                // readers resolve the seal to the payload cell's exact
                // type; the old refusal died with the only exception it
                // kept, the engine-woven Future).
                if args.len() != 1 {
                    self.build.err(sp, "opaque(v) takes one value");
                    return Err(());
                }
                let t = self.compile_expr(args[0], None)?;
                let src = self.code.last_reg();
                let dst = self.new_reg(TY_OPAQUE);
                self.emit(
                    Op::Box {
                        dst,
                        val: src,
                        ty: t,
                    },
                    sp,
                );
                Ok(Some(TY_OPAQUE))
            }
            sym::UNOPAQUE => {
                // `unopaque<T>(b)`: the erasure box's inverse — the typed
                // recovery. Where `downcast<T>` is the checked `?T` (a
                // mismatch is `nil`), `unopaque<T>` is the bad-cast lane:
                // a box whose runtime type is not `T` traps `BadUnbox`
                // naming both types (`Op::Unbox` is the runtime half; the
                // compiler guards what it can know). The recovery is the
                // seal's EXACT inversion: a box sealed as an interface
                // object recovers by its own spelling (`unopaque<Shape>`
                // on a `Shape`-sealed box matches; the typed readers'
                // effective-type resolution is `get<T>`'s, not this
                // lane's). Every other mismatch is a runtime fact — the
                // box's content is erased statically.
                let (want_node, args) = match generics {
                    [g] => (*g, args),
                    _ => {
                        self.build.err(sp, "unopaque<T>(b) takes one explicit type argument and one `opaque` value");
                        return Err(());
                    }
                };
                if args.len() != 1 {
                    self.build.err(
                        sp,
                        "unopaque<T>(b) takes one explicit type argument and one `opaque` value",
                    );
                    return Err(());
                }
                let want = self.resolve_type_now(want_node);
                let t = self.compile_expr(args[0], Some(TY_OPAQUE))?;
                if t != TY_OPAQUE && !self.placeholder_mentions(t) {
                    self.build.err(sp, "unopaque takes an `opaque` box");
                    return Err(());
                }
                let o = self.code.last_reg();
                let dst = self.new_reg(want);
                self.emit(
                    Op::Unbox {
                        dst,
                        box_: o,
                        ty: want,
                    },
                    sp,
                );
                Ok(Some(want))
            }
            sym::STR => {
                if args.len() != 1 {
                    self.build.err(sp, "str(x) takes one argument");
                    return Err(());
                }
                let t = self.compile_expr(args[0], None)?;
                self.check_formattable(t, self.at_any(args[0].any()))?;
                let src = self.code.last_reg();
                let dst = self.new_reg(TY_STR);
                {
                    let (argv_off, argc) = self.pool_args(&[src]);
                    self.emit(
                        Op::CallNat {
                            nat: Nat::Str,
                            recv: NOREG,
                            argv_off,
                            argc,
                            dst,
                        },
                        sp,
                    );
                }
                Ok(Some(TY_STR))
            }
            _ => Ok(None),
        }
    }

    /// The LOCAL host row as the foreign-call row (the compile law's
    /// own-package arm): the row lowers through
    /// [`crate::host::row_of`] — the one row-lowering every lane
    /// shares — the wire signature registers in the scope's `host_sig`
    /// (idempotent beside the unit lay), the bodyless thunk inst
    /// ensures (the SAME key the lay used — one fid), and the
    /// `ForeignFn` carries the local fid so the call emits `Op::Call`
    /// at the unit-local thunk. A call from another module of the
    /// owning package rides this lane through the own-use free-fn
    /// route.
    pub(crate) fn local_host_as_foreign(
        &mut self,
        name: IdentId,
        node: InFile<Handle<FnNode>>,
        _sp: ModuleFileSpan,
    ) -> TcResult<crate::pkg::scope::ForeignFn> {
        // the row's module is the declaring item's node's segments
        // (`ModuleTree::segments` — empty at the root, the unit lay's
        // same attribution)
        let module = self.pkg_scope.mod_of(node.span(self.pkg_scope.files()));
        let segments = self.pkg_scope.modules().segments(module);
        let row = match crate::host::row_of(
            self.pkg_scope.files(),
            node.file,
            self.pkg_scope.files().ast(node.file),
            &segments,
            node.value,
        ) {
            Ok(r) => r,
            Err((rsp, msg)) => {
                self.build.err(rsp, msg);
                return Err(());
            }
        };
        // the routed node IS the called name (the caller found it by
        // name) — the row's own name answers it
        let node_name = node.get(self.pkg_scope.files()).name;
        debug_assert_eq!(node_name.ident, name, "the routed node names the call");
        debug_assert_eq!(
            row.name,
            // the row's own name, spelled against ITS file's text
            self.pkg_scope
                .files()
                .text(InFile::new(node.file, node_name.span))
        );
        // the registration spelling: the bare half of this unit's
        // package key prefixes the row's own path-qualified name
        let full = row.full_name(self.pkg_scope.own_spec().pkg());
        let id = crate::pkg::state::intern(self.names, &full);
        // the row resolves ONCE per lane here too — idempotent
        // interning (L5c): the unit lay resolved the same shapes
        // already, so these land on the same rows
        let sig = self
            .build
            .host_sig(&full)
            .expect("the lay resolved every declared host row's shape");
        let fid = crate::pkg::mono::ensure_inst(
            self.pkg_scope,
            self.types,
            self.build,
            crate::pkg::state::Inst {
                key: crate::pkg::state::FnKey::HostThunk(rut_ir::Name::new(id, full.clone())),
                subst: vec![],
                iface_origins: vec![],
            },
        );
        Ok(crate::pkg::scope::ForeignFn {
            // the row's own name, spelled against ITS file's text (the
            // decl may live in another module than this call)
            name: rut_ir::Name::new(
                node_name.ident,
                self.pkg_scope
                    .files()
                    .text(InFile::new(node.file, node_name.span)),
            ),
            func: fid,
            // the checker-facing signature is the VALUE parameters:
            // the leading `u32` per declared type parameter is the
            // compiler's own lane (the call site prepends the ids)
            params: sig.0[row.type_params..].to_vec(),
            ret: sig.1,
            is_async: row.is_async,
            host: Some(full),
            type_params: row.type_params as u32,
            is_intrinsic: false,
        })
    }

    /// The qualified CALL (`layout::column(..)`, two segments): the
    /// head names a child `mod` of the current module or of an
    /// ancestor; the leaf is that module's fn (the ordinary free-fn
    /// call),
    /// gated by the crossing predicate. `None` = the head is not a
    /// module — the caller's static-call form carries on.
    /// The cross-package head's refusal (positions, phase 3): a used
    /// package's name may head neither a value nor a type position —
    /// uses are the only cross-package door, and the diagnostic spells
    /// the exact `use` that opens it. `segs` is the receiver chain,
    /// `leaf` the trailing name (the method's, or the path's last).
    pub(crate) fn package_head_error(
        &mut self,
        segs: &[PathSeg],
        leaf: rut_ast::Name,
        sp: ModuleFileSpan,
    ) {
        let mut fix = String::new();
        for s in segs {
            fix.push_str(self.spelling(s.name));
            fix.push_str("::");
        }
        self.build.err(
            sp,
            format!(
                "`{}` is a package, not a module — uses are the only cross-package door: `use {}{{ {} }}` first",
                self.spelling(segs[0].name),
                fix,
                self.spelling(leaf)
            ),
        );
    }
}
