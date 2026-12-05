//! L4 — types are values. A display type is a [`Ty`]: its verbatim
//! spelling beside the [`Shape`] read off the tree. Nothing re-parses
//! a type from its own spelling — the substitution, the structural
//! match, and the lookup heads all walk the shape; the text is the
//! rendering (a `Display`), never an input.
//!
//! Two construction sites: [`Ty::of`] renders a tree node by the
//! `ty_src` rules (path segments join `::`, generics join `, `, the
//! opt prefix spells `?`, unions join ` | `), and [`Ty::of_annotation`]
//! carries the WRITTEN annotation's verbatim span join beside its tree
//! shape (the bindings' declared rows — the verbatim law). A call-site
//! generic argument's `text` is the verbatim source slice (the
//! inference's own law), so as-written types render exactly as today.

use rut_ast::{
    AnyHandle, Ast, ExprRef, SelfTyNode, TyArrayNode, TyFnNode, TyOptNode, TyPathNode, TyRef,
    TyTupleNode, TyUnionNode,
};

use crate::world::File;

/// the decl layer's shared type-form vocabulary — the view
/// classification's dial (`TyView::form`). ONE node per kind, ONE form
/// per kind: the linkage (host) rides the modifier chain, never this
/// axis — `node = TyForm = verdict arm`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TyForm {
    /// `struct Name<..> { .. }` (one node, one form; the linkage derives
    /// off the modifiers — a `host struct` included)
    Struct,
    /// `interface Name<..> { fn sig(..); }` — an observed-capability
    /// declaration (signatures only; a type conforms by naming the
    /// interface on its own head, never by member shape)
    Interface,
    Enum,
    /// `primitive <name> { .. }` — a boot primitive's surface statement
    /// (`str`/`bytes`/`opaque`); members are compiler-lowered
    Primitive,
    /// `type X = A;` — a transparent alias
    Alias,
}

/// a display type: its verbatim spelling beside the shape read off
/// the tree. Never re-parsed from `text`.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Ty {
    pub text: String,
    pub shape: Shape,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Shape {
    /// `i32`, `str`, `m::Bag<T>` — the segments and the last segment's arguments
    Named {
        segs: Vec<String>,
        args: Vec<Ty>,
    },
    Opt(Box<Ty>),
    Array(Box<Ty>),
    Tuple(Vec<Ty>),
    Union(Vec<Ty>),
    Selfy,
    /// `fn(A, B) -> R` — a fn type, decomposed (never `Opaque`)
    Fn {
        params: Vec<Ty>,
        ret: Box<Ty>,
    },
    /// a spelling kept for display but not decomposed (a damaged slot)
    Opaque,
}

impl Ty {
    /// from the tree, rendered by today's `ty_src` rules — path
    /// segments join `::`, the last segment's generics join `, `, the
    /// opt prefix spells `?`, arrays `[t]`, tuples `(a, b)`, unions
    /// `a | b`, `Self` its own word, a fn type `fn(A, B) -> R`; a
    /// damaged slot renders empty (an `Opaque` shape)
    pub(crate) fn of(ast: &Ast, t: TyRef) -> Ty {
        Ty {
            text: render(ast, t),
            shape: shape_of(ast, t),
        }
    }

    /// the WRITTEN annotation — the verbatim span join beside the
    /// shape read off the tree (the node under the span's first byte;
    /// a damaged slot is `Opaque`). The bindings' and module consts'
    /// declared rows — the verbatim law.
    pub(crate) fn of_annotation(file: &File, sp: rut_lexer::span::Span) -> Ty {
        let ast = file.doc.ast();
        let shape = ast
            .node_at(sp.lo)
            .and_then(ty_ref_of_any)
            .map(|t| shape_of(ast, t))
            .unwrap_or(Shape::Opaque);
        Ty {
            text: file.doc.text(sp).to_string(),
            shape,
        }
    }

    /// a computed name spelled as a type — the literals' primitives,
    /// `self`'s enclosing type, a declaring view's bare name. One
    /// segment, no arguments.
    pub(crate) fn named(name: &str) -> Ty {
        Ty {
            text: name.to_string(),
            shape: Shape::Named {
                segs: vec![name.to_string()],
                args: Vec::new(),
            },
        }
    }

    /// a fn type built from parts — the member value's inferred type
    pub(crate) fn fn_ty(params: Vec<Ty>, ret: Ty) -> Ty {
        Ty {
            text: render_fn(&params, &ret),
            shape: Shape::Fn {
                params,
                ret: Box::new(ret),
            },
        }
    }

    /// the lookup head — what member lookup keys on: `?Bag<i32>` →
    /// `Bag`, `m::Counter` → `m::Counter` (today's `head_of_ty`: the
    /// `?` peeled, the path joined, the generic arguments cut).
    /// Display keeps the full text; only lookups cut it down. A
    /// `String`, not a `&str`: the multi-segment join has no borrowed
    /// home in the shape.
    pub(crate) fn head(&self) -> String {
        match &self.shape {
            Shape::Opt(inner) => inner.head(),
            Shape::Named { segs, .. } => segs.join("::"),
            // no type decl answers the head `fn` — member lookup on a
            // fn value stays a miss
            Shape::Fn { .. } => "fn".to_string(),
            _ => self.text.clone(),
        }
    }

    /// the head as its own value — the lookup key carried as a `Ty`
    /// (single segment, so the qualified lane cannot fire on it): the
    /// module-const and inferred-expr receiver lanes key the HEAD only,
    /// never the qualified walk.
    pub(crate) fn headed(&self) -> Ty {
        Ty::named(&self.head())
    }

    /// `?T` → `T`; the await lane's strict head refuses to peel (the
    /// engine rejects awaiting an optional future)
    pub(crate) fn opt_inner(&self) -> Option<&Ty> {
        match &self.shape {
            Shape::Opt(inner) => Some(inner),
            _ => None,
        }
    }

    /// the map spelling's key/value (`map<K, V>` → `(K, V)`) — the
    /// builtin generic head's decomposition. Callers canonicalize
    /// aliases first (`type Ages = map<str, i32>` is a map too).
    pub(crate) fn map_pair(&self) -> Option<(&Ty, &Ty)> {
        let Shape::Named { segs, args } = &self.shape else {
            return None;
        };
        (segs.len() == 1 && segs[0] == "map" && args.len() == 2).then(|| (&args[0], &args[1]))
    }

    /// the head's generic arguments — the receiver-side substitution
    /// env (`map<str, i32>::put` binds the primitive's `K`/`V`)
    pub(crate) fn args(&self) -> &[Ty] {
        match &self.shape {
            Shape::Named { args, .. } => args,
            _ => &[],
        }
    }

    /// expand transparent aliases: `type Ages = map<str, i32>;` reads
    /// as its target. `lookup` answers a bare name's alias target in
    /// the caller's scope (the world's `file_scope` for the member
    /// lanes, the inference window for display pricing) — `None` for
    /// anything that is no alias. Chains are followed, bounded so a
    /// self-referential alias stays the name it spells.
    pub(crate) fn canonical(&self, lookup: impl Fn(&str) -> Option<Ty>) -> Ty {
        let mut cur = self.clone();
        for _ in 0..16 {
            let Shape::Named { segs, args } = &cur.shape else {
                return cur;
            };
            if segs.len() != 1 || !args.is_empty() {
                return cur;
            }
            let Some(next) = lookup(&segs[0]) else {
                return cur;
            };
            cur = next;
        }
        cur
    }

    /// `Future<X>` → `X`, `[X]` → `X` — the element type of a sequence
    /// (the survey's for-of rule) and the await unwrap's first
    /// argument. The `?` peel rides along; `None` when the shape
    /// spells no element
    pub(crate) fn first_arg(&self) -> Option<&Ty> {
        match &self.shape {
            Shape::Opt(inner) => inner.first_arg(),
            Shape::Array(inner) => Some(inner),
            Shape::Named { args, .. } => args.first(),
            _ => None,
        }
    }

    /// replace each bound variable — a whole `Named` leaf (a bare
    /// single-segment name) or a bare segment — with its bound value;
    /// re-renders generics joined `, ` and paths joined `::`. One
    /// pass: a substituted value is embedded verbatim, never
    /// re-substituted (today's `apply_subst` law)
    pub(crate) fn subst(&self, map: &[(String, Ty)]) -> Ty {
        if map.is_empty() {
            return self.clone();
        }
        let out = match &self.shape {
            Shape::Named { segs, args } => {
                // the whole leaf is a bare bound variable — swap it
                if segs.len() == 1 && args.is_empty() {
                    if let Some((_, v)) = map.iter().find(|(v, _)| v == &segs[0]) {
                        return v.clone();
                    }
                }
                let segs: Vec<String> = segs
                    .iter()
                    .map(|s| match map.iter().find(|(v, _)| v == s) {
                        Some((_, v)) => v.text.clone(),
                        None => s.clone(),
                    })
                    .collect();
                let args: Vec<Ty> = args.iter().map(|a| a.subst(map)).collect();
                Ty {
                    text: render_named(&segs, &args),
                    shape: Shape::Named { segs, args },
                }
            }
            Shape::Opt(inner) => {
                let inner = inner.subst(map);
                Ty {
                    text: format!("?{}", inner.text),
                    shape: Shape::Opt(Box::new(inner)),
                }
            }
            Shape::Array(inner) => {
                let inner = inner.subst(map);
                Ty {
                    text: format!("[{}]", inner.text),
                    shape: Shape::Array(Box::new(inner)),
                }
            }
            Shape::Tuple(elems) => {
                let elems: Vec<Ty> = elems.iter().map(|e| e.subst(map)).collect();
                Ty {
                    text: render_joined(&elems, "(", ")", ", "),
                    shape: Shape::Tuple(elems),
                }
            }
            Shape::Union(elems) => {
                let elems: Vec<Ty> = elems.iter().map(|e| e.subst(map)).collect();
                Ty {
                    text: render_joined(&elems, "", "", " | "),
                    shape: Shape::Union(elems),
                }
            }
            Shape::Fn { params, ret } => {
                let params: Vec<Ty> = params.iter().map(|p| p.subst(map)).collect();
                let ret = ret.subst(map);
                Ty {
                    text: render_fn(&params, &ret),
                    shape: Shape::Fn {
                        params,
                        ret: Box::new(ret),
                    },
                }
            }
            // `Self` spells itself; an opaque slot keeps its spelling
            Shape::Selfy | Shape::Opaque => return self.clone(),
        };
        if out.text == self.text {
            // nothing substituted — the spelling stays verbatim
            return self.clone();
        }
        out
    }

    /// replace every `Self` in the shape with `owner` — an impl
    /// member's `Self` names its owning type (the compiler's law).
    /// Wrappers and nested generics are walked, so `?Self`, `[Self]`,
    /// and `Box<Self>` all render the owner
    pub(crate) fn subst_self(&self, owner: &str) -> Ty {
        if !self.mentions_self() {
            return self.clone();
        }
        match &self.shape {
            Shape::Selfy => Ty::named(owner),
            Shape::Named { segs, args } => {
                let args: Vec<Ty> = args.iter().map(|a| a.subst_self(owner)).collect();
                Ty {
                    text: render_named(segs, &args),
                    shape: Shape::Named {
                        segs: segs.clone(),
                        args,
                    },
                }
            }
            Shape::Opt(inner) => {
                let inner = inner.subst_self(owner);
                Ty {
                    text: format!("?{}", inner.text),
                    shape: Shape::Opt(Box::new(inner)),
                }
            }
            Shape::Array(inner) => {
                let inner = inner.subst_self(owner);
                Ty {
                    text: format!("[{}]", inner.text),
                    shape: Shape::Array(Box::new(inner)),
                }
            }
            Shape::Tuple(elems) => {
                let elems: Vec<Ty> = elems.iter().map(|e| e.subst_self(owner)).collect();
                Ty {
                    text: render_joined(&elems, "(", ")", ", "),
                    shape: Shape::Tuple(elems),
                }
            }
            Shape::Union(elems) => {
                let elems: Vec<Ty> = elems.iter().map(|e| e.subst_self(owner)).collect();
                Ty {
                    text: render_joined(&elems, "", "", " | "),
                    shape: Shape::Union(elems),
                }
            }
            Shape::Fn { params, ret } => {
                let params: Vec<Ty> = params.iter().map(|p| p.subst_self(owner)).collect();
                let ret = ret.subst_self(owner);
                Ty {
                    text: render_fn(&params, &ret),
                    shape: Shape::Fn {
                        params,
                        ret: Box::new(ret),
                    },
                }
            }
            Shape::Opaque => self.clone(),
        }
    }

    /// does the shape spell `Self` anywhere? — the walk gate
    /// [`subst_self`](Self::subst_self) rides
    fn mentions_self(&self) -> bool {
        match &self.shape {
            Shape::Selfy => true,
            Shape::Named { args, .. } => args.iter().any(Self::mentions_self),
            Shape::Opt(inner) | Shape::Array(inner) => inner.mentions_self(),
            Shape::Tuple(elems) | Shape::Union(elems) => elems.iter().any(Self::mentions_self),
            Shape::Fn { params, ret } => {
                params.iter().any(Self::mentions_self) || ret.mentions_self()
            }
            Shape::Opaque => false,
        }
    }

    /// one first-order structural match: heads equal, generic arity
    /// equal, non-var text equal (today's `unify`). A bare variable
    /// binds whatever the arg inferred; later occurrences of a bound
    /// variable don't re-check — the honesty rides the residual rule
    pub(crate) fn unify(&self, inferred: &Ty, vars: &[String], map: &mut Vec<(String, Ty)>) {
        let d = peel_opt(self);
        let i = peel_opt(inferred);
        if let Shape::Named { segs, args } = &d.shape {
            if segs.len() == 1 && args.is_empty() && vars.iter().any(|v| v == &segs[0]) {
                bind_var(map, segs[0].clone(), i.clone());
                return;
            }
        }
        if let (Shape::Array(di), Shape::Array(ii)) = (&d.shape, &i.shape) {
            di.unify(ii, vars, map);
            return;
        }
        let (
            Shape::Named {
                segs: ds,
                args: dargs,
                ..
            },
            Shape::Named {
                segs: isegs,
                args: iargs,
                ..
            },
        ) = (&d.shape, &i.shape)
        else {
            return;
        };
        if ds.is_empty() || ds.join("::") != isegs.join("::") {
            return;
        }
        if !dargs.is_empty() && !iargs.is_empty() && dargs.len() == iargs.len() {
            for (a, b) in dargs.iter().zip(iargs.iter()) {
                a.unify(b, vars, map);
            }
        }
    }

    /// does any of `vars` occur as a whole name in the shape? The
    /// residual check's walk (today's `mentions_var` on text)
    pub(crate) fn mentions_any(&self, vars: &[String]) -> bool {
        match &self.shape {
            Shape::Named { segs, args } => {
                segs.iter().any(|s| vars.iter().any(|v| v == s))
                    || args.iter().any(|a| a.mentions_any(vars))
            }
            Shape::Opt(inner) | Shape::Array(inner) => inner.mentions_any(vars),
            Shape::Tuple(elems) | Shape::Union(elems) => elems.iter().any(|e| e.mentions_any(vars)),
            Shape::Fn { params, ret } => {
                params.iter().any(|p| p.mentions_any(vars)) || ret.mentions_any(vars)
            }
            // `Self` names no variable; an opaque slot spells no tree
            // names (its text is empty by construction)
            Shape::Selfy | Shape::Opaque => false,
        }
    }
}

impl std::fmt::Display for Ty {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text)
    }
}

/// first binding wins — a variable already bound keeps its first type
pub(crate) fn bind_var(map: &mut Vec<(String, Ty)>, var: String, ty: Ty) {
    if !map.iter().any(|(v, _)| *v == var) {
        map.push((var, ty));
    }
}

/// the `?` peels, all of them — the leading-question marks today's
/// text trim stripped
fn peel_opt(t: &Ty) -> &Ty {
    let mut cur = t;
    while let Shape::Opt(inner) = &cur.shape {
        cur = inner;
    }
    cur
}

/// a path's rendering — segments join `::`, the arguments join `, `
fn render_named(segs: &[String], args: &[Ty]) -> String {
    let mut s = segs.join("::");
    if !args.is_empty() {
        s.push_str(&format!(
            "<{}>",
            args.iter()
                .map(|a| a.text.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    s
}

fn render_joined(elems: &[Ty], open: &str, close: &str, sep: &str) -> String {
    let mut s = String::from(open);
    s.push_str(
        &elems
            .iter()
            .map(|e| e.text.as_str())
            .collect::<Vec<_>>()
            .join(sep),
    );
    s.push_str(close);
    s
}

/// display text of a type node — the alias hover's `type X = <target>`;
/// path segments join with `::` (the name-resolution law's spelling —
/// a `.` would read value access)
fn render(ast: &Ast, t: TyRef) -> String {
    match t {
        TyRef::Path(h) => {
            let d = h.get(ast);
            let segs: Vec<String> = d
                .segs
                .iter()
                .map(|sg| ast.name(sg.name.ident).to_string())
                .collect();
            let args: Vec<Ty> = d
                .segs
                .last()
                .map(|last| last.generics.iter().map(|&g| Ty::of(ast, g)).collect())
                .unwrap_or_default();
            render_named(&segs, &args)
        }
        // the prefix spelling renders with its payload: `?i32`, `??str`
        // (matches symbols.rs's `ty_text` — the memo all three renderers
        // must carry)
        TyRef::Opt(h) => format!("?{}", render(ast, h.get(ast).inner)),
        TyRef::Array(h) => format!("[{}]", render(ast, h.get(ast).elem)),
        // a written tuple annotation renders as written — `-> (opaque,
        // str)` used to render empty, which leaked `: `-style hints and
        // hovers (the inlay phase's find)
        TyRef::Tuple(h) => render_joined(
            &h.get(ast)
                .elems
                .iter()
                .map(|&e| Ty::of(ast, e))
                .collect::<Vec<_>>(),
            "(",
            ")",
            ", ",
        ),
        TyRef::Union(h) => render_joined(
            &h.get(ast)
                .elems
                .iter()
                .map(|&e| Ty::of(ast, e))
                .collect::<Vec<_>>(),
            "",
            "",
            " | ",
        ),
        // the enclosing type's own spelling (mirrors symbols.rs's
        // `ty_text` — the memo all three renderers carry): a residual
        // render shows the written word, never silent empty. Member
        // lookups key on it and miss — no type is NAMED `Self`
        TyRef::Self_(_) => "Self".to_string(),
        // a fn type renders its parts — `fn(A, B) -> R` (the member
        // value's inferred spelling)
        TyRef::Fn(h) => {
            let d = h.get(ast);
            let params: Vec<Ty> = d.params.iter().map(|&p| Ty::of(ast, p)).collect();
            render_fn(&params, &Ty::of(ast, d.ret))
        }
        // the operand spelled as written (a path is the whole grammar a
        // clean annotation can carry); anything else spells nothing
        TyRef::Typeof(h) => {
            let e = h.get(ast).expr;
            match e {
                ExprRef::Path(ph) => format!(
                    "typeof {}",
                    ph.get(ast)
                        .segs
                        .iter()
                        .map(|sg| ast.name(sg.name.ident).to_string())
                        .collect::<Vec<_>>()
                        .join("::")
                ),
                _ => String::new(),
            }
        }
        // a damaged slot spells nothing
        _ => String::new(),
    }
}

/// the shape read off the tree — the segments, the wrappers, the
/// `Self` word, a fn type's parts; a damaged slot stays `Opaque`
/// (kept for display, never decomposed)
fn shape_of(ast: &Ast, t: TyRef) -> Shape {
    match t {
        TyRef::Path(h) => {
            let d = h.get(ast);
            let segs = d
                .segs
                .iter()
                .map(|sg| ast.name(sg.name.ident).to_string())
                .collect();
            let args = d
                .segs
                .last()
                .map(|last| last.generics.iter().map(|&g| Ty::of(ast, g)).collect())
                .unwrap_or_default();
            Shape::Named { segs, args }
        }
        TyRef::Opt(h) => Shape::Opt(Box::new(Ty::of(ast, h.get(ast).inner))),
        TyRef::Array(h) => Shape::Array(Box::new(Ty::of(ast, h.get(ast).elem))),
        TyRef::Tuple(h) => Shape::Tuple(
            h.get(ast)
                .elems
                .iter()
                .map(|&e| Ty::of(ast, e))
                .collect::<Vec<_>>(),
        ),
        TyRef::Union(h) => Shape::Union(
            h.get(ast)
                .elems
                .iter()
                .map(|&e| Ty::of(ast, e))
                .collect::<Vec<_>>(),
        ),
        TyRef::Self_(_) => Shape::Selfy,
        TyRef::Fn(h) => {
            let d = h.get(ast);
            Shape::Fn {
                params: d.params.iter().map(|&p| Ty::of(ast, p)).collect(),
                ret: Box::new(Ty::of(ast, d.ret)),
            }
        }
        // a typeof annotation is display-only — the operand's shape is
        // the decl's, not a named wrapper this renderer decomposes
        TyRef::Typeof(_) => Shape::Opaque,
        TyRef::Error(_) => Shape::Opaque,
    }
}

/// a fn type's rendering — `fn(A, B) -> R`
fn render_fn(params: &[Ty], ret: &Ty) -> String {
    format!(
        "fn({}) -> {}",
        params
            .iter()
            .map(|p| p.text.as_str())
            .collect::<Vec<_>>()
            .join(", "),
        ret.text
    )
}

/// the type node under an `AnyHandle` — the annotation shape's probe
/// (`node_at` answers the deepest node at a byte; the downcast ladder
/// reads whether it is a type)
fn ty_ref_of_any(h: AnyHandle) -> Option<TyRef> {
    if let Some(h) = h.downcast::<TyPathNode>() {
        return Some(TyRef::Path(h));
    }
    if let Some(h) = h.downcast::<SelfTyNode>() {
        return Some(TyRef::Self_(h));
    }
    if let Some(h) = h.downcast::<TyFnNode>() {
        return Some(TyRef::Fn(h));
    }
    if let Some(h) = h.downcast::<TyOptNode>() {
        return Some(TyRef::Opt(h));
    }
    if let Some(h) = h.downcast::<TyArrayNode>() {
        return Some(TyRef::Array(h));
    }
    if let Some(h) = h.downcast::<TyTupleNode>() {
        return Some(TyRef::Tuple(h));
    }
    if let Some(h) = h.downcast::<TyUnionNode>() {
        return Some(TyRef::Union(h));
    }
    None
}
