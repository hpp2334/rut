//! The capture law's two AST walks beside each other: the fn-level pre-pass (assigned/captured) and the creation-site scan (referenced names).

use super::*;

/// One capture of a lambda: the binding's `(name, value type, is_const)`,
/// plus the capture law's
/// by-cell marker — `cell` is `Some(record type)` for a PROMOTED
/// binding, in which case the closure's parameter carries the shared
/// one-field cell's handle and the body reads/writes through it; the
/// FuncCode param list spells the CELL type (so `MakeClosure` retains
/// the cell), while `ty` stays the value type the body is typed
/// against. `origins` is the captured binding's origin set (origin
/// counting): an interface-typed capture whose source local pins
/// concrete origins carries them into the closure body, so the body's
/// boxed passes re-bind through the same proof the enclosing frame
/// had (the write slot is at most a pair — empty = untracked).
#[derive(Clone, Debug)]
pub(crate) struct Capture {
    pub(crate) name: rut_ir::Name,
    pub(crate) ty: TypeId,
    pub(crate) is_const: bool,
    pub(crate) cell: Option<TypeId>,
    pub(crate) origins: Vec<TypeId>,
}

/// The capture law's fn-level state (BC2): the pre-pass sets and the
/// capture-cell mint's counter.
///
/// The fn-level pre-pass (names only; types resolve during the fused
/// walk):
/// - `assigned`: names that are the single-segment LHS of any
///   `Assign` (plain + compound) anywhere in the fn body, plus
///   every `for..of` loop variable (the element store in the
///   expansion IS an assignment — the sugar law).
/// - `captured`: names referenced inside any lambda body or `for..of`
///   body (a flat over-approximation — shadowing only over-promotes,
///   which costs a cell and stays correct).
///
/// A binding promotes iff `captured ∩ assigned ∩ is_ref(ty)`, tested
/// at `bind_local` where the type is resolved.
pub(crate) struct Captures {
    assigned: std::collections::HashSet<IdentId>,
    captured: std::collections::HashSet<IdentId>,
    /// disambiguator for the hidden capture-cell record names
    cell_counter: u32,
}

impl Captures {
    pub(crate) fn new() -> Captures {
        Captures {
            assigned: std::collections::HashSet::new(),
            captured: std::collections::HashSet::new(),
            cell_counter: 0,
        }
    }

    /// The fn-level pre-pass behind the capture law: one walk over the
    /// fn body collecting NAMES only (types resolve during the fused
    /// walk, so promotion tests `is_ref` at `bind_local`).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn pre_pass(
        &mut self,
        scope: &PkgScope,
        m: ModuleId,
        names: &mut Interner,
        emit: &mut Emitter<'_>,
        types: &mut Types,
        build: &mut Build,
        subst: &[(rut_ir::Name, TypeId)],
        body: ExprRef,
    ) {
        let mut assigned = std::collections::HashSet::new();
        let mut captured = std::collections::HashSet::new();
        walk_capture_law_expr(
            scope,
            m,
            names,
            emit,
            types,
            build,
            subst,
            body,
            false,
            &mut assigned,
            &mut captured,
        );
        self.assigned = assigned;
        self.captured = captured;
    }

    /// `name` is referenced inside a closure site — the capture law's
    /// capture half of the promotion test.
    pub(crate) fn is_captured(&self, name: IdentId) -> bool {
        self.captured.contains(&name)
    }

    /// The promotion predicate's ONE home (BC7): a binding promotes
    /// iff `captured ∩ assigned ∩ is_ref(ty)`. `self` never promotes
    /// (the Slice accessor inlining reads the receiver register raw,
    /// and a reassigned `self` has no cross-frame observer worth the
    /// risk). Types resolve during the fused walk, so the test runs
    /// where the type is in hand (`bind_local`, `promote_param`).
    pub(crate) fn promotes(&self, types: &Types, name: IdentId, ty: TypeId) -> bool {
        name != sym::SELF
            && self.captured.contains(&name)
            && self.assigned.contains(&name)
            && types.table().is_ref(ty)
    }

    /// The capture cell's mint (BC7 — the recipe's ONE home): a hidden
    /// one-field record whose field carries the binding's value type;
    /// `#cell@<name>@<n>` disambiguates the row names.
    pub(crate) fn mint_cell(
        &mut self,
        types: &mut Types,
        field: rut_ir::Name,
        ty: TypeId,
    ) -> TypeId {
        let cname = rut_ir::Name::new(
            rut_ir::sym::CELL,
            format!("#cell@{}@{}", field.text, self.cell_counter),
        );
        self.cell_counter += 1;
        let field_name = field.clone();
        types.push_row(RutType {
            name: cname,
            inst: None,
            kind: TyKind::Struct {
                fields: vec![FieldInfo {
                    name: field_name,
                    ty,
                    vis: FieldVis::Pub,
                    is_const: false,
                }],
            },
        })
    }
}

/// The creation site's scan: every name a lambda or async-block body
/// references. A pure walk over the body's AST — its one env read is
/// the record-literal key question, which trial-resolves under
/// `subst` (diagnostics rolled back).
#[allow(clippy::too_many_arguments)] // the interner and emitter doors are plumbing, not an API to nest
pub(crate) fn referenced_names(
    scope: &PkgScope,
    m: ModuleId,
    names: &mut Interner,
    emit: &mut Emitter<'_>,
    types: &mut Types,
    build: &mut Build,
    subst: &[(rut_ir::Name, TypeId)],
    body: ExprRef,
) -> Vec<IdentId> {
    let mut out = Vec::new();
    scan_names_expr(scope, m, names, emit, types, build, subst, body, &mut out);
    out
}

#[allow(clippy::too_many_arguments)] // the arity IS the pass's shape — plumbing, not an API to nest
fn walk_capture_law_stmt(
    scope: &PkgScope,
    m: ModuleId,
    names: &mut Interner,
    emit: &mut Emitter<'_>,
    types: &mut Types,
    build: &mut Build,
    subst: &[(rut_ir::Name, TypeId)],
    s: StmtRef,
    inside: bool,
    assigned: &mut std::collections::HashSet<IdentId>,
    captured: &mut std::collections::HashSet<IdentId>,
) {
    if assigned.len() + captured.len() > 8192 {
        return;
    }
    match s {
        StmtRef::Let(h) => walk_capture_law_expr(
            scope,
            m,
            names,
            emit,
            types,
            build,
            subst,
            h.get(scope.ast(m)).init,
            inside,
            assigned,
            captured,
        ),
        StmtRef::If(h) => {
            let n = h.get(scope.ast(m));
            walk_capture_law_expr(
                scope, m, names, emit, types, build, subst, n.cond, inside, assigned, captured,
            );
            walk_capture_law_block(
                scope, m, names, emit, types, build, subst, n.then, inside, assigned, captured,
            );
            if let Some(e) = n.els {
                match e {
                    ElseBranch::If(ih) => walk_capture_law_stmt(
                        scope,
                        m,
                        names,
                        emit,
                        types,
                        build,
                        subst,
                        StmtRef::If(ih),
                        inside,
                        assigned,
                        captured,
                    ),
                    ElseBranch::Block(bh) => walk_capture_law_block(
                        scope, m, names, emit, types, build, subst, bh, inside, assigned, captured,
                    ),
                }
            }
        }
        StmtRef::While(h) => {
            let n = h.get(scope.ast(m));
            walk_capture_law_expr(
                scope, m, names, emit, types, build, subst, n.cond, inside, assigned, captured,
            );
            walk_capture_law_block(
                scope, m, names, emit, types, build, subst, n.body, inside, assigned, captured,
            );
        }
        StmtRef::ForOf(h) => {
            let n = h.get(scope.ast(m));
            // the loop var is ONE variable reassigned per iteration
            // (the sugar law) — the element store counts as an
            // assignment in BOTH frames
            assigned.insert(n.var.ident);
            walk_capture_law_expr(
                scope, m, names, emit, types, build, subst, n.iter, inside, assigned, captured,
            );
            walk_capture_law_block(
                scope, m, names, emit, types, build, subst, n.body, true, assigned, captured,
            );
        }
        StmtRef::ForC(h) => {
            let n = h.get(scope.ast(m));
            walk_capture_law_expr(
                scope, m, names, emit, types, build, subst, n.init, inside, assigned, captured,
            );
            walk_capture_law_expr(
                scope, m, names, emit, types, build, subst, n.cond, inside, assigned, captured,
            );
            walk_capture_law_expr(
                scope, m, names, emit, types, build, subst, n.update, inside, assigned, captured,
            );
            walk_capture_law_block(
                scope, m, names, emit, types, build, subst, n.body, inside, assigned, captured,
            );
        }
        StmtRef::Return(h) => {
            if let Some(v) = h.get(scope.ast(m)).value {
                walk_capture_law_expr(
                    scope, m, names, emit, types, build, subst, v, inside, assigned, captured,
                );
            }
        }
        StmtRef::When(h) => {
            let n = h.get(scope.ast(m));
            walk_capture_law_expr(
                scope, m, names, emit, types, build, subst, n.scrut, inside, assigned, captured,
            );
            for a in n.arms.clone() {
                walk_capture_law_arm(
                    scope, m, names, emit, types, build, subst, a, inside, assigned, captured,
                );
            }
        }
        StmtRef::Expr(e) => walk_capture_law_expr(
            scope, m, names, emit, types, build, subst, e, inside, assigned, captured,
        ),
        StmtRef::Break(_) | StmtRef::Continue(_) | StmtRef::Error(_) => {}
    }
}

#[allow(clippy::too_many_arguments)] // the arity IS the pass's shape — plumbing, not an API to nest
fn walk_capture_law_expr(
    scope: &PkgScope,
    m: ModuleId,
    names: &mut Interner,
    emit: &mut Emitter<'_>,
    types: &mut Types,
    build: &mut Build,
    subst: &[(rut_ir::Name, TypeId)],
    node: ExprRef,
    inside: bool,
    assigned: &mut std::collections::HashSet<IdentId>,
    captured: &mut std::collections::HashSet<IdentId>,
) {
    if assigned.len() + captured.len() > 8192 {
        return;
    }
    match node {
        ExprRef::Block(bh) => walk_capture_law_block(
            scope, m, names, emit, types, build, subst, bh, inside, assigned, captured,
        ),
        // the async block descends with the SAME `inside` law: its
        // reads are the enclosing fn's captures (the mint reads the
        // values at the site); the lambda's own law is the stricter
        // `true` arm and does not apply — the block frame is minted,
        // never deferred
        ExprRef::AsyncBlock(h) => walk_capture_law_block(
            scope,
            m,
            names,
            emit,
            types,
            build,
            subst,
            h.get(scope.ast(m)).body,
            inside,
            assigned,
            captured,
        ),
        ExprRef::Path(ph) => {
            let segs = &ph.get(scope.ast(m)).segs;
            if inside && !segs.is_empty() {
                captured.insert(segs[0].name.ident);
            }
        }
        ExprRef::Self_(h) => {
            // the receiver captures exactly as the `self` path head did
            if inside {
                captured.insert(if h.get(scope.ast(m)).is_ty {
                    sym::SELF_TY
                } else {
                    sym::SELF
                });
            }
        }
        ExprRef::Lit(_) | ExprRef::Error(_) => {}
        ExprRef::Call(h) => {
            let n = h.get(scope.ast(m));
            walk_capture_law_expr(
                scope, m, names, emit, types, build, subst, n.callee, inside, assigned, captured,
            );
            for a in n.args.clone() {
                walk_capture_law_expr(
                    scope, m, names, emit, types, build, subst, a, inside, assigned, captured,
                );
            }
        }
        ExprRef::Method(h) => {
            let n = h.get(scope.ast(m));
            walk_capture_law_expr(
                scope, m, names, emit, types, build, subst, n.recv, inside, assigned, captured,
            );
            for a in n.args.clone() {
                walk_capture_law_expr(
                    scope, m, names, emit, types, build, subst, a, inside, assigned, captured,
                );
            }
        }
        ExprRef::Field(h) => walk_capture_law_expr(
            scope,
            m,
            names,
            emit,
            types,
            build,
            subst,
            h.get(scope.ast(m)).recv,
            inside,
            assigned,
            captured,
        ),
        ExprRef::Index(h) => {
            let n = h.get(scope.ast(m));
            walk_capture_law_expr(
                scope, m, names, emit, types, build, subst, n.recv, inside, assigned, captured,
            );
            walk_capture_law_expr(
                scope, m, names, emit, types, build, subst, n.idx, inside, assigned, captured,
            );
        }
        ExprRef::Unary(h) => walk_capture_law_expr(
            scope,
            m,
            names,
            emit,
            types,
            build,
            subst,
            h.get(scope.ast(m)).expr,
            inside,
            assigned,
            captured,
        ),
        ExprRef::Binary(h) => {
            let n = h.get(scope.ast(m));
            walk_capture_law_expr(
                scope, m, names, emit, types, build, subst, n.lhs, inside, assigned, captured,
            );
            walk_capture_law_expr(
                scope, m, names, emit, types, build, subst, n.rhs, inside, assigned, captured,
            );
        }
        ExprRef::Assign(h) => {
            let n = h.get(scope.ast(m));
            // the single-segment LHS names an assignment; compound
            // forms (`+=` and kin) count too. A multi-segment or
            // field/index target mutates THROUGH the head — not an
            // assignment OF the binding (the shared handle already
            // crosses).
            if let ExprRef::Path(ph) = n.target {
                if ph.get(scope.ast(m)).segs.len() == 1 {
                    assigned.insert(ph.get(scope.ast(m)).segs[0].name.ident);
                }
            }
            walk_capture_law_expr(
                scope, m, names, emit, types, build, subst, n.target, inside, assigned, captured,
            );
            walk_capture_law_expr(
                scope, m, names, emit, types, build, subst, n.value, inside, assigned, captured,
            );
        }
        ExprRef::Lambda(h) => walk_capture_law_expr(
            scope,
            m,
            names,
            emit,
            types,
            build,
            subst,
            h.get(scope.ast(m)).body,
            true,
            assigned,
            captured,
        ),
        ExprRef::Await(h) => walk_capture_law_expr(
            scope,
            m,
            names,
            emit,
            types,
            build,
            subst,
            h.get(scope.ast(m)).expr,
            inside,
            assigned,
            captured,
        ),
        ExprRef::Assert(h) => walk_capture_law_expr(
            scope,
            m,
            names,
            emit,
            types,
            build,
            subst,
            h.get(scope.ast(m)).expr,
            inside,
            assigned,
            captured,
        ),
        ExprRef::Cast(h) => walk_capture_law_expr(
            scope,
            m,
            names,
            emit,
            types,
            build,
            subst,
            h.get(scope.ast(m)).expr,
            inside,
            assigned,
            captured,
        ),
        // the type operand names no value
        ExprRef::Typeid(_) => {}
        ExprRef::FStr(h) => {
            for p in h.get(scope.ast(m)).parts.clone() {
                if let FPartAst::Hole(e) = p {
                    walk_capture_law_expr(
                        scope, m, names, emit, types, build, subst, e, inside, assigned, captured,
                    );
                }
            }
        }
        ExprRef::Record(h) => {
            let (ty, fields) = {
                let n = h.get(scope.ast(m));
                (n.ty, n.fields.clone())
            };
            let key_is_value = super::record::record_lit_key_is_value(
                scope, m, names, emit, types, build, subst, ty,
            );
            for fi in fields {
                if key_is_value || fi.field.is_none() {
                    walk_capture_law_expr(
                        scope, m, names, emit, types, build, subst, fi.key, inside, assigned,
                        captured,
                    );
                }
                walk_capture_law_expr(
                    scope, m, names, emit, types, build, subst, fi.value, inside, assigned,
                    captured,
                );
            }
        }
        ExprRef::ArrayLit(h) => {
            for e in h.get(scope.ast(m)).elems.clone() {
                walk_capture_law_expr(
                    scope, m, names, emit, types, build, subst, e, inside, assigned, captured,
                );
            }
        }
        ExprRef::ArrayRepeat(h) => {
            let n = h.get(scope.ast(m));
            walk_capture_law_expr(
                scope, m, names, emit, types, build, subst, n.value, inside, assigned, captured,
            );
            walk_capture_law_expr(
                scope, m, names, emit, types, build, subst, n.count, inside, assigned, captured,
            );
        }
        ExprRef::Tuple(h) => {
            for e in h.get(scope.ast(m)).elems.clone() {
                walk_capture_law_expr(
                    scope, m, names, emit, types, build, subst, e, inside, assigned, captured,
                );
            }
        }
        ExprRef::WhenExpr(h) => {
            let n = h.get(scope.ast(m));
            walk_capture_law_expr(
                scope, m, names, emit, types, build, subst, n.scrut, inside, assigned, captured,
            );
            for a in n.arms.clone() {
                walk_capture_law_arm(
                    scope, m, names, emit, types, build, subst, a, inside, assigned, captured,
                );
            }
        }
        // the if ATOM: cond + branch blocks with the SAME `inside`
        // law (a closure in an arm captures exactly like a
        // statement's); an `else if` link is an if STATEMENT — the
        // statement walk resumes through it
        ExprRef::If(h) => {
            let n = h.get(scope.ast(m));
            walk_capture_law_expr(
                scope, m, names, emit, types, build, subst, n.cond, inside, assigned, captured,
            );
            walk_capture_law_block(
                scope, m, names, emit, types, build, subst, n.then, inside, assigned, captured,
            );
            if let Some(e) = n.els {
                match e {
                    ElseBranch::If(ih) => walk_capture_law_stmt(
                        scope,
                        m,
                        names,
                        emit,
                        types,
                        build,
                        subst,
                        StmtRef::If(ih),
                        inside,
                        assigned,
                        captured,
                    ),
                    ElseBranch::Block(bh) => walk_capture_law_block(
                        scope, m, names, emit, types, build, subst, bh, inside, assigned, captured,
                    ),
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)] // the arity IS the pass's shape — plumbing, not an API to nest
fn walk_capture_law_block(
    scope: &PkgScope,
    m: ModuleId,
    names: &mut Interner,
    emit: &mut Emitter<'_>,
    types: &mut Types,
    build: &mut Build,
    subst: &[(rut_ir::Name, TypeId)],
    bh: Handle<BlockNode>,
    inside: bool,
    assigned: &mut std::collections::HashSet<IdentId>,
    captured: &mut std::collections::HashSet<IdentId>,
) {
    let n = bh.get(scope.ast(m));
    let (stmts, tail) = (n.stmts.clone(), n.tail);
    for s in stmts {
        walk_capture_law_stmt(
            scope, m, names, emit, types, build, subst, s, inside, assigned, captured,
        );
    }
    // the tail is walked with the SAME `inside` law: a closure site
    // there captures exactly like a statement's
    if let Some(t) = tail {
        walk_capture_law_expr(
            scope, m, names, emit, types, build, subst, t, inside, assigned, captured,
        );
    }
}

#[allow(clippy::too_many_arguments)] // the arity IS the pass's shape — plumbing, not an API to nest
fn walk_capture_law_arm(
    scope: &PkgScope,
    m: ModuleId,
    names: &mut Interner,
    emit: &mut Emitter<'_>,
    types: &mut Types,
    build: &mut Build,
    subst: &[(rut_ir::Name, TypeId)],
    ah: Handle<WhenArmNode>,
    inside: bool,
    assigned: &mut std::collections::HashSet<IdentId>,
    captured: &mut std::collections::HashSet<IdentId>,
) {
    // patterns carry no value names
    walk_capture_law_expr(
        scope,
        m,
        names,
        emit,
        types,
        build,
        subst,
        ah.get(scope.ast(m)).body,
        inside,
        assigned,
        captured,
    );
}

#[allow(clippy::too_many_arguments)] // the arity IS the pass's shape — plumbing, not an API to nest
fn scan_names_stmt(
    scope: &PkgScope,
    m: ModuleId,
    names: &mut Interner,
    emit: &mut Emitter<'_>,
    types: &mut Types,
    build: &mut Build,
    subst: &[(rut_ir::Name, TypeId)],
    s: StmtRef,
    out: &mut Vec<IdentId>,
) {
    if out.len() > 4096 {
        return;
    }
    match s {
        // patterns carry no value names
        StmtRef::Let(h) => scan_names_expr(
            scope,
            m,
            names,
            emit,
            types,
            build,
            subst,
            h.get(scope.ast(m)).init,
            out,
        ),
        StmtRef::If(h) => {
            let n = h.get(scope.ast(m));
            scan_names_expr(scope, m, names, emit, types, build, subst, n.cond, out);
            scan_names_block(scope, m, names, emit, types, build, subst, n.then, out);
            if let Some(e) = n.els {
                match e {
                    ElseBranch::If(ih) => scan_names_stmt(
                        scope,
                        m,
                        names,
                        emit,
                        types,
                        build,
                        subst,
                        StmtRef::If(ih),
                        out,
                    ),
                    ElseBranch::Block(bh) => {
                        scan_names_block(scope, m, names, emit, types, build, subst, bh, out)
                    }
                }
            }
        }
        StmtRef::While(h) => {
            let n = h.get(scope.ast(m));
            scan_names_expr(scope, m, names, emit, types, build, subst, n.cond, out);
            scan_names_block(scope, m, names, emit, types, build, subst, n.body, out);
        }
        StmtRef::ForOf(h) => {
            let n = h.get(scope.ast(m));
            scan_names_expr(scope, m, names, emit, types, build, subst, n.iter, out);
            scan_names_block(scope, m, names, emit, types, build, subst, n.body, out);
        }
        StmtRef::ForC(h) => {
            let n = h.get(scope.ast(m));
            scan_names_expr(scope, m, names, emit, types, build, subst, n.init, out);
            scan_names_expr(scope, m, names, emit, types, build, subst, n.cond, out);
            scan_names_expr(scope, m, names, emit, types, build, subst, n.update, out);
            scan_names_block(scope, m, names, emit, types, build, subst, n.body, out);
        }
        StmtRef::Return(h) => {
            if let Some(v) = h.get(scope.ast(m)).value {
                scan_names_expr(scope, m, names, emit, types, build, subst, v, out);
            }
        }
        StmtRef::When(h) => {
            let n = h.get(scope.ast(m));
            scan_names_expr(scope, m, names, emit, types, build, subst, n.scrut, out);
            for a in n.arms.clone() {
                scan_names_arm(scope, m, names, emit, types, build, subst, a, out);
            }
        }
        StmtRef::Expr(e) => scan_names_expr(scope, m, names, emit, types, build, subst, e, out),
        StmtRef::Break(_) | StmtRef::Continue(_) | StmtRef::Error(_) => {}
    }
}

#[allow(clippy::too_many_arguments)] // the arity IS the pass's shape — plumbing, not an API to nest
fn scan_names_expr(
    scope: &PkgScope,
    m: ModuleId,
    names: &mut Interner,
    emit: &mut Emitter<'_>,
    types: &mut Types,
    build: &mut Build,
    subst: &[(rut_ir::Name, TypeId)],
    node: ExprRef,
    out: &mut Vec<IdentId>,
) {
    if out.len() > 4096 {
        return;
    }
    match node {
        ExprRef::Block(bh) => scan_names_block(scope, m, names, emit, types, build, subst, bh, out),
        // the async block's body IS in scope at its site: the mint
        // reads the captured values there, so the enclosing scan
        // descends (an `async { }` inside a for-of body makes the
        // block's reads the emit closure's captures)
        ExprRef::AsyncBlock(h) => scan_names_block(
            scope,
            m,
            names,
            emit,
            types,
            build,
            subst,
            h.get(scope.ast(m)).body,
            out,
        ),
        ExprRef::Path(ph) => {
            // the HEAD of any path chain is a name candidate — a
            // multi-seg chain (`acc.total`) names its head local just
            // like a bare path does; lookup filters non-locals
            let segs = &ph.get(scope.ast(m)).segs;
            if !segs.is_empty() && out.len() < 4096 && !out.contains(&segs[0].name.ident) {
                out.push(segs[0].name.ident);
            }
        }
        ExprRef::Self_(h) => {
            // the receiver is a name candidate exactly as the `self`
            // path head was (lookup filters the non-local `Self`)
            let name = if h.get(scope.ast(m)).is_ty {
                sym::SELF_TY
            } else {
                sym::SELF
            };
            if out.len() < 4096 && !out.contains(&name) {
                out.push(name);
            }
        }
        ExprRef::Lit(_) | ExprRef::Error(_) => {}
        ExprRef::Call(h) => {
            let n = h.get(scope.ast(m));
            scan_names_expr(scope, m, names, emit, types, build, subst, n.callee, out);
            for a in n.args.clone() {
                scan_names_expr(scope, m, names, emit, types, build, subst, a, out);
            }
        }
        ExprRef::Method(h) => {
            let n = h.get(scope.ast(m));
            scan_names_expr(scope, m, names, emit, types, build, subst, n.recv, out);
            for a in n.args.clone() {
                scan_names_expr(scope, m, names, emit, types, build, subst, a, out);
            }
        }
        ExprRef::Field(h) => scan_names_expr(
            scope,
            m,
            names,
            emit,
            types,
            build,
            subst,
            h.get(scope.ast(m)).recv,
            out,
        ),
        ExprRef::Index(h) => {
            let n = h.get(scope.ast(m));
            scan_names_expr(scope, m, names, emit, types, build, subst, n.recv, out);
            scan_names_expr(scope, m, names, emit, types, build, subst, n.idx, out);
        }
        ExprRef::Unary(h) => scan_names_expr(
            scope,
            m,
            names,
            emit,
            types,
            build,
            subst,
            h.get(scope.ast(m)).expr,
            out,
        ),
        ExprRef::Binary(h) => {
            let n = h.get(scope.ast(m));
            scan_names_expr(scope, m, names, emit, types, build, subst, n.lhs, out);
            scan_names_expr(scope, m, names, emit, types, build, subst, n.rhs, out);
        }
        ExprRef::Assign(h) => {
            let n = h.get(scope.ast(m));
            scan_names_expr(scope, m, names, emit, types, build, subst, n.target, out);
            scan_names_expr(scope, m, names, emit, types, build, subst, n.value, out);
        }
        ExprRef::Lambda(h) => scan_names_expr(
            scope,
            m,
            names,
            emit,
            types,
            build,
            subst,
            h.get(scope.ast(m)).body,
            out,
        ),
        ExprRef::Await(h) => scan_names_expr(
            scope,
            m,
            names,
            emit,
            types,
            build,
            subst,
            h.get(scope.ast(m)).expr,
            out,
        ),
        ExprRef::Assert(h) => scan_names_expr(
            scope,
            m,
            names,
            emit,
            types,
            build,
            subst,
            h.get(scope.ast(m)).expr,
            out,
        ),
        ExprRef::FStr(h) => {
            for p in h.get(scope.ast(m)).parts.clone() {
                if let FPartAst::Hole(e) = p {
                    scan_names_expr(scope, m, names, emit, types, build, subst, e, out);
                }
            }
        }
        ExprRef::Record(h) => {
            let (ty, fields) = {
                let n = h.get(scope.ast(m));
                (n.ty, n.fields.clone())
            };
            let key_is_value = super::record::record_lit_key_is_value(
                scope, m, names, emit, types, build, subst, ty,
            );
            for fi in fields {
                if key_is_value || fi.field.is_none() {
                    scan_names_expr(scope, m, names, emit, types, build, subst, fi.key, out);
                }
                scan_names_expr(scope, m, names, emit, types, build, subst, fi.value, out);
            }
        }
        ExprRef::ArrayLit(h) => {
            for e in h.get(scope.ast(m)).elems.clone() {
                scan_names_expr(scope, m, names, emit, types, build, subst, e, out);
            }
        }
        ExprRef::ArrayRepeat(h) => {
            let n = h.get(scope.ast(m));
            scan_names_expr(scope, m, names, emit, types, build, subst, n.value, out);
            scan_names_expr(scope, m, names, emit, types, build, subst, n.count, out);
        }
        ExprRef::Tuple(h) => {
            for e in h.get(scope.ast(m)).elems.clone() {
                scan_names_expr(scope, m, names, emit, types, build, subst, e, out);
            }
        }
        ExprRef::WhenExpr(h) => {
            let n = h.get(scope.ast(m));
            scan_names_expr(scope, m, names, emit, types, build, subst, n.scrut, out);
            for a in n.arms.clone() {
                scan_names_arm(scope, m, names, emit, types, build, subst, a, out);
            }
        }
        // the if ATOM: cond + branch blocks; an `else if` link is an
        // if STATEMENT — the statement walk resumes through it
        ExprRef::If(h) => {
            let n = h.get(scope.ast(m));
            scan_names_expr(scope, m, names, emit, types, build, subst, n.cond, out);
            scan_names_block(scope, m, names, emit, types, build, subst, n.then, out);
            if let Some(e) = n.els {
                match e {
                    ElseBranch::If(ih) => scan_names_stmt(
                        scope,
                        m,
                        names,
                        emit,
                        types,
                        build,
                        subst,
                        StmtRef::If(ih),
                        out,
                    ),
                    ElseBranch::Block(bh) => {
                        scan_names_block(scope, m, names, emit, types, build, subst, bh, out)
                    }
                }
            }
        }
        ExprRef::Cast(h) => scan_names_expr(
            scope,
            m,
            names,
            emit,
            types,
            build,
            subst,
            h.get(scope.ast(m)).expr,
            out,
        ),
        // the type operand names no value
        ExprRef::Typeid(_) => {}
    }
}

#[allow(clippy::too_many_arguments)] // the interner and emitter doors are plumbing, not an API to nest
fn scan_names_block(
    scope: &PkgScope,
    m: ModuleId,
    names: &mut Interner,
    emit: &mut Emitter<'_>,
    types: &mut Types,
    build: &mut Build,
    subst: &[(rut_ir::Name, TypeId)],
    bh: Handle<BlockNode>,
    out: &mut Vec<IdentId>,
) {
    let n = bh.get(scope.ast(m));
    let (stmts, tail) = (n.stmts.clone(), n.tail);
    for s in stmts {
        scan_names_stmt(scope, m, names, emit, types, build, subst, s, out);
    }
    // the tail is in scope at its site — a closure inside it
    // captures like any statement's
    if let Some(t) = tail {
        scan_names_expr(scope, m, names, emit, types, build, subst, t, out);
    }
}

#[allow(clippy::too_many_arguments)] // the interner and emitter doors are plumbing, not an API to nest
fn scan_names_arm(
    scope: &PkgScope,
    m: ModuleId,
    names: &mut Interner,
    emit: &mut Emitter<'_>,
    types: &mut Types,
    build: &mut Build,
    subst: &[(rut_ir::Name, TypeId)],
    ah: Handle<WhenArmNode>,
    out: &mut Vec<IdentId>,
) {
    // patterns carry no value names
    scan_names_expr(
        scope,
        m,
        names,
        emit,
        types,
        build,
        subst,
        ah.get(scope.ast(m)).body,
        out,
    );
}
