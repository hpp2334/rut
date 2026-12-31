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
    AnyHandle, IdentId, SelfTyNode, TyArrayNode, TyFnNode, TyOptNode, TyPathNode, TyRef,
    TyTupleNode, TyUnionNode,
};

use rut_ast::sym;

use crate::world::File;

/// the decl layer's shared type-form vocabulary — the view
/// classification's dial (`TyView::form`). ONE node per kind, ONE form
/// per kind: the linkage (host) rides the modifier chain, never this
/// axis — `node = TyForm = verdict arm`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TyForm {
    /// `struct Name<..> { .. }` (one node, one form; the linkage
    /// derives off the modifiers)
    Struct,
    /// `interface Name<..> { fn sig(..); }` — an observed-capability
    /// declaration (signatures only; a type conforms by naming the
    /// interface on its own head, never by member shape)
    Interface,
    Enum,
    /// `intrinsic primitive <name> { .. }` — a boot primitive's surface
    /// statement (`string`/`bytes`/`opaque`); members are compiler-lowered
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
    /// `int32`, `string`, `m::Bag<T>` — the segments' interner ids (the ids
    /// compare; the world's one table makes a spelling's id global)
    /// beside the spellings rendered at mint (the one way interner law:
    /// the id compares, the text speaks — the substitution's
    /// re-render reads them), and the last segment's arguments
    Named {
        segs: Vec<IdentId>,
        texts: Vec<String>,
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
    /// damaged slot renders empty (an `Opaque` shape). `file` is the
    /// tree's OWN file — every span joins its document's text (the
    /// interner is never read backwards)
    pub(crate) fn of(file: &File, t: TyRef) -> Ty {
        Ty {
            text: render(file, t),
            shape: shape_of(file, t),
        }
    }

    /// the WRITTEN annotation — the verbatim span join beside the
    /// shape read off the tree (the node under the span's first byte;
    /// a damaged slot is `Opaque`). The bindings' and module consts'
    /// declared rows — the verbatim law.
    pub(crate) fn of_annotation(file: &File, sp: rut_ast::lexer::span::Span) -> Ty {
        let ast = file.doc.ast();
        let shape = ast
            .node_at(sp.lo)
            .and_then(ty_ref_of_any)
            .map(|t| shape_of(file, t))
            .unwrap_or(Shape::Opaque);
        Ty {
            text: file.doc.text(sp).to_string(),
            shape,
        }
    }

    /// a computed name spelled as a type — the id beside the spelling
    /// in hand (a view's own name, an owner's, a written head — the
    /// text is never read back from the id). One segment, no
    /// arguments.
    pub(crate) fn named(id: IdentId, text: impl Into<String>) -> Ty {
        let text = text.into();
        Ty {
            text: text.clone(),
            shape: Shape::Named {
                segs: vec![id],
                texts: vec![text],
                args: Vec::new(),
            },
        }
    }

    /// a fixed-vocabulary name — a well-known row's universal id
    /// beside its constant spelling. The table is pre-interned in
    /// every interner instance, so the forward lookup answers it in
    /// any session (text in, id out — the one-way door).
    pub(crate) fn named_wk(text: &'static str) -> Ty {
        Ty::named(well_known(text), text)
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

    /// the lookup head — what member/type lookup keys on: the bare
    /// head's interner id (`?Bag<int32>` → `Bag`). A multi-segment path
    /// is no bare name (no decl answers its joined spelling), and a
    /// fn type, a wrapper, or a damaged slot keys nothing — `None`
    /// answers a miss, never a wrong key.
    pub(crate) fn head_ident(&self) -> Option<IdentId> {
        match &self.shape {
            Shape::Opt(inner) => inner.head_ident(),
            Shape::Named { segs, .. } if segs.len() == 1 => segs.first().copied(),
            _ => None,
        }
    }

    /// the bare leaf's (id, spelling) — a single-segment `Named` with
    /// no arguments; `None` for anything else (a leaf is the only
    /// shape that can stand in a path segment or bind as a variable)
    pub(crate) fn leaf(&self) -> Option<(IdentId, &str)> {
        match &self.shape {
            Shape::Named { segs, texts, args } if segs.len() == 1 && args.is_empty() => {
                Some((segs[0], &texts[0]))
            }
            _ => None,
        }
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
    /// builtin generic head's decomposition, keyed on the well-known
    /// `map` id. Callers canonicalize aliases first (`type Ages =
    /// map<string, int32>` is a map too).
    pub(crate) fn map_pair(&self) -> Option<(&Ty, &Ty)> {
        let Shape::Named { segs, args, .. } = &self.shape else {
            return None;
        };
        (segs.len() == 1 && segs[0] == sym::MAP && args.len() == 2).then(|| (&args[0], &args[1]))
    }

    /// the head's generic arguments — the receiver-side substitution
    /// env (`map::<string, int32>::put` binds the primitive's `K`/`V`)
    pub(crate) fn args(&self) -> &[Ty] {
        match &self.shape {
            Shape::Named { args, .. } => args,
            _ => &[],
        }
    }

    /// expand transparent aliases: `type Ages = map<string, int32>;` reads
    /// as its target. `lookup` answers a bare name's alias target by
    /// id in the caller's scope (the world's `file_scope` for the
    /// member lanes, the inference window for display pricing) —
    /// `None` for anything that is no alias. Chains are followed,
    /// bounded so a self-referential alias stays the name it spells.
    pub(crate) fn canonical(&self, lookup: impl Fn(IdentId) -> Option<Ty>) -> Ty {
        let mut cur = self.clone();
        for _ in 0..16 {
            let Shape::Named { segs, args, .. } = &cur.shape else {
                return cur;
            };
            if segs.len() != 1 || !args.is_empty() {
                return cur;
            }
            let Some(next) = lookup(segs[0]) else {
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
    /// re-substituted (today's `apply_subst` law). The variables are
    /// the declared generics' ids (the ids compare — a written `T`
    /// and the decl's parameter are one id).
    pub(crate) fn subst(&self, map: &[(IdentId, Ty)]) -> Ty {
        if map.is_empty() {
            return self.clone();
        }
        let out = match &self.shape {
            Shape::Named { segs, texts, args } => {
                // the whole leaf is a bare bound variable — swap it
                if segs.len() == 1 && args.is_empty() {
                    if let Some((_, v)) = map.iter().find(|(v, _)| *v == segs[0]) {
                        return v.clone();
                    }
                }
                let (segs, texts): (Vec<IdentId>, Vec<String>) = segs
                    .iter()
                    .zip(texts.iter())
                    .map(|(s, t)| match map.iter().find(|(v, _)| *v == *s) {
                        // a bound segment speaks the value's own
                        // spelling; the id rides a bare leaf only (a
                        // qualified segment is no binding position)
                        Some((_, v)) => match v.leaf() {
                            Some((id, text)) => (id, text.to_string()),
                            None => (*s, t.clone()),
                        },
                        None => (*s, t.clone()),
                    })
                    .unzip();
                let args: Vec<Ty> = args.iter().map(|a| a.subst(map)).collect();
                Ty {
                    text: render_named(&texts, &args),
                    shape: Shape::Named { segs, texts, args },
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
    pub(crate) fn subst_self(&self, owner: &Ty) -> Ty {
        if !self.mentions_self() {
            return self.clone();
        }
        match &self.shape {
            Shape::Selfy => owner.clone(),
            Shape::Named { segs, texts, args } => {
                let args: Vec<Ty> = args.iter().map(|a| a.subst_self(owner)).collect();
                Ty {
                    text: render_named(texts, &args),
                    shape: Shape::Named {
                        segs: segs.clone(),
                        texts: texts.clone(),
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
    pub(crate) fn unify(&self, inferred: &Ty, vars: &[IdentId], map: &mut Vec<(IdentId, Ty)>) {
        let d = peel_opt(self);
        let i = peel_opt(inferred);
        if let Shape::Named { segs, args, .. } = &d.shape {
            if segs.len() == 1 && args.is_empty() && vars.iter().any(|v| *v == segs[0]) {
                bind_var(map, segs[0], i.clone());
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
        if ds.is_empty() || ds != isegs {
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
    pub(crate) fn mentions_any(&self, vars: &[IdentId]) -> bool {
        match &self.shape {
            Shape::Named { segs, args, .. } => {
                segs.iter().any(|s| vars.contains(s)) || args.iter().any(|a| a.mentions_any(vars))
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
pub(crate) fn bind_var(map: &mut Vec<(IdentId, Ty)>, var: IdentId, ty: Ty) {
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
fn render_named(texts: &[String], args: &[Ty]) -> String {
    let mut s = texts.join("::");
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
fn render(file: &File, t: TyRef) -> String {
    let ast = file.doc.ast();
    match t {
        TyRef::Path(h) => {
            let d = h.get(ast);
            let texts: Vec<String> = d
                .segs
                .iter()
                .map(|sg| file.doc.text(sg.name.span).to_string())
                .collect();
            let args: Vec<Ty> = d
                .segs
                .last()
                .map(|last| last.generics.iter().map(|&g| Ty::of(file, g)).collect())
                .unwrap_or_default();
            render_named(&texts, &args)
        }
        // the prefix spelling renders with its payload: `?int32`, `??string`
        // (matches symbols.rs's `ty_text` — the memo all three renderers
        // must carry)
        TyRef::Opt(h) => format!("?{}", render(file, h.get(ast).inner)),
        TyRef::Array(h) => format!("[{}]", render(file, h.get(ast).elem)),
        // a written tuple annotation renders as written — `-> (opaque,
        // string)` used to render empty, which leaked `: `-style hints and
        // hovers (the inlay phase's find)
        TyRef::Tuple(h) => render_joined(
            &h.get(ast)
                .elems
                .iter()
                .map(|&e| Ty::of(file, e))
                .collect::<Vec<_>>(),
            "(",
            ")",
            ", ",
        ),
        TyRef::Union(h) => render_joined(
            &h.get(ast)
                .elems
                .iter()
                .map(|&e| Ty::of(file, e))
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
            let params: Vec<Ty> = d.params.iter().map(|&p| Ty::of(file, p)).collect();
            // an omitted return is STRUCTURE (`None`) — the nil row,
            // exactly what the parse's synthesized path spelled
            let ret = d
                .ret
                .map(|r| Ty::of(file, r))
                .unwrap_or_else(|| Ty::named_wk("nil"));
            render_fn(&params, &ret)
        }
        // a damaged slot spells nothing
        _ => String::new(),
    }
}

/// the shape read off the tree — the segments (ids beside their
/// mint-time spellings), the wrappers, the `Self` word, a fn type's
/// parts; a damaged slot stays `Opaque` (kept for display, never
/// decomposed)
fn shape_of(file: &File, t: TyRef) -> Shape {
    let ast = file.doc.ast();
    match t {
        TyRef::Path(h) => {
            let d = h.get(ast);
            let (segs, texts): (Vec<IdentId>, Vec<String>) = d
                .segs
                .iter()
                .map(|sg| (sg.name.ident, file.doc.text(sg.name.span).to_string()))
                .unzip();
            let args = d
                .segs
                .last()
                .map(|last| last.generics.iter().map(|&g| Ty::of(file, g)).collect())
                .unwrap_or_default();
            Shape::Named { segs, texts, args }
        }
        TyRef::Opt(h) => Shape::Opt(Box::new(Ty::of(file, h.get(ast).inner))),
        TyRef::Array(h) => Shape::Array(Box::new(Ty::of(file, h.get(ast).elem))),
        TyRef::Tuple(h) => Shape::Tuple(
            h.get(ast)
                .elems
                .iter()
                .map(|&e| Ty::of(file, e))
                .collect::<Vec<_>>(),
        ),
        TyRef::Union(h) => Shape::Union(
            h.get(ast)
                .elems
                .iter()
                .map(|&e| Ty::of(file, e))
                .collect::<Vec<_>>(),
        ),
        TyRef::Self_(_) => Shape::Selfy,
        TyRef::Fn(h) => {
            let d = h.get(ast);
            Shape::Fn {
                params: d.params.iter().map(|&p| Ty::of(file, p)).collect(),
                ret: Box::new(
                    d.ret
                        .map(|r| Ty::of(file, r))
                        .unwrap_or_else(|| Ty::named_wk("nil")),
                ),
            }
        }
        // a typeof annotation is display-only — the operand's shape is
        // the decl's, not a named wrapper this renderer decomposes
        TyRef::Error(_) => Shape::Opaque,
    }
}

/// a fn type's rendering — `fn(A, B) -> R`
fn render_fn(params: &[Ty], ret: &Ty) -> String {
    format!(
        "function({}) -> {}",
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

/// the fixed vocabulary's universal id — the well-known table is
/// pre-interned in every interner instance (the same spelling carries
/// the same id in any session), so a fresh table's forward lookup
/// answers the constant spelling (text in, id out — the one-way door;
/// nothing reads a name back)
pub(crate) fn well_known(text: &str) -> IdentId {
    static WK: std::sync::OnceLock<rut_ast::Interner> = std::sync::OnceLock::new();
    WK.get_or_init(rut_ast::Interner::new)
        .lookup(text)
        .expect("a fixed-vocabulary spelling is a well-known row")
}
