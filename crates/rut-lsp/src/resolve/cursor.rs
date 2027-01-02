//! The one classification of what sits under a caret (law L3). Every
//! feature asks [`cursor`] and matches the answer; the order below is
//! binding, and only one step can match a node:
//!
//! 1. the caret's node — the boundary convention
//!    ([`crate::world::File::node_at_caret`]); an error fence names
//!    nothing;
//! 2. the `Self` spellings;
//! 3. a declaring name under the caret — a node decl ([`Def::Node`])
//!    or a binding row ([`Def::Binding`]);
//! 4. an import edge's clause name or specifier — a specifier
//!    resolves to `Def::Module`;
//! 5. a member node at its member position (a method call, a field
//!    access — the typing edge carries no member yet);
//! 6. a multi-segment `::` path, value or type position; a pattern path
//!    names its head's type and its tail's member;
//! 7. a name position (a lone path segment, a record-literal label —
//!    which carries its literal — a single type-slot segment);
//! 8. otherwise nothing — a keyword, an operator, whitespace.
//!
//! The token residue lives in the file record's `name_at` (the
//! index-lands-on-a-fence composition) — no token scans here.

use rut_ast::{
    AnyHandle, ExprRef, ForCNode, ForOfNode, IdentId, ImportClause, ImportNode, LetStmtNode, Name,
    ParamNode, PatPathNode, PathNode, PathSeg, RecordLitNode, SelfNode, SelfTyNode, TyPathNode,
};

use rut_ast::lexer::span::Span;

use super::def::{decl_ident, Def};
use crate::doc::on_name;
use crate::world::{FileId, World};

/// a member door's receiver — the node-derived spelling: the receiver
/// expression (a method/field access), or the `::` path segment
/// immediately before the member (the tree's own `Name` — the id
/// compares, the span renders; a bare id names no text)
#[derive(Clone, Copy)]
pub(crate) enum Recv {
    Expr(ExprRef),
    Seg(Name),
}

/// where in an import edge the caret sits
#[derive(Clone, Copy)]
pub(crate) enum ImportAt {
    /// a named clause's imported name — the target's exported name
    Name(usize),
    /// a named clause's alias — the LOCAL name (`a as b`'s `b`)
    Alias(usize),
    /// the specifier literal
    Specifier,
}

/// what sits under the caret — the only classification, every feature
#[derive(Clone)]
pub(crate) enum Cursor {
    /// the caret rides a declaring name: param, let, loop var, field,
    /// enum member, module const, fn, method, type, alias
    Decl(Def),
    /// an import edge's own spans — the clause names, or the specifier
    Import { node: AnyHandle, at: ImportAt },
    /// a `::` path, value or type position; the last segment is the tail
    Path {
        node: AnyHandle,
        /// the path's segments as the tree's ids
        segs: Vec<IdentId>,
        at: usize,
        is_ty: bool,
    },
    /// `recv.member`, or `recv.` with the member still being typed
    Member {
        node: AnyHandle,
        recv: Recv,
        /// the member as written (the tree's own `Name`) — `None` is
        /// the typing edge (`recv.` with nothing typed yet)
        name: Option<Name>,
    },
    /// a name position: a lone path segment, a record-literal label,
    /// a type-slot segment
    Name {
        id: IdentId,
        span: Span,
        /// the slot's position flag — the completion edges key on it
        /// (the qualified/bare shapes) and the quick-fix lane picks
        /// its import slot with it; the hover lanes key on the name
        /// either way
        is_ty: bool,
        /// the record literal the name is a field label of (`Some`),
        /// else `None` — the label lane's member door keys on it
        field_of: Option<AnyHandle>,
    },
    Selfy {
        /// the type spelling flag — the cursor carries what the tree
        /// records; hover re-derives the node kind (the two `Self`
        /// spellings share the flag, their answers differ)
        #[allow(dead_code)]
        is_ty: bool,
        span: Span,
    },
    /// a keyword, an operator, whitespace, an error fence
    Nothing,
}

/// the classification of the node the caret rides — `w` is the
/// session's world, `file` the queried file. The boundary convention:
/// the caret on the byte where a name's NEXT character would sit
/// still reads that name — whatever sits there (`(`, `;`, whitespace,
/// or the DOT that ends a receiver: `p.|bump()` answers the receiver,
/// the single-segment Name arm carrying no position check of its
/// own). The probe: the byte under the caret first; when THAT byte's
/// node names nothing (the byte sits in the statement's own span — a
/// name's end byte rides the stmt the name ends), the node the byte
/// BEFORE belongs to, the caret unchanged — the same convention, one
/// node deeper.
pub(crate) fn cursor(w: &World, file: FileId, pos: u32) -> Cursor {
    let d = w.file(file);
    let ast = d.doc.ast();
    let c = classify(w, file, ast, d.index.node_at(pos), pos);
    if !matches!(c, Cursor::Nothing) {
        return c;
    }
    let back = pos.checked_sub(1).and_then(|p| d.index.node_at(p));
    classify(w, file, ast, back, pos)
}

/// one probe node's classification at the caret `pos` — [`cursor`]'s
/// body (the node and the caret are independent: the probe may walk
/// back while the caret stays)
fn classify(w: &World, file: FileId, ast: &rut_ast::Ast, h: Option<AnyHandle>, pos: u32) -> Cursor {
    // 1. the caret's node. The fence residue names nothing.
    let Some(h) = h else {
        return Cursor::Nothing;
    };
    if h.is::<rut_ast::ErrorNode>() {
        return Cursor::Nothing;
    }
    // 2. the Self spellings — the type slot and the receiver/node
    if let Some(t) = h.downcast::<SelfTyNode>() {
        return Cursor::Selfy {
            is_ty: true,
            span: t.get(ast).span,
        };
    }
    if let Some(s) = h.downcast::<SelfNode>() {
        return Cursor::Selfy {
            is_ty: false,
            span: s.get(ast).span,
        };
    }
    // 3. a declaring name under the caret — node decls and binding rows
    if let Some(c) = decl_at(w, file, ast, h, pos) {
        return c;
    }
    // 4. an import edge's own spans — the clause names, then the
    //    specifier
    if let Some(uh) = h.downcast::<ImportNode>() {
        let ud = uh.get(ast);
        if let ImportClause::Named(names) = &ud.clause {
            for (i, n) in names.iter().enumerate() {
                if on_name(n.name.span, pos) {
                    return Cursor::Import {
                        node: h,
                        at: ImportAt::Name(i),
                    };
                }
                if let Some(a) = n.alias {
                    if on_name(a.span, pos) {
                        return Cursor::Import {
                            node: h,
                            at: ImportAt::Alias(i),
                        };
                    }
                }
            }
        } else if let ImportClause::Namespace(n) = &ud.clause {
            if on_name(n.span, pos) {
                // the namespace name rides the Name arm — the clause
                // decides downstream whether it names a namespace
                return Cursor::Import {
                    node: h,
                    at: ImportAt::Name(0),
                };
            }
        }
        if on_name(ud.spec.span, pos) {
            return Cursor::Import {
                node: h,
                at: ImportAt::Specifier,
            };
        }
        // the cursor rides a keyword or a brace — no name position
        return Cursor::Nothing;
    }
    // 5. a member node at its member position — a METHOD CALL or a
    //    FIELD ACCESS (a `::` path's tail is the qualified lane's
    //    member position — step 6 keeps it a Path; the walk's path arm
    //    keys the member law on the path's own receiver). The typing
    //    edge carries no member yet. The derivation is [`member_pos`]'s
    //    one body — the path shape is read by the member door, never
    //    here.
    if h.is::<rut_ast::MethodNode>() || h.is::<rut_ast::FieldNode>() {
        if let Some((member, recv)) = member_pos(ast, h, pos) {
            return Cursor::Member {
                node: h,
                recv,
                name: member,
            };
        }
    }
    // 6. a multi-segment path — value and type slots alike
    if let Some((segs_data, is_ty)) = path_segs(ast, h) {
        if segs_data.len() >= 2 {
            if let Some(k) = segs_data.iter().position(|n| on_name(n.span, pos)) {
                return Cursor::Path {
                    node: h,
                    segs: segs_data.iter().map(|n| n.ident).collect(),
                    at: k,
                    is_ty,
                };
            }
            // between segments (`::`) — no name position
            return Cursor::Nothing;
        }
        // a single segment: the name position (step 7) — a data record
        // literal's explicit key is still a field label even though the
        // key expression is now its own child node
        let n = segs_data[0];
        return Cursor::Name {
            id: n.ident,
            span: n.span,
            is_ty,
            field_of: record_key_field_of(w, file, ast, h, n.span),
        };
    }
    // 7. a record-literal field label — a bare key's `field` rides
    //    the literal as data (no node of its own). The head type
    //    decides the key's meaning: a DATA literal's key is a field
    //    label (the member lane), a MAP literal's key is a value use
    //    (the name lanes), aliases included.
    if let Some(sl) = h.downcast::<RecordLitNode>() {
        let is_map = crate::resolve::member::record_lit_is_map(w, file, sl.any());
        for fi in &sl.get(ast).fields {
            if let Some(f) = fi.field {
                if on_name(f.span, pos) {
                    return Cursor::Name {
                        id: f.ident,
                        span: f.span,
                        is_ty: false,
                        field_of: (!is_map).then(|| sl.any()),
                    };
                }
            }
        }
        return Cursor::Nothing;
    }
    // 8. a keyword, an operator, whitespace
    Cursor::Nothing
}

/// the data-record literal whose explicit key this path node spells —
/// a `key: value` label names a field, never a value binding. A map
/// key and a shorthand entry stay ordinary value uses.
fn record_key_field_of(
    w: &World,
    file: FileId,
    ast: &rut_ast::Ast,
    h: AnyHandle,
    span: Span,
) -> Option<AnyHandle> {
    if !h.is::<PathNode>() {
        return None;
    }
    let lit = w.file(file).index.parent(h)?;
    let rl = lit.downcast::<RecordLitNode>()?;
    let keyed = rl
        .get(ast)
        .fields
        .iter()
        .any(|fi| fi.colon && fi.key.any() == h && fi.field.is_some_and(|f| f.span == span));
    if !keyed || crate::resolve::member::record_lit_is_map(w, file, lit) {
        return None;
    }
    Some(lit)
}

/// step 3 — the declaring name the cursor rides: a node decl wraps as
/// [`Def::Node`], a binding row's decl ident as [`Def::Binding`].
/// `None` = the node is no decl (or the cursor is off its name).
fn decl_at(w: &World, file: FileId, ast: &rut_ast::Ast, h: AnyHandle, pos: u32) -> Option<Cursor> {
    // the node decls — the type decls, aliases, fns, methods, fields,
    // enum members, module consts, and the `mod` edges
    if let Some((_, sp)) = decl_ident(ast, h) {
        if on_name(sp, pos) {
            return Some(Cursor::Decl(Def::Node { file, node: h }));
        }
        return None;
    }
    // the binding layer's decls: a param/let/loop-var whose NAME the
    // cursor rides is its own declaration (params sit before their
    // scope, so the scope-containment resolve can't see them)
    let binding = |sp: Span| -> Option<Cursor> {
        if !on_name(sp, pos) {
            return None;
        }
        // the row whose decl ident the caret rides — the locals pass
        // derives one per declared name, from this same tree
        let row = w
            .file(file)
            .locals
            .rows()
            .iter()
            .position(|b| b.name.span == sp)?;
        Some(Cursor::Decl(Def::Binding { file, row }))
    };
    if let Some(p) = h.downcast::<ParamNode>() {
        return binding(p.get(ast).name.span);
    }
    if let Some(l) = h.downcast::<LetStmtNode>() {
        let dd = l.get(ast);
        if let Some(c) = binding(dd.name.span) {
            return Some(c);
        }
        if let Some(ns) = &dd.destructure {
            for n in ns {
                if let Some(c) = binding(n.span) {
                    return Some(c);
                }
            }
        }
        return None;
    }
    if let Some(f) = h.downcast::<ForOfNode>() {
        return binding(f.get(ast).var.span);
    }
    if let Some(f) = h.downcast::<ForCNode>() {
        return binding(f.get(ast).var.span);
    }
    None
}

/// a path node's segments as the tree's own `Name`s beside the
/// type-position flag — a [`PathNode`] (value), a [`TyPathNode`]
/// (type slot), or a [`PatPathNode`] (pattern, value-shaped). `None` =
/// the node is no path.
fn path_segs(ast: &rut_ast::Ast, h: AnyHandle) -> Option<(Vec<Name>, bool)> {
    if let Some(p) = h.downcast::<PathNode>() {
        let d = p.get(ast);
        return Some((d.segs.iter().map(|s| s.name).collect(), false));
    }
    if let Some(t) = h.downcast::<TyPathNode>() {
        let d = t.get(ast);
        return Some((d.segs.iter().map(|s| s.name).collect(), true));
    }
    if let Some(p) = h.downcast::<PatPathNode>() {
        let d = p.get(ast);
        return Some((d.segs.iter().map(|s| s.name).collect(), false));
    }
    None
}

/// the path segment the cursor rides — the tree's own `Name`
pub(crate) fn path_seg(ast: &rut_ast::Ast, h: AnyHandle, at: usize) -> Name {
    let (segs, _) = path_segs(ast, h).expect("a path cursor rides a path node");
    segs[at]
}

/// every segment of a path node, as the tree's own `Name`s — the
/// completion edges' walk (the id compares, the span renders)
pub(crate) fn path_segs_all(ast: &rut_ast::Ast, h: AnyHandle) -> Option<Vec<Name>> {
    path_segs(ast, h).map(|(segs, _)| segs)
}

/// the (member, receiver) pair a member-position node carries — a
/// method call's member (the typing edge rides its absent member), a
/// field access's name, or a `::` path's tail segment (the tail IS
/// the member lane — the walk's path arm keys the door on it). One
/// body for every reader: the classification above (its member step
/// reads the method/field shapes only), the member door, the member
/// tier. The member rides the tree's own `Name` (the id compares, the
/// span renders). `None` when the node is no member position or the
/// cursor is not on its member segment (a path's head is a name
/// position).
pub(crate) fn member_pos(
    ast: &rut_ast::Ast,
    h: AnyHandle,
    pos: u32,
) -> Option<(Option<Name>, Recv)> {
    if let Some(m) = h.downcast::<rut_ast::MethodNode>() {
        let d = m.get(ast);
        // the cursor rides the member name (the token-scan's
        // boundary convention: a name ends its own position) — or
        // the shape is the TYPING EDGE (absent member, `recv.`):
        // a member position with nothing resolved yet
        return match d.member {
            None => Some((None, Recv::Expr(d.recv))),
            Some(n) => {
                let on_member = n.span.lo <= pos && pos <= n.span.hi;
                on_member.then_some((Some(n), Recv::Expr(d.recv)))
            }
        };
    }
    if let Some(f) = h.downcast::<rut_ast::FieldNode>() {
        let d = f.get(ast);
        let on_member = d.name.span.lo <= pos && pos <= d.name.span.hi;
        return if on_member {
            Some((Some(d.name), Recv::Expr(d.recv)))
        } else {
            None
        };
    }
    if let Some(p) = h.downcast::<PathNode>() {
        return segs_member_pos(&p.get(ast).segs, pos);
    }
    if let Some(p) = h.downcast::<PatPathNode>() {
        return segs_member_pos(&p.get(ast).segs, pos);
    }
    None
}

/// the tail-segment member position shared by the `::` path shapes
/// ([`PathNode`], [`PatPathNode`]) — the tail IS the member lane, its
/// receiver the segment before it. `None` when the path is too short
/// or the caret is not on its tail.
fn segs_member_pos(segs: &[PathSeg], pos: u32) -> Option<(Option<Name>, Recv)> {
    if segs.len() < 2 {
        return None;
    }
    let i = segs
        .iter()
        .position(|s| s.name.span.lo <= pos && pos <= s.name.span.hi)?;
    (i + 1 == segs.len()).then_some((Some(segs[i].name), Recv::Seg(segs[i - 1].name)))
}

/// the span the cursor's lane decorates: the declaring name, the
/// ridden import name/alias/specifier, the path segment, the member
/// token, the name position, the Self spelling
pub(crate) fn cursor_span(w: &World, file: FileId, c: &Cursor) -> Span {
    let ast = w.file(file).doc.ast();
    match c {
        Cursor::Decl(def) => def.name_span(w),
        Cursor::Import { node, at } => {
            let u = node
                .downcast::<ImportNode>()
                .expect("an import cursor rides an import node");
            let ud = u.get(ast);
            match at {
                ImportAt::Name(i) => match &ud.clause {
                    ImportClause::Named(names) => names[*i].name.span,
                    ImportClause::Namespace(n) => n.span,
                },
                ImportAt::Alias(i) => match &ud.clause {
                    ImportClause::Named(names) => names[*i]
                        .alias
                        .map(|a| a.span)
                        .unwrap_or_else(|| names[*i].name.span),
                    ImportClause::Namespace(n) => n.span,
                },
                ImportAt::Specifier => ud.spec.span,
            }
        }
        Cursor::Path { node, at, .. } => path_seg(ast, *node, *at).span,
        Cursor::Member { node, .. } => member_span(ast, *node),
        Cursor::Name { span, .. } => *span,
        Cursor::Selfy { span, .. } => *span,
        Cursor::Nothing => Span::new(0, 0),
    }
}

/// the member token's span on a member-position node — the call's
/// member name, the field access's name, or a path's tail segment
pub(crate) fn member_span(ast: &rut_ast::Ast, h: AnyHandle) -> Span {
    if let Some(m) = h.downcast::<rut_ast::MethodNode>() {
        let d = m.get(ast);
        if let Some(n) = d.member {
            return n.span;
        }
    }
    if let Some(f) = h.downcast::<rut_ast::FieldNode>() {
        return f.get(ast).name.span;
    }
    if let Some(p) = h.downcast::<PathNode>() {
        if let Some(sp) = segs_tail_span(&p.get(ast).segs) {
            return sp;
        }
    }
    if let Some(p) = h.downcast::<PatPathNode>() {
        if let Some(sp) = segs_tail_span(&p.get(ast).segs) {
            return sp;
        }
    }
    ast.span_of(h)
}

/// the tail segment's span — the shared cut of the `::` path shapes
fn segs_tail_span(segs: &[PathSeg]) -> Option<Span> {
    segs.last().map(|s| s.name.span)
}
