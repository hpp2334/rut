//! The bare-path call ladder: the local rung, the ambient constructors, the own-import and imported-function landings, and the static-question fold.

use crate::pkg::body::*;
use crate::pkg::state::TcResult;
use rut_ir::sym;

impl<'a, 'b> FnCompiler<'a, 'b> {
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
            self.compile
                .build
                .err(sp, "`is_same_type<T, U>()` takes two type arguments");
            return Some(Err(()));
        }
        let a = self.resolve_type_now(generics[0]);
        let b = self.resolve_type_now(generics[1]);
        // a placeholder side keeps the runtime compare (the
        // generic-body check compiles once against `#<param>` rows)
        if self.compile.types.is_own_placeholder(a) || self.compile.types.is_own_placeholder(b) {
            return None;
        }
        let bits = a == b;
        self.note_builtin_target(name);
        self.recorder.note_folded_bool(bits);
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
            // `pkg::a::Type::member(..)` — the unified namespace walk, then the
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
            // a package's name as the head: packages are imported,
            // never spelled as heads — the S7 refusal names the fix
            if let Some(msg) = self
                .compile
                .scope
                .pkg_head_refusal(self.module(), segs[0].name)
            {
                self.compile.build.err(sp, msg);
                return Err(());
            }
            self.compile.build.err(
                sp,
                format!(
                    "unknown call path `{}` — calls go through a namespace (`ns::function(..)`) or a type (`Type::member(..)`)",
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
        // import-bound here (the one-name law refuses that pairing), so
        // this rung reorders nothing else. Retired prelude spellings
        // (`assert`, `print`, `i32(x)`, …) are ordinary identifiers:
        // they fall to the resolution miss at the bottom and
        // diagnose as the unknown names they are.
        if self.compile.scope.fn_is_here(self.module(), name) {
            // a local bodyless intrinsic fn (the engine package's own
            // source calling its engine rows, e.g. `builtin::reflect`)
            // lowers from the table/host lane — never the bodyless stub.
            let local_intrinsic = self
                .compile
                .build
                .fn_in(&self.compile.scope, self.module(), name)
                .is_some_and(|h| {
                    h.get(self.compile.scope.files()).linkage() == rut_ast::Linkage::Intrinsic
                });
            if local_intrinsic {
                if let Some(r) = self.lower_intrinsic_free(name, &generics, &args, sp) {
                    return r;
                }
            }
            return self.compile_free_fn_call(
                self.module(),
                src_name,
                generics,
                args,
                expected,
                sp,
            );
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
        // an own-package import binding (the intra-package import):
        // the name resolves through the TARGET module's function —
        // names are package-unique, so the ordinary free-function call
        // lowers it, the crossing predicate gating at the import site
        if let Some(target) = self.compile.scope.own_import_target(self.module(), name) {
            if let Some(fnode) = self.compile.build.fn_in(&self.compile.scope, target, name) {
                let from = self.module();
                let vis = fnode.get(self.compile.scope.files()).vis();
                if !self.compile.scope.vis_crosses(from, target, vis) {
                    self.compile.build.err(
                        sp,
                        format!(
                            "`{}::{}` — {}",
                            self.compile.scope.modules().name(target),
                            self.spelling(src_name),
                            self.compile
                                .scope
                                .vis_hint(self.spelling(src_name), from, target, vis)
                        ),
                    );
                    return Err(());
                }
                return self.compile_free_fn_call(target, src_name, generics, args, expected, sp);
            }
        }
        // imported function: the ONE call lane (the compile law) — the
        // row's `(params, ret)` from the exports, the bodyless thunk
        // inst ensured, the args type-checked against the value
        // signature, one linked type id per declared type parameter
        // prepended, `Call` at the thunk. A consumer call passes
        // the packed `(row_scope, local)`; the boot join binds it
        // through the thunk's `host`.
        if let Some(ef) = self
            .compile
            .scope
            .find_foreign_fn(self.module(), name)
            .cloned()
        {
            return self.compile_foreign_call(name, &ef, generics, args, expected, sp);
        }
        // an imported GENERIC function: the body
        // lives per argument list in the owner — infer the type
        // arguments against the placeholder signature, mint the mirror
        // instantiation, and ask the emitter for the body. Per-file key = the gate.
        // A generic INTRINSIC (the launcher's `completer`) lowers from
        // the compiler's table instead — the mirror lane below never
        // sees it.
        if let Some(gf) = self
            .compile
            .scope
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
            self.compile.build.err(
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
        if self
            .compile
            .build
            .data_in(&self.compile.scope, self.module(), name)
            .is_some()
        {
            self.compile.build.err(sp, format!(
                "`{0}` is not callable — construct through a struct method (`{0}::new(..)`) or a record literal (`{0} {{ .. }}`) where every field is visible",
                self.spelling(src_name)
            ));
            return Err(());
        }
        // an imported type's miss — a known name, a known fix: a braced
        // struct constructs through a struct method or a visible
        // record literal (no call form). An unknown name keeps the
        // ordinary miss below.
        // Per-file key = the gate.
        if self
            .compile
            .scope
            .find_foreign_type(self.module(), name)
            .is_some()
        {
            self.compile.build.err(sp, format!(
                "`{0}` is not callable — construct through a struct method (`{0}::new(..)`) or a record literal (`{0} {{ .. }}`) where every field is visible",
                self.spelling(src_name)
            ));
            return Err(());
        }
        let msg = self
            .compile
            .scope
            .builtin_spelling_err(self.module(), src_name)
            .or_else(|| {
                self.compile
                    .scope
                    .not_in_prelude_scope(self.module(), src_name)
            })
            .or_else(|| {
                self.compile
                    .scope
                    .use_elsewhere_hint(self.module(), src_name)
            })
            .or_else(|| {
                self.compile
                    .scope
                    .unbound_hint(self.module(), src_name, &self.compile.inputs)
            })
            .or_else(|| self.compile.scope.elsewhere_hint(self.module(), src_name))
            .unwrap_or_else(|| format!("unknown function `{}`", self.spelling(src_name)));
        self.compile.build.err(sp, msg);
        Err(())
    }

    /// The two-segment lane of the bare-path call ladder: the qualified
    /// call (`layout::mk(..)`) rides first — the head names a namespace child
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
            // head names a namespace child of the current module or of an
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
            // a package's name as the head: packages are imported,
            // never spelled as heads — the S7 refusal names the fix
            if let Some(msg) = self
                .compile
                .scope
                .pkg_head_refusal(self.module(), segs[0].name)
            {
                self.compile.build.err(sp, msg);
                return Err(());
            }
            // the static head is a bare type name: it resolves in the
            // current file (phase 3). A type of another file names its
            // import fix.
            if let Some(home) = self.compile.scope.type_home(base) {
                if home != self.module() {
                    let home_key = self.compile.scope.modules().name(home);
                    let spec = if home_key.is_empty() {
                        "@".to_string()
                    } else {
                        format!("@/{home_key}")
                    };
                    self.compile.build.err(
                        sp,
                        format!(
                            "`{}` is declared in `{}` ({}) — import it: `import {{ {} }} from \"{spec}\"`",
                            self.spelling(segs[0].name),
                            self.compile.scope.modules().module_path(home),
                            home_key,
                            self.spelling(segs[0].name),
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
                // type; the old compile-time refusal died with the
                // retired async crossing it once guarded).
                if args.len() != 1 {
                    self.compile.build.err(sp, "opaque(v) takes one value");
                    return Err(());
                }
                let _t = self.compile_expr(args[0], None)?;
                self.note_builtin_target(sym::OPAQUE);
                Ok(Some(TY_OPAQUE))
            }
            sym::UNOPAQUE => {
                // `unopaque<T>(b)`: the erasure box's inverse — the typed
                // recovery. Where `downcast<T>` is the checked `?T` (a
                // mismatch is `nil`), `unopaque<T>` is the bad-cast lane:
                // a box whose runtime type is not `T` traps `BadUnbox`
                // naming both types (`Unbox` is the runtime half; the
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
                        self.compile.build.err(sp, "unopaque<T>(b) takes one explicit type argument and one `opaque` value");
                        return Err(());
                    }
                };
                if args.len() != 1 {
                    self.compile.build.err(
                        sp,
                        "unopaque<T>(b) takes one explicit type argument and one `opaque` value",
                    );
                    return Err(());
                }
                let want = self.resolve_type_now(want_node);
                let t = self.compile_expr(args[0], Some(TY_OPAQUE))?;
                if t != TY_OPAQUE && !self.placeholder_mentions(t) {
                    self.compile.build.err(sp, "unopaque takes an `opaque` box");
                    return Err(());
                }
                self.note_builtin_target(sym::UNOPAQUE);
                Ok(Some(want))
            }
            sym::STR => {
                if args.len() != 1 {
                    self.compile.build.err(sp, "str(x) takes one argument");
                    return Err(());
                }
                let _t = self.compile_expr(args[0], None)?;
                self.check_formattable(_t, self.at_any(args[0].any()))?;
                self.note_builtin_target(sym::STR);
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
    /// `ForeignFn` carries the local fid so the call emits `Call`
    /// at the unit-local thunk. A call from another module of the
    /// owning package rides this lane through the own-import free-function
    /// route.
    pub(crate) fn local_host_as_foreign(
        &mut self,
        name: IdentId,
        node: InFile<Handle<FnNode>>,
        _sp: ModuleFileSpan,
    ) -> TcResult<crate::pkg::scope::ForeignFn> {
        // the row's module is the declaring item's node's name segments
        // (`ModuleTree::name` split on `/` — empty at the root, the
        // unit lay's same attribution)
        let module = self
            .compile
            .scope
            .mod_of(node.span(self.compile.scope.files()));
        let segments: Vec<String> = self
            .compile
            .scope
            .modules()
            .name(module)
            .split('/')
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect();
        let row = match crate::host::row_of(
            self.compile.scope.files(),
            node.file,
            self.compile.scope.files().ast(node.file),
            &segments,
            node.value,
        ) {
            Ok(r) => r,
            Err((rsp, msg)) => {
                self.compile.build.err(rsp, msg);
                return Err(());
            }
        };
        // the routed node IS the called name (the caller found it by
        // name) — the row's own name answers it
        let node_name = node.get(self.compile.scope.files()).name;
        debug_assert_eq!(node_name.ident, name, "the routed node names the call");
        debug_assert_eq!(
            row.name,
            // the row's own name, spelled against ITS file's text
            self.compile
                .scope
                .files()
                .text(InFile::new(node.file, node_name.span))
        );
        // the registration spelling: the bare half of this unit's
        // package key prefixes the row's own path-qualified name
        let full = row.full_name(self.compile.scope.own_spec().pkg());
        let id = crate::pkg::state::intern(&mut self.compile.names, &full);
        // the row resolves ONCE per lane here too — idempotent
        // interning (L5c): the unit lay resolved the same shapes
        // already, so these land on the same rows
        let sig = self
            .compile
            .build
            .host_sig(&full)
            .expect("the lay resolved every declared host row's shape");
        let _ = id;
        let key = crate::keyed::BodyKey::Node {
            node: self.compile.scope.node_key(node.file, node.value.any()),
            type_args: Vec::new(),
        };
        let fid = self.compile.build.body_slot(key).0;
        Ok(crate::pkg::scope::ForeignFn {
            // the row's own name, spelled against ITS file's text (the
            // decl may live in another module than this call)
            name: rut_ir::Name::new(
                node_name.ident,
                self.compile
                    .scope
                    .files()
                    .text(InFile::new(node.file, node_name.span)),
            ),
            func: fid,
            // the checker-facing signature is the VALUE parameters:
            // the leading `u32` per declared type parameter is the
            // compiler's own lane (the call site prepends the ids)
            params: sig.0[row.type_params..].to_vec(),
            ret: sig.1,
            host: Some(full),
            type_params: row.type_params as u32,
            is_intrinsic: false,
            decl: Some(self.compile.scope.node_key(node.file, node.value.any())),
        })
    }
}
