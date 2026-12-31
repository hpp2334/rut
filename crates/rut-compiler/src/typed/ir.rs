//! The typed IR's vocabulary (K7 rules T1–T4). Every node carries its
//! type as a `TypeKey`; no node holds a compiled op, a virtual
//! register or a branch label.

use crate::vocab::Name;
use rut_ast::lexer::token::{FloatSuffix, IntSuffix};
use rut_ast::Interner;

use crate::keyed::{BindingId, CallTarget, NodeKey, TypeKey};
use crate::session::files::ModuleFileSpan;

/// A binding parameter: the binding's ordinal and its type key.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct ParamBinding {
    pub(crate) binding: BindingId,
    pub(crate) ty: TypeKey,
}

/// A reference to a binding in this body (`up` = frame distance).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct LocalRef {
    pub(crate) up: u32,
    pub(crate) binding: BindingId,
}

/// A node's arena handle.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct IrNode(pub(crate) u32);

/// A recorder mark — the boundary of one node's children.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct Mark(pub(crate) u32);

/// One recorded binding.
#[derive(Clone, Debug)]
pub(crate) struct BindingInfo {
    pub(crate) binding: BindingId,
    pub(crate) name: crate::vocab::Name,
    pub(crate) ty: TypeKey,
}

/// One node's data: its kind and its type key.
///
/// Supersession of §Contracts' `{ kind, ty }`: the walk's `compile_expr`
/// applies a nullable-boxing coercion funnel *after* the inner form
/// returns (a `T` in a `?T` position boxes via `MakeOpt`) and records the
/// coercion target here as `expected`, so lowering reproduces the same
/// funnel and register allocation — the retained lowering contract.
#[derive(Clone, Debug)]
pub(crate) struct IrNodeData {
    pub(crate) kind: Kind,
    pub(crate) ty: TypeKey,
    /// the coercion target the walk's expression funnel applied — see
    /// the struct's supersession note.
    pub(crate) expected: Option<TypeKey>,
}

/// A body's finished typed IR.
#[derive(Clone, Debug)]
pub(crate) struct TypedIr {
    pub(crate) params: Vec<ParamBinding>,
    pub(crate) bindings: Vec<BindingInfo>,
    pub(crate) ret: TypeKey,
    pub(crate) nodes: Vec<IrNodeData>,
    pub(crate) body: IrNode,
    pub(crate) spans: Vec<ModuleFileSpan>,
    /// owner-resolved (line, col) parallel to `spans` (Phase 5 Part B)
    pub(crate) pos: Vec<(u32, u32)>,
}

impl TypedIr {
    pub(crate) fn node(&self, at: IrNode) -> &IrNodeData {
        &self.nodes[at.0 as usize]
    }
    pub(crate) fn span(&self, at: IrNode) -> ModuleFileSpan {
        self.spans[at.0 as usize]
    }
}

/// A literal's value, free of any tree node.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum LitVal {
    Int(u64, Option<IntSuffix>),
    Float(u64, Option<FloatSuffix>),
    Str(Box<str>),
    RawStr(Box<str>),
    Bool(bool),
    Nil,
}

/// A source operator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BinKind {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Eq,
    Ne,
    Lt,
    Gt,
    Le,
    Ge,
    And,
    Or,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UnKind {
    Neg,
    Not,
}

/// A field hop of a chained read/write: the resolved index and type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FieldHop {
    pub(crate) index: u32,
    pub(crate) ty: TypeKey,
}

/// One f-string part: a literal chunk or an interpolation's IR node.
#[derive(Clone, Debug)]
pub(crate) enum FStrPart {
    Lit(Box<str>),
    Interpolation(IrNode),
}

/// A resolved pattern test.
#[derive(Clone, Debug)]
pub(crate) enum PatternPlan {
    Always,
    Lit {
        lit: LitVal,
        ty: TypeKey,
        scrut_ty: TypeKey,
    },
    Enum {
        enum_ty: TypeKey,
        member: u32,
    },
}

/// A template-deferred pattern's source facts: source span, written text,
/// and (for a literal pattern) the raw literal still to be resolved
/// against the concrete scrutinee type at specialization.
#[derive(Clone, Debug)]
pub(crate) struct DeferredPattern {
    pub(crate) span: ModuleFileSpan,
    pub(crate) text: Box<str>,
    pub(crate) lit: Option<DeferredLit>,
}

/// The raw source literal of a template-deferred literal pattern.
#[derive(Clone, Debug)]
pub(crate) struct DeferredLit {
    pub(crate) lit: rut_ast::Lit,
    pub(crate) negated: bool,
}

/// One when arm: its patterns and its body node.
#[derive(Clone, Debug)]
pub(crate) struct WhenArmIr {
    pub(crate) pats: Vec<PatternPlan>,
    pub(crate) deferred: Vec<DeferredPattern>,
    pub(crate) body: IrNode,
}

/// A path value's resolved plan.
#[derive(Clone, Debug)]
pub(crate) enum PathPlan {
    Local(LocalRef),
    ConstBits {
        ty: TypeKey,
        bits: u64,
        decl: crate::keyed::NodeKey,
    },
    ConstStr {
        ty: TypeKey,
        s: Box<str>,
        decl: crate::keyed::NodeKey,
    },
    EnumNew {
        ty: TypeKey,
        member: u32,
    },
    FieldChain {
        head: LocalRef,
        hops: Vec<FieldHop>,
    },
    FnValue {
        key: crate::keyed::BodyKey,
    },
    Defer,
}

/// The receiver of a method call: a bypassed local or a compiled node.
#[derive(Clone, Debug)]
pub(crate) enum RecvIr {
    Local(LocalRef),
    Expr(IrNode),
}

/// A Call/Method node's static target facts (generic type
/// arguments and a folded static-type question answer) — the keyed
/// target itself rides `CallIr::target`.
#[derive(Clone, Debug, Default)]
pub(crate) struct CallFacts {
    pub(crate) type_args: Vec<TypeKey>,
    pub(crate) folded_bool: Option<bool>,
}

/// A Call/Method node's payload.
#[derive(Clone, Debug)]
pub(crate) struct CallIr {
    pub(crate) target: CallTarget,
    pub(crate) facts: CallFacts,
    pub(crate) recv: Option<RecvIr>,
    pub(crate) pre_args: Vec<IrNode>,
    pub(crate) args: Vec<IrNode>,
}

/// An Assign node's target.
#[derive(Clone, Debug)]
pub(crate) enum AssignTarget {
    Local {
        local: LocalRef,
        ty: TypeKey,
        accumulate_fstr: bool,
    },
    Chain {
        head: LocalRef,
        hops: Vec<FieldHop>,
        last: FieldHop,
    },
    Field {
        recv: IrNode,
        index: u32,
        ty: TypeKey,
    },
    IndexMap {
        recv: IrNode,
        idx: IrNode,
        key: TypeKey,
        val: TypeKey,
    },
    IndexSeq {
        recv: IrNode,
        idx: IrNode,
        elem: TypeKey,
        source: SliceKindIr,
    },
    Defer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SliceKindIr {
    Array,
    Str,
    Bytes,
}

/// One omitted field's initializer: the field's declaration node and the
/// struct's type arguments; the body is specialized at lowering.
#[derive(Clone, Debug)]
pub(crate) struct FieldInitIr {
    pub(crate) field: crate::keyed::NodeKey,
    pub(crate) type_args: Vec<TypeKey>,
}

/// One explicit record field value and the omitted initializer body.
#[derive(Clone, Debug)]
pub(crate) struct RecordFieldIr {
    pub(crate) ty: TypeKey,
    pub(crate) value: Option<IrNode>,
    pub(crate) init: Option<Box<FieldInitIr>>,
}

/// A map literal entry.
#[derive(Clone, Debug)]
pub(crate) struct MapEntryIr {
    pub(crate) key: IrNode,
    pub(crate) val: IrNode,
}

/// One lambda/async block child: its source node and its own typed IR.
#[derive(Clone, Debug)]
pub(crate) struct ChildIr {
    pub(crate) node: NodeKey,
    pub(crate) ir: Box<TypedIr>,
}

/// A compiler-inserted runtime intrinsic typed node: the emitted-copy
/// placement pass inserts these before wasm codegen (the nodes survive
/// the async transform); the backend lowers each one explicitly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RuntimeIntrinsic {
    /// a fuel checkpoint against the runtime's `__fuel`/`__fuel_used`
    /// globals (the inline render's cost units).
    FuelTick { cost: u64 },
    /// a self-cancellation checkpoint on the polling future.
    CancelCheck,
}

/// The typed IR's one variant per inventory row.
#[derive(Clone, Debug)]
pub(crate) enum Kind {
    Block {
        value: bool,
        stmts: Vec<IrNode>,
        tail: Option<IrNode>,
        tail_if: Option<IrNode>,
    },
    Lit {
        lit: LitVal,
    },
    Path {
        plan: PathPlan,
    },
    SelfExpr {
        plan: PathPlan,
    },
    Call {
        call: CallIr,
    },
    Method {
        call: CallIr,
        name: Name,
    },
    Field {
        recv: IrNode,
        recv_ty: TypeKey,
        name: Name,
        index: Option<u32>,
        field_ty: TypeKey,
    },
    Index {
        recv: IrNode,
        idx: IrNode,
        recv_ty: TypeKey,
        map: bool,
        slice: Option<SliceKindIr>,
        elem: TypeKey,
    },
    Assert {
        operand: IrNode,
        inner_ty: TypeKey,
    },
    Unary {
        op: UnKind,
        operand: IrNode,
    },
    Binary {
        op: BinKind,
        lhs: IrNode,
        rhs: IrNode,
    },
    Assign {
        op: Option<BinKind>,
        target: AssignTarget,
        value: Option<IrNode>,
        acc_parts: Option<Vec<FStrPart>>,
    },
    Lambda {
        child: ChildIr,
    },
    FStr {
        parts: Vec<FStrPart>,
    },
    Record {
        sty: TypeKey,
        fields: Vec<RecordFieldIr>,
        entries: Vec<MapEntryIr>,
        is_map: bool,
    },
    Tuple {
        elems: Vec<IrNode>,
    },
    ArrayLit {
        elems: Vec<IrNode>,
        elem: TypeKey,
    },
    ArrayRepeat {
        value: IrNode,
        count: IrNode,
        elem: TypeKey,
        zero_fill: bool,
    },
    WhenExpr {
        scrut: IrNode,
        result_ty: Option<TypeKey>,
        arms: Vec<WhenArmIr>,
    },
    IfExpr {
        cond: IrNode,
        rest: Vec<IrNode>,
        has_else: bool,
    },
    Await {
        operand: IrNode,
        elem: TypeKey,
    },
    AsyncBlock {
        child: ChildIr,
    },
    Typeid {
        ty: TypeKey,
    },
    Cast {
        operand: IrNode,
        from: TypeKey,
        to: TypeKey,
    },
    ErrorExpr,
    Let {
        init: IrNode,
        ty: TypeKey,
        bindings: Vec<(BindingId, TypeKey)>,
        destructure: bool,
    },
    IfStmt {
        cond: IrNode,
        rest: Vec<IrNode>,
        has_else: bool,
        value_mode: bool,
    },
    While {
        cond: IrNode,
        body: IrNode,
        never_falls: bool,
    },
    ForOf {
        iter: IrNode,
        body: IrNode,
        loop_bindings: Vec<(BindingId, TypeKey)>,
        destructure: bool,
        map: bool,
    },
    ForC {
        init: IrNode,
        cond: IrNode,
        update: IrNode,
        body: IrNode,
        binding: (BindingId, TypeKey),
    },
    Return {
        value: Option<IrNode>,
    },
    When {
        scrut: IrNode,
        result_ty: Option<TypeKey>,
        arms: Vec<WhenArmIr>,
    },
    Break,
    Continue,
    ExprStmt {
        expr: IrNode,
    },
    ErrorStmt,
    /// a compiler-inserted runtime intrinsic node (never recorded by
    /// the body walk; the emitted-copy placement pass inserts it).
    RuntimeIntrinsic {
        intrinsic: RuntimeIntrinsic,
    },
}

impl TypedIr {
    /// Rewrite every `TypeKey` the typed IR carries through `f` (the
    /// closed-member normalization pass). Child IRs are rewritten too.
    pub(crate) fn map_type_keys(&mut self, f: &mut dyn FnMut(TypeKey) -> TypeKey) {
        self.ret = f(self.ret.clone());
        for p in &mut self.params {
            p.ty = f(p.ty.clone());
        }
        for b in &mut self.bindings {
            b.ty = f(b.ty.clone());
        }
        for n in &mut self.nodes {
            n.ty = f(n.ty.clone());
            if let Some(e) = &mut n.expected {
                *e = f(e.clone());
            }
            map_kind_keys(&mut n.kind, f);
        }
    }
}

fn map_key(k: &mut TypeKey, f: &mut dyn FnMut(TypeKey) -> TypeKey) {
    *k = f(k.clone());
}

fn map_iface_key(k: &mut crate::keyed::IfaceKey, f: &mut dyn FnMut(TypeKey) -> TypeKey) {
    let crate::keyed::IfaceKey::Decl { type_args, .. } = k;
    for t in type_args {
        map_key(t, f);
    }
}

fn map_body_key(k: &mut crate::keyed::BodyKey, f: &mut dyn FnMut(TypeKey) -> TypeKey) {
    let crate::keyed::BodyKey::Node { type_args, .. } = k;
    for t in type_args {
        map_key(t, f);
    }
}

fn map_bound_target(b: &mut crate::keyed::BoundTarget, f: &mut dyn FnMut(TypeKey) -> TypeKey) {
    match b {
        crate::keyed::BoundTarget::Iface(i) => map_iface_key(i, f),
        crate::keyed::BoundTarget::Type(t) => map_key(t, f),
        crate::keyed::BoundTarget::Union(ts) => {
            for t in ts {
                map_key(t, f);
            }
        }
    }
}

fn map_member_key(k: &mut crate::keyed::MemberKey, f: &mut dyn FnMut(TypeKey) -> TypeKey) {
    map_key(&mut k.receiver, f);
    for t in &mut k.type_args {
        map_key(t, f);
    }
    for t in &mut k.sig.params {
        map_key(t, f);
    }
    map_key(&mut k.sig.ret, f);
    for b in &mut k.sig.requires {
        map_bound_target(&mut b.bound, f);
    }
    if let Some(b) = &mut k.body {
        map_body_key(b, f);
    }
}

fn map_call_keys(call: &mut CallIr, f: &mut dyn FnMut(TypeKey) -> TypeKey) {
    for t in &mut call.facts.type_args {
        map_key(t, f);
    }
    match &mut call.target {
        crate::keyed::CallTarget::Free { type_args, .. }
        | crate::keyed::CallTarget::Host { type_args, .. } => {
            for t in type_args {
                map_key(t, f);
            }
        }
        crate::keyed::CallTarget::Method(mk) => map_member_key(mk, f),
        crate::keyed::CallTarget::FnValue { fn_ty, .. } => map_key(fn_ty, f),
        crate::keyed::CallTarget::Builtin(_) | crate::keyed::CallTarget::Intrinsic(_) => {}
        crate::keyed::CallTarget::Interface { iface, .. } => map_iface_key(iface, f),
        crate::keyed::CallTarget::Open {
            bound,
            receiver,
            method_type_args,
            ..
        } => {
            if let Some(b) = bound {
                map_bound_target(b, f);
            }
            map_key(receiver, f);
            for t in method_type_args {
                map_key(t, f);
            }
        }
    }
}

fn map_plan_keys(plan: &mut PathPlan, f: &mut dyn FnMut(TypeKey) -> TypeKey) {
    match plan {
        PathPlan::Local(_) | PathPlan::Defer => {}
        PathPlan::ConstBits { ty, .. }
        | PathPlan::ConstStr { ty, .. }
        | PathPlan::EnumNew { ty, .. } => map_key(ty, f),
        PathPlan::FieldChain { hops, .. } => {
            for h in hops {
                map_key(&mut h.ty, f);
            }
        }
        PathPlan::FnValue { key } => map_body_key(key, f),
    }
}

fn map_assign_target(t: &mut AssignTarget, f: &mut dyn FnMut(TypeKey) -> TypeKey) {
    match t {
        AssignTarget::Local { ty, .. } => map_key(ty, f),
        AssignTarget::Chain { hops, last, .. } => {
            for h in hops {
                map_key(&mut h.ty, f);
            }
            map_key(&mut last.ty, f);
        }
        AssignTarget::Field { ty, .. } => map_key(ty, f),
        AssignTarget::IndexMap { key, val, .. } => {
            map_key(key, f);
            map_key(val, f);
        }
        AssignTarget::IndexSeq { elem, .. } => map_key(elem, f),
        AssignTarget::Defer => {}
    }
}

fn map_pattern(p: &mut PatternPlan, f: &mut dyn FnMut(TypeKey) -> TypeKey) {
    match p {
        PatternPlan::Always => {}
        PatternPlan::Lit { ty, scrut_ty, .. } => {
            map_key(ty, f);
            map_key(scrut_ty, f);
        }
        PatternPlan::Enum { enum_ty, .. } => map_key(enum_ty, f),
    }
}

fn map_kind_keys(kind: &mut Kind, f: &mut dyn FnMut(TypeKey) -> TypeKey) {
    use Kind::*;
    match kind {
        Block { .. } | Lit { .. } | Tuple { .. } | FStr { .. } | Unary { .. } | Binary { .. } => {}
        Path { plan } | SelfExpr { plan } => map_plan_keys(plan, f),
        Call { call } | Method { call, .. } => map_call_keys(call, f),
        Field {
            recv_ty, field_ty, ..
        } => {
            map_key(recv_ty, f);
            map_key(field_ty, f);
        }
        Index { recv_ty, elem, .. } => {
            map_key(recv_ty, f);
            map_key(elem, f);
        }
        Assert { inner_ty, .. } => map_key(inner_ty, f),
        Assign { target, .. } => map_assign_target(target, f),
        Lambda { child } | AsyncBlock { child } => child.ir.map_type_keys(f),
        Record { sty, fields, .. } => {
            map_key(sty, f);
            for field in fields {
                map_key(&mut field.ty, f);
                if let Some(init) = &mut field.init {
                    for t in &mut init.type_args {
                        map_key(t, f);
                    }
                }
            }
        }
        ArrayLit { elem, .. } | ArrayRepeat { elem, .. } => map_key(elem, f),
        WhenExpr {
            result_ty, arms, ..
        }
        | When {
            result_ty, arms, ..
        } => {
            if let Some(t) = result_ty {
                map_key(t, f);
            }
            for a in arms {
                for p in &mut a.pats {
                    map_pattern(p, f);
                }
            }
        }
        Await { elem, .. } => map_key(elem, f),
        Typeid { ty } => map_key(ty, f),
        Cast { from, to, .. } => {
            map_key(from, f);
            map_key(to, f);
        }
        Let { ty, bindings, .. } => {
            map_key(ty, f);
            for (_, t) in bindings {
                map_key(t, f);
            }
        }
        ForOf { loop_bindings, .. } => {
            for (_, t) in loop_bindings {
                map_key(t, f);
            }
        }
        ForC { binding, .. } => map_key(&mut binding.1, f),
        IfExpr { .. }
        | IfStmt { .. }
        | While { .. }
        | Return { .. }
        | Break
        | Continue
        | ExprStmt { .. }
        | ErrorExpr
        | ErrorStmt
        | RuntimeIntrinsic { .. } => {}
    }
}

struct Subst<'a> {
    params: &'a [crate::keyed::GenericParamKey],
    args: &'a [TypeKey],
}

impl Subst<'_> {
    fn key(&self, k: &TypeKey) -> TypeKey {
        match k {
            TypeKey::GenericParam(g) => self
                .params
                .iter()
                .position(|p| p.owner == g.owner && p.param == g.param)
                .and_then(|i| self.args.get(i).cloned())
                .unwrap_or_else(|| k.clone()),
            TypeKey::Fixed(id) => TypeKey::Fixed(*id),
            TypeKey::Decl { decl, type_args } => TypeKey::Decl {
                decl: decl.clone(),
                type_args: type_args.iter().map(|t| self.key(t)).collect(),
            },
            TypeKey::Array(e) => TypeKey::Array(Box::new(self.key(e))),
            TypeKey::Opt(e) => TypeKey::Opt(Box::new(self.key(e))),
            TypeKey::Map(a, b) => TypeKey::Map(Box::new(self.key(a)), Box::new(self.key(b))),
            TypeKey::Tuple(ts) => TypeKey::Tuple(ts.iter().map(|t| self.key(t)).collect()),
            TypeKey::Fn { params, ret } => TypeKey::Fn {
                params: params.iter().map(|p| self.key(p)).collect(),
                ret: Box::new(self.key(ret)),
            },
            TypeKey::Future(e) => TypeKey::Future(Box::new(self.key(e))),
            TypeKey::IfaceObj(i) => TypeKey::IfaceObj(self.iface(i)),
            TypeKey::CaptureCell { .. } => k.clone(),
            TypeKey::Derived {
                source,
                iface,
                concrete,
            } => TypeKey::Derived {
                source: Box::new(self.key(source)),
                iface: self.iface(iface),
                concrete: Box::new(self.key(concrete)),
            },
            TypeKey::Member {
                receiver,
                name,
                access,
            } => TypeKey::Member {
                receiver: Box::new(self.key(receiver)),
                name: name.clone(),
                access: match access {
                    crate::keyed::MemberAccess::Field => crate::keyed::MemberAccess::Field,
                    crate::keyed::MemberAccess::Method { type_args } => {
                        crate::keyed::MemberAccess::Method {
                            type_args: type_args.iter().map(|t| self.key(t)).collect(),
                        }
                    }
                },
            },
        }
    }
    fn iface(&self, i: &crate::keyed::IfaceKey) -> crate::keyed::IfaceKey {
        let crate::keyed::IfaceKey::Decl { decl, type_args } = i;
        crate::keyed::IfaceKey::Decl {
            decl: decl.clone(),
            type_args: type_args.iter().map(|t| self.key(t)).collect(),
        }
    }
    fn body(&self, b: &crate::keyed::BodyKey) -> crate::keyed::BodyKey {
        let crate::keyed::BodyKey::Node { node, type_args } = b;
        crate::keyed::BodyKey::Node {
            node: node.clone(),
            type_args: type_args.iter().map(|t| self.key(t)).collect(),
        }
    }
    fn bound(&self, b: &crate::keyed::BoundRow) -> crate::keyed::BoundRow {
        use crate::keyed::BoundTarget;
        crate::keyed::BoundRow {
            param: b.param.clone(),
            bound: match &b.bound {
                BoundTarget::Iface(i) => BoundTarget::Iface(self.iface(i)),
                BoundTarget::Type(t) => BoundTarget::Type(self.key(t)),
                BoundTarget::Union(ts) => {
                    BoundTarget::Union(ts.iter().map(|t| self.key(t)).collect())
                }
            },
        }
    }
    fn member(&self, mk: &crate::keyed::MemberKey) -> crate::keyed::MemberKey {
        crate::keyed::MemberKey {
            owner: mk.owner.clone(),
            member: mk.member.clone(),
            receiver: self.key(&mk.receiver),
            type_args: mk.type_args.iter().map(|t| self.key(t)).collect(),
            sig: crate::keyed::MemberSig {
                generics: mk.sig.generics.clone(),
                takes_self: mk.sig.takes_self,
                params: mk.sig.params.iter().map(|t| self.key(t)).collect(),
                ret: self.key(&mk.sig.ret),
                marker: mk.sig.marker.clone(),
                requires: mk.sig.requires.iter().map(|b| self.bound(b)).collect(),
                vis: mk.sig.vis,
            },
            body: mk.body.as_ref().map(|b| self.body(b)),
        }
    }
    fn call(&self, call: &CallIr) -> CallIr {
        let mut facts = call.facts.clone();
        facts.type_args = facts.type_args.iter().map(|t| self.key(t)).collect();
        let target = match &call.target {
            CallTarget::Free { decl, type_args } => CallTarget::Free {
                decl: decl.clone(),
                type_args: type_args.iter().map(|t| self.key(t)).collect(),
            },
            CallTarget::Method(mk) => CallTarget::Method(self.member(mk)),
            CallTarget::FnValue { callee, fn_ty } => CallTarget::FnValue {
                callee: *callee,
                fn_ty: self.key(fn_ty),
            },
            CallTarget::Builtin(op) => CallTarget::Builtin(op.clone()),
            CallTarget::Interface {
                iface,
                method,
                method_name,
            } => CallTarget::Interface {
                iface: self.iface(iface),
                method: *method,
                method_name: method_name.clone(),
            },
            CallTarget::Intrinsic(id) => CallTarget::Intrinsic(*id),
            CallTarget::Host { decl, type_args } => CallTarget::Host {
                decl: decl.clone(),
                type_args: type_args.iter().map(|t| self.key(t)).collect(),
            },
            CallTarget::Open {
                bound,
                method,
                receiver,
                method_type_args,
            } => CallTarget::Open {
                bound: bound.as_ref().map(|b| match b {
                    crate::keyed::BoundTarget::Iface(i) => {
                        crate::keyed::BoundTarget::Iface(self.iface(i))
                    }
                    crate::keyed::BoundTarget::Type(t) => {
                        crate::keyed::BoundTarget::Type(self.key(t))
                    }
                    crate::keyed::BoundTarget::Union(ts) => {
                        crate::keyed::BoundTarget::Union(ts.iter().map(|t| self.key(t)).collect())
                    }
                }),
                method: method.clone(),
                receiver: self.key(receiver),
                method_type_args: method_type_args.iter().map(|t| self.key(t)).collect(),
            },
        };
        CallIr {
            target,
            facts,
            recv: call.recv.clone(),
            pre_args: call.pre_args.clone(),
            args: call.args.clone(),
        }
    }
    fn plan(&self, plan: &PathPlan) -> PathPlan {
        match plan {
            PathPlan::Local(l) => PathPlan::Local(*l),
            PathPlan::ConstBits { ty, bits, decl } => PathPlan::ConstBits {
                ty: self.key(ty),
                bits: *bits,
                decl: decl.clone(),
            },
            PathPlan::ConstStr { ty, s, decl } => PathPlan::ConstStr {
                ty: self.key(ty),
                s: s.clone(),
                decl: decl.clone(),
            },
            PathPlan::EnumNew { ty, member } => PathPlan::EnumNew {
                ty: self.key(ty),
                member: *member,
            },
            PathPlan::FieldChain { head, hops } => PathPlan::FieldChain {
                head: *head,
                hops: hops
                    .iter()
                    .map(|h| FieldHop {
                        index: h.index,
                        ty: self.key(&h.ty),
                    })
                    .collect(),
            },
            PathPlan::FnValue { key } => PathPlan::FnValue {
                key: self.body(key),
            },
            PathPlan::Defer => PathPlan::Defer,
        }
    }
    fn assign_target(&self, t: &AssignTarget) -> AssignTarget {
        match t {
            AssignTarget::Local {
                local,
                ty,
                accumulate_fstr,
            } => AssignTarget::Local {
                local: *local,
                ty: self.key(ty),
                accumulate_fstr: *accumulate_fstr,
            },
            AssignTarget::Chain { head, hops, last } => AssignTarget::Chain {
                head: *head,
                hops: hops
                    .iter()
                    .map(|h| FieldHop {
                        index: h.index,
                        ty: self.key(&h.ty),
                    })
                    .collect(),
                last: FieldHop {
                    index: last.index,
                    ty: self.key(&last.ty),
                },
            },
            AssignTarget::Field { recv, index, ty } => AssignTarget::Field {
                recv: *recv,
                index: *index,
                ty: self.key(ty),
            },
            AssignTarget::IndexMap {
                recv,
                idx,
                key,
                val,
            } => AssignTarget::IndexMap {
                recv: *recv,
                idx: *idx,
                key: self.key(key),
                val: self.key(val),
            },
            AssignTarget::IndexSeq {
                recv,
                idx,
                elem,
                source,
            } => AssignTarget::IndexSeq {
                recv: *recv,
                idx: *idx,
                elem: self.key(elem),
                source: *source,
            },
            AssignTarget::Defer => AssignTarget::Defer,
        }
    }
    fn pat(&self, p: &PatternPlan) -> PatternPlan {
        match p {
            PatternPlan::Always => PatternPlan::Always,
            PatternPlan::Lit { lit, ty, scrut_ty } => PatternPlan::Lit {
                lit: lit.clone(),
                ty: self.key(ty),
                scrut_ty: self.key(scrut_ty),
            },
            PatternPlan::Enum { enum_ty, member } => PatternPlan::Enum {
                enum_ty: self.key(enum_ty),
                member: *member,
            },
        }
    }
    fn kind(&self, k: &Kind) -> Kind {
        use Kind::*;
        match k {
            Block {
                value,
                stmts,
                tail,
                tail_if,
            } => Block {
                value: *value,
                stmts: stmts.clone(),
                tail: *tail,
                tail_if: *tail_if,
            },
            Lit { lit } => Lit { lit: lit.clone() },
            Path { plan } => Path {
                plan: self.plan(plan),
            },
            SelfExpr { plan } => SelfExpr {
                plan: self.plan(plan),
            },
            Call { call } => Call {
                call: self.call(call),
            },
            Method { call, name } => Method {
                call: self.call(call),
                name: name.clone(),
            },
            Field {
                recv,
                recv_ty,
                name,
                index,
                field_ty,
            } => Field {
                recv: *recv,
                recv_ty: self.key(recv_ty),
                name: name.clone(),
                index: *index,
                field_ty: self.key(field_ty),
            },
            Index {
                recv,
                idx,
                recv_ty,
                map,
                slice,
                elem,
            } => Index {
                recv: *recv,
                idx: *idx,
                recv_ty: self.key(recv_ty),
                map: *map,
                slice: *slice,
                elem: self.key(elem),
            },
            Assert { operand, inner_ty } => Assert {
                operand: *operand,
                inner_ty: self.key(inner_ty),
            },
            Unary { op, operand } => Unary {
                op: *op,
                operand: *operand,
            },
            Binary { op, lhs, rhs } => Binary {
                op: *op,
                lhs: *lhs,
                rhs: *rhs,
            },
            Assign {
                op,
                target,
                value,
                acc_parts,
            } => Assign {
                op: *op,
                target: self.assign_target(target),
                value: *value,
                acc_parts: acc_parts.clone(),
            },
            Lambda { child } => Lambda {
                child: ChildIr {
                    node: child.node.clone(),
                    ir: Box::new(self.ir(&child.ir)),
                },
            },
            FStr { parts } => FStr {
                parts: parts.clone(),
            },
            Record {
                sty,
                fields,
                entries,
                is_map,
            } => Record {
                sty: self.key(sty),
                fields: fields
                    .iter()
                    .map(|f| RecordFieldIr {
                        ty: self.key(&f.ty),
                        value: f.value,
                        init: f.init.as_ref().map(|i| {
                            Box::new(FieldInitIr {
                                field: i.field.clone(),
                                type_args: i.type_args.iter().map(|t| self.key(t)).collect(),
                            })
                        }),
                    })
                    .collect(),
                entries: entries
                    .iter()
                    .map(|e| MapEntryIr {
                        key: e.key,
                        val: e.val,
                    })
                    .collect(),
                is_map: *is_map,
            },
            Tuple { elems } => Tuple {
                elems: elems.clone(),
            },
            ArrayLit { elems, elem } => ArrayLit {
                elems: elems.clone(),
                elem: self.key(elem),
            },
            ArrayRepeat {
                value,
                count,
                elem,
                zero_fill,
            } => ArrayRepeat {
                value: *value,
                count: *count,
                elem: self.key(elem),
                zero_fill: *zero_fill,
            },
            WhenExpr {
                scrut,
                result_ty,
                arms,
            } => WhenExpr {
                scrut: *scrut,
                result_ty: result_ty.as_ref().map(|t| self.key(t)),
                arms: arms
                    .iter()
                    .map(|a| WhenArmIr {
                        pats: a.pats.iter().map(|p| self.pat(p)).collect(),
                        deferred: a.deferred.clone(),
                        body: a.body,
                    })
                    .collect(),
            },
            IfExpr {
                cond,
                rest,
                has_else,
            } => IfExpr {
                cond: *cond,
                rest: rest.clone(),
                has_else: *has_else,
            },
            Await { operand, elem } => Await {
                operand: *operand,
                elem: self.key(elem),
            },
            AsyncBlock { child } => AsyncBlock {
                child: ChildIr {
                    node: child.node.clone(),
                    ir: Box::new(self.ir(&child.ir)),
                },
            },
            Typeid { ty } => Typeid { ty: self.key(ty) },
            Cast { operand, from, to } => Cast {
                operand: *operand,
                from: self.key(from),
                to: self.key(to),
            },
            ErrorExpr => ErrorExpr,
            Let {
                init,
                ty,
                bindings,
                destructure,
            } => Let {
                init: *init,
                ty: self.key(ty),
                bindings: bindings.iter().map(|(b, t)| (*b, self.key(t))).collect(),
                destructure: *destructure,
            },
            IfStmt {
                cond,
                rest,
                has_else,
                value_mode,
            } => IfStmt {
                cond: *cond,
                rest: rest.clone(),
                has_else: *has_else,
                value_mode: *value_mode,
            },
            While {
                cond,
                body,
                never_falls,
            } => While {
                cond: *cond,
                body: *body,
                never_falls: *never_falls,
            },
            ForOf {
                iter,
                body,
                loop_bindings,
                destructure,
                map,
            } => ForOf {
                iter: *iter,
                body: *body,
                loop_bindings: loop_bindings
                    .iter()
                    .map(|(b, t)| (*b, self.key(t)))
                    .collect(),
                destructure: *destructure,
                map: *map,
            },
            ForC {
                init,
                cond,
                update,
                body,
                binding,
            } => ForC {
                init: *init,
                cond: *cond,
                update: *update,
                body: *body,
                binding: (binding.0, self.key(&binding.1)),
            },
            Return { value } => Return { value: *value },
            When {
                scrut,
                result_ty,
                arms,
            } => When {
                scrut: *scrut,
                result_ty: result_ty.as_ref().map(|t| self.key(t)),
                arms: arms
                    .iter()
                    .map(|a| WhenArmIr {
                        pats: a.pats.iter().map(|p| self.pat(p)).collect(),
                        deferred: a.deferred.clone(),
                        body: a.body,
                    })
                    .collect(),
            },
            Break => Break,
            Continue => Continue,
            ExprStmt { expr } => ExprStmt { expr: *expr },
            ErrorStmt => ErrorStmt,
            RuntimeIntrinsic { intrinsic } => RuntimeIntrinsic {
                intrinsic: *intrinsic,
            },
        }
    }
    fn ir(&self, ir: &TypedIr) -> TypedIr {
        TypedIr {
            params: ir
                .params
                .iter()
                .map(|p| ParamBinding {
                    binding: p.binding,
                    ty: self.key(&p.ty),
                })
                .collect(),
            bindings: ir
                .bindings
                .iter()
                .map(|b| BindingInfo {
                    binding: b.binding,
                    name: b.name.clone(),
                    ty: self.key(&b.ty),
                })
                .collect(),
            ret: self.key(&ir.ret),
            nodes: ir
                .nodes
                .iter()
                .map(|n| IrNodeData {
                    kind: self.kind(&n.kind),
                    ty: self.key(&n.ty),
                    expected: n.expected.as_ref().map(|t| self.key(t)),
                })
                .collect(),
            body: ir.body,
            spans: ir.spans.clone(),
            pos: ir.pos.clone(),
        }
    }
}

/// Re-mints every `Name` a typed IR carries into another table.
struct ReMint<'a> {
    names: &'a mut Interner,
}

impl ReMint<'_> {
    fn key(&mut self, k: &TypeKey) -> TypeKey {
        k.in_names(self.names)
    }
    fn name(&mut self, n: &Name) -> Name {
        n.in_names(self.names)
    }
    fn call(&mut self, call: &CallIr) -> CallIr {
        let mut facts = call.facts.clone();
        facts.type_args = facts.type_args.iter().map(|t| self.key(t)).collect();
        CallIr {
            target: call.target.in_names(self.names),
            facts,
            recv: call.recv.clone(),
            pre_args: call.pre_args.clone(),
            args: call.args.clone(),
        }
    }
    fn plan(&mut self, plan: &PathPlan) -> PathPlan {
        match plan {
            PathPlan::Local(l) => PathPlan::Local(*l),
            PathPlan::ConstBits { ty, bits, decl } => PathPlan::ConstBits {
                ty: self.key(ty),
                bits: *bits,
                decl: decl.clone(),
            },
            PathPlan::ConstStr { ty, s, decl } => PathPlan::ConstStr {
                ty: self.key(ty),
                s: s.clone(),
                decl: decl.clone(),
            },
            PathPlan::EnumNew { ty, member } => PathPlan::EnumNew {
                ty: self.key(ty),
                member: *member,
            },
            PathPlan::FieldChain { head, hops } => PathPlan::FieldChain {
                head: *head,
                hops: hops
                    .iter()
                    .map(|h| FieldHop {
                        index: h.index,
                        ty: self.key(&h.ty),
                    })
                    .collect(),
            },
            PathPlan::FnValue { key } => PathPlan::FnValue {
                key: key.in_names(self.names),
            },
            PathPlan::Defer => PathPlan::Defer,
        }
    }
    fn assign_target(&mut self, t: &AssignTarget) -> AssignTarget {
        match t {
            AssignTarget::Local {
                local,
                ty,
                accumulate_fstr,
            } => AssignTarget::Local {
                local: *local,
                ty: self.key(ty),
                accumulate_fstr: *accumulate_fstr,
            },
            AssignTarget::Chain { head, hops, last } => AssignTarget::Chain {
                head: *head,
                hops: hops
                    .iter()
                    .map(|h| FieldHop {
                        index: h.index,
                        ty: self.key(&h.ty),
                    })
                    .collect(),
                last: FieldHop {
                    index: last.index,
                    ty: self.key(&last.ty),
                },
            },
            AssignTarget::Field { recv, index, ty } => AssignTarget::Field {
                recv: *recv,
                index: *index,
                ty: self.key(ty),
            },
            AssignTarget::IndexMap {
                recv,
                idx,
                key,
                val,
            } => AssignTarget::IndexMap {
                recv: *recv,
                idx: *idx,
                key: self.key(key),
                val: self.key(val),
            },
            AssignTarget::IndexSeq {
                recv,
                idx,
                elem,
                source,
            } => AssignTarget::IndexSeq {
                recv: *recv,
                idx: *idx,
                elem: self.key(elem),
                source: *source,
            },
            AssignTarget::Defer => AssignTarget::Defer,
        }
    }
    fn pat(&mut self, p: &PatternPlan) -> PatternPlan {
        match p {
            PatternPlan::Always => PatternPlan::Always,
            PatternPlan::Lit { lit, ty, scrut_ty } => PatternPlan::Lit {
                lit: lit.clone(),
                ty: self.key(ty),
                scrut_ty: self.key(scrut_ty),
            },
            PatternPlan::Enum { enum_ty, member } => PatternPlan::Enum {
                enum_ty: self.key(enum_ty),
                member: *member,
            },
        }
    }
    fn kind(&mut self, k: &Kind) -> Kind {
        use Kind::*;
        match k {
            Block {
                value,
                stmts,
                tail,
                tail_if,
            } => Block {
                value: *value,
                stmts: stmts.clone(),
                tail: *tail,
                tail_if: *tail_if,
            },
            Lit { lit } => Lit { lit: lit.clone() },
            Path { plan } => Path {
                plan: self.plan(plan),
            },
            SelfExpr { plan } => SelfExpr {
                plan: self.plan(plan),
            },
            Call { call } => Call {
                call: self.call(call),
            },
            Method { call, name } => Method {
                call: self.call(call),
                name: self.name(name),
            },
            Field {
                recv,
                recv_ty,
                name,
                index,
                field_ty,
            } => Field {
                recv: *recv,
                recv_ty: self.key(recv_ty),
                name: self.name(name),
                index: *index,
                field_ty: self.key(field_ty),
            },
            Index {
                recv,
                idx,
                recv_ty,
                map,
                slice,
                elem,
            } => Index {
                recv: *recv,
                idx: *idx,
                recv_ty: self.key(recv_ty),
                map: *map,
                slice: *slice,
                elem: self.key(elem),
            },
            Assert { operand, inner_ty } => Assert {
                operand: *operand,
                inner_ty: self.key(inner_ty),
            },
            Unary { op, operand } => Unary {
                op: *op,
                operand: *operand,
            },
            Binary { op, lhs, rhs } => Binary {
                op: *op,
                lhs: *lhs,
                rhs: *rhs,
            },
            Assign {
                op,
                target,
                value,
                acc_parts,
            } => Assign {
                op: *op,
                target: self.assign_target(target),
                value: *value,
                acc_parts: acc_parts.clone(),
            },
            Lambda { child } => Lambda {
                child: ChildIr {
                    node: child.node.clone(),
                    ir: Box::new(self.ir(&child.ir)),
                },
            },
            FStr { parts } => FStr {
                parts: parts.clone(),
            },
            Record {
                sty,
                fields,
                entries,
                is_map,
            } => Record {
                sty: self.key(sty),
                fields: fields
                    .iter()
                    .map(|f| RecordFieldIr {
                        ty: self.key(&f.ty),
                        value: f.value,
                        init: f.init.as_ref().map(|i| {
                            Box::new(FieldInitIr {
                                field: i.field.clone(),
                                type_args: i.type_args.iter().map(|t| self.key(t)).collect(),
                            })
                        }),
                    })
                    .collect(),
                entries: entries
                    .iter()
                    .map(|e| MapEntryIr {
                        key: e.key,
                        val: e.val,
                    })
                    .collect(),
                is_map: *is_map,
            },
            Tuple { elems } => Tuple {
                elems: elems.clone(),
            },
            ArrayLit { elems, elem } => ArrayLit {
                elems: elems.clone(),
                elem: self.key(elem),
            },
            ArrayRepeat {
                value,
                count,
                elem,
                zero_fill,
            } => ArrayRepeat {
                value: *value,
                count: *count,
                elem: self.key(elem),
                zero_fill: *zero_fill,
            },
            WhenExpr {
                scrut,
                result_ty,
                arms,
            } => WhenExpr {
                scrut: *scrut,
                result_ty: result_ty.as_ref().map(|t| self.key(t)),
                arms: arms
                    .iter()
                    .map(|a| WhenArmIr {
                        pats: a.pats.iter().map(|p| self.pat(p)).collect(),
                        deferred: a.deferred.clone(),
                        body: a.body,
                    })
                    .collect(),
            },
            IfExpr {
                cond,
                rest,
                has_else,
            } => IfExpr {
                cond: *cond,
                rest: rest.clone(),
                has_else: *has_else,
            },
            Await { operand, elem } => Await {
                operand: *operand,
                elem: self.key(elem),
            },
            AsyncBlock { child } => AsyncBlock {
                child: ChildIr {
                    node: child.node.clone(),
                    ir: Box::new(self.ir(&child.ir)),
                },
            },
            Typeid { ty } => Typeid { ty: self.key(ty) },
            Cast { operand, from, to } => Cast {
                operand: *operand,
                from: self.key(from),
                to: self.key(to),
            },
            ErrorExpr => ErrorExpr,
            Let {
                init,
                ty,
                bindings,
                destructure,
            } => Let {
                init: *init,
                ty: self.key(ty),
                bindings: bindings.iter().map(|(b, t)| (*b, self.key(t))).collect(),
                destructure: *destructure,
            },
            IfStmt {
                cond,
                rest,
                has_else,
                value_mode,
            } => IfStmt {
                cond: *cond,
                rest: rest.clone(),
                has_else: *has_else,
                value_mode: *value_mode,
            },
            While {
                cond,
                body,
                never_falls,
            } => While {
                cond: *cond,
                body: *body,
                never_falls: *never_falls,
            },
            ForOf {
                iter,
                body,
                loop_bindings,
                destructure,
                map,
            } => ForOf {
                iter: *iter,
                body: *body,
                loop_bindings: loop_bindings
                    .iter()
                    .map(|(b, t)| (*b, self.key(t)))
                    .collect(),
                destructure: *destructure,
                map: *map,
            },
            ForC {
                init,
                cond,
                update,
                body,
                binding,
            } => ForC {
                init: *init,
                cond: *cond,
                update: *update,
                body: *body,
                binding: (binding.0, self.key(&binding.1)),
            },
            Return { value } => Return { value: *value },
            When {
                scrut,
                result_ty,
                arms,
            } => When {
                scrut: *scrut,
                result_ty: result_ty.as_ref().map(|t| self.key(t)),
                arms: arms
                    .iter()
                    .map(|a| WhenArmIr {
                        pats: a.pats.iter().map(|p| self.pat(p)).collect(),
                        deferred: a.deferred.clone(),
                        body: a.body,
                    })
                    .collect(),
            },
            Break => Break,
            Continue => Continue,
            ExprStmt { expr } => ExprStmt { expr: *expr },
            ErrorStmt => ErrorStmt,
            RuntimeIntrinsic { intrinsic } => RuntimeIntrinsic {
                intrinsic: *intrinsic,
            },
        }
    }
    fn ir(&mut self, ir: &TypedIr) -> TypedIr {
        TypedIr {
            params: ir
                .params
                .iter()
                .map(|p| ParamBinding {
                    binding: p.binding,
                    ty: self.key(&p.ty),
                })
                .collect(),
            bindings: ir
                .bindings
                .iter()
                .map(|b| BindingInfo {
                    binding: b.binding,
                    name: self.name(&b.name),
                    ty: self.key(&b.ty),
                })
                .collect(),
            ret: self.key(&ir.ret),
            nodes: ir
                .nodes
                .iter()
                .map(|n| IrNodeData {
                    kind: self.kind(&n.kind),
                    ty: self.key(&n.ty),
                    expected: n.expected.as_ref().map(|t| self.key(t)),
                })
                .collect(),
            body: ir.body,
            spans: ir.spans.clone(),
            pos: ir.pos.clone(),
        }
    }
}

impl TypedIr {
    /// Re-mint every `Name` this IR carries (bindings, nodes, child
    /// IRs and the type keys beside them) into `names`.
    pub(crate) fn in_names(&self, names: &mut Interner) -> TypedIr {
        ReMint { names }.ir(self)
    }

    /// Substitute exact `GenericParamKey` leaves with concrete type args.
    pub(crate) fn substitute(
        &self,
        params: &[crate::keyed::GenericParamKey],
        type_args: &[TypeKey],
    ) -> TypedIr {
        Subst {
            params,
            args: type_args,
        }
        .ir(self)
    }
}
