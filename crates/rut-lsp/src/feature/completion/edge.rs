//! The typing edge — the walk that names the completion context from
//! the tree: the byte before the cursor lands the probe, and the
//! probe's own node kind (or its ancestors') names the tier — the
//! Edge verdict the dispatcher matches. The three ON-NAME shapes are
//! the ONE classification's ([`crate::resolve::cursor`]: `Cursor::Import`
//! names the import tiers, `Cursor::Member` the member tier,
//! `Cursor::Path` on the tail the qualified tier); the
//! between-tokens probes — the annotation boundary, the dangling
//! `::`, the cursor past a member — are completion's own. No token
//! scans.

use rut_ast::{AnyHandle, Ast, FieldNode, ImportNode, MethodNode, NodeKindId, PathNode};

use crate::resolve::cursor::{self, Cursor, ImportAt};
use crate::world::{File, FileId, World};

use super::{bare_prefix, gap_spells, partial_text, ty_slot_dot, ty_slot_prefix, Edge};

/// the typing edge — the walk: the byte before the cursor lands the
/// probe, and the probe's own node kind (or its ancestors') names the
/// tier. An import node carries its own spans; a partial member is the
/// tree's `member: None` shape; the annotation boundary reads the one
/// punct the tree does not record (the `:`/`->` between the binding
/// head and the cursor — a text probe, the dot guard's precedent).
pub(super) fn typing_edge(w: &World, file: FileId, pos: u32, src: &str) -> Edge {
    let head = w.file(file);
    let ast = head.doc.ast();
    // the byte before the cursor names the context. A STRUCTURAL
    // wrapper (the block, the fn, the root) under the cursor means the
    // byte sits in dead space — the walk looks a little further back
    // for the node the cursor is actually typing into (the blank after
    // a colon, the gap at EOF); the first non-wrapper stands.
    const CONTEXT_KINDS: [NodeKindId; 10] = [
        NodeKindId::LetStmt,
        NodeKindId::Fn,
        NodeKindId::Import,
        NodeKindId::Param,
        NodeKindId::FieldDecl,
        NodeKindId::Method,
        NodeKindId::Field,
        NodeKindId::Path,
        NodeKindId::TyPath,
        NodeKindId::Call,
    ];
    let mut p0 = None;
    for back in 1..=16u32 {
        match pos.checked_sub(back).and_then(|p| head.index.node_at(p)) {
            Some(h) if matches!(h.kind, NodeKindId::Module | NodeKindId::Block) => continue,
            Some(h) if CONTEXT_KINDS.contains(&h.kind) => {
                p0 = Some(h);
                break;
            }
            Some(h) => {
                p0 = Some(h);
                break;
            }
            None => continue,
        }
    }
    let Some(p0) = p0 else {
        return Edge::Bare {
            prefix: String::new(),
        };
    };
    // the ONE classification — the three on-name shapes read it; the
    // between-tokens probes below keep their own walks
    let c = cursor::cursor(w, file, pos);
    // the import tiers — an Import ancestor (imports are ITEMS: only a
    // probe inside the statement itself has one)
    for a in head.index.ancestors(p0) {
        if a.downcast::<ImportNode>().is_some() {
            return import_edge(w, file, head, ast, a, pos, &c);
        }
        if a.is::<rut_ast::ModuleNode>() {
            break;
        }
    }
    // the member lane — the cursor's Member shape (a method call's
    // member, a field access's name; the incomplete `recv.` rides its
    // absent member as the empty prefix). The BETWEEN-TOKENS shapes —
    // the cursor past the member (`f(`'s arg slot) — keep the node's
    // own walk below (the probe reaches what the classification
    // cannot: a cursor mid-call names no member position).
    if let Cursor::Member {
        node,
        recv: cursor::Recv::Expr(e),
        name,
    } = &c
    {
        let prefix = match name {
            Some(_) => partial_text(head, cursor::member_span(ast, *node), pos),
            None => String::new(),
        };
        return Edge::Member {
            node: *node,
            recv: *e,
            prefix,
        };
    }
    if let Some(m) = p0.downcast::<MethodNode>() {
        let d = m.get(ast);
        let prefix = d
            .member
            .map(|n| partial_text(head, n.span, pos))
            .unwrap_or_default();
        return Edge::Member {
            node: p0,
            recv: d.recv,
            prefix,
        };
    }
    if let Some(f) = p0.downcast::<FieldNode>() {
        let d = f.get(ast);
        return Edge::Member {
            node: p0,
            recv: d.recv,
            prefix: partial_text(head, d.name.span, pos),
        };
    }
    // the qualified lane — the cursor's Path shape, the tail segment
    // the cursor rides, the VALUE spelling (a type slot keeps the
    // annotation probes below). A single-seg path is a bare position
    // (the classification answers Name); the head segments are the
    // walk. A caret ON a tail's end byte still rides the tail (the
    // probe backs one node, the caret stays).
    if let Cursor::Path {
        node,
        segs,
        at,
        is_ty: false,
    } = &c
    {
        if at + 1 == segs.len() {
            let sp = cursor::path_seg(ast, *node, *at).span;
            // the walk's segs off the NODE's own Names (the id
            // compares, the span renders the namespace walks)
            let names = cursor::path_segs_all(ast, *node).unwrap_or_default();
            return Edge::Qualified {
                segs: names[..*at].to_vec(),
                prefix: partial_text(head, sp, pos),
            };
        }
    }
    // the dangling `::` — the cursor strictly past the last segment
    // (the head's members tier): every seg is the walk, the prefix
    // empty. (A cursor ON the name's end is the bare typing edge, not
    // a `::` request.)
    if let Some(p) = p0.downcast::<PathNode>() {
        let segs = &p.get(ast).segs;
        if let Some(last) = segs.last() {
            if last.name.span.hi < pos {
                return Edge::Qualified {
                    segs: segs.iter().map(|s| s.name).collect(),
                    prefix: String::new(),
                };
            }
        }
    }
    // the annotation boundary — the let's (or fn ret's) type slot: the
    // cursor rides the slot's tail segment (the partial type), or the
    // slot is ABSENT with the `:`/`->` spelled between the head and the
    // cursor
    for a in head.index.ancestors(p0) {
        if a.is::<rut_ast::ModuleNode>() {
            break;
        }
        if let Some(l) = a.downcast::<rut_ast::LetStmtNode>() {
            let d = l.get(ast);
            if let Some(t) = d.ty {
                if let Some(prefix) = ty_slot_prefix(head, t, pos) {
                    return Edge::Annotation { prefix };
                }
                if let Some(e) = ty_slot_dot(head, t, pos) {
                    return e;
                }
            } else if gap_spells(head, d.name.span.hi, pos, ':') {
                return Edge::Annotation {
                    prefix: String::new(),
                };
            }
        }
        // params and fields annotate like lets (`function f(x: ⏐)`,
        // `struct S { id: u⏐ }`); the gap probe keys on the node's own
        // name span
        let slots = [
            a.downcast::<rut_ast::ParamNode>().map(|h| {
                let d = h.get(ast);
                (d.name.span, d.ty)
            }),
            a.downcast::<rut_ast::FieldDeclNode>()
                .map(|h| (h.get(ast).name.span, Some(h.get(ast).ty))),
        ];
        for (name_span, ty) in slots.into_iter().flatten() {
            if let Some(t) = ty {
                if let Some(prefix) = ty_slot_prefix(head, t, pos) {
                    return Edge::Annotation { prefix };
                }
                if let Some(e) = ty_slot_dot(head, t, pos) {
                    return e;
                }
            } else if gap_spells(head, name_span.hi, pos, ':') {
                return Edge::Annotation {
                    prefix: String::new(),
                };
            }
        }
        // fn rets ride the same slot lanes; an ABSENT ret with the
        // arrow spelled (the gap between the param list and the
        // cursor) is the arrow boundary
        let fn_lane = |h: Option<rut_ast::AnyHandle>| -> Option<Edge> {
            let fh = h?;
            let f = fh.downcast::<rut_ast::FnNode>()?;
            let d = f.get(ast);
            let ret = d.ret;
            let anchor = d
                .params
                .last()
                .map(|p| p.span(ast).hi)
                .unwrap_or(d.name.span.hi);
            if let Some(t) = ret {
                if let Some(prefix) = ty_slot_prefix(head, t, pos) {
                    return Some(Edge::Annotation { prefix });
                }
                if let Some(e) = ty_slot_dot(head, t, pos) {
                    return Some(e);
                }
            } else if anchor < pos {
                let end = (pos as usize).min(head.doc.src().len());
                let gap = head.doc.src()[anchor as usize..end].trim_end();
                if gap.ends_with("->") && !gap.contains('{') {
                    return Some(Edge::Annotation {
                        prefix: String::new(),
                    });
                }
            }
            None
        };
        if let Some(h) = a.downcast::<rut_ast::FnNode>() {
            if let Some(e) = fn_lane(Some(h.any())) {
                return e;
            }
        }
    }
    // the typing specifier — an UNTERMINATED literal fences the edge
    // (the lex row runs to EOF, the edge is the fence's), so no node
    // walk can see it. The between-tokens probe reads the line: a
    // `from "` opener at/before the cursor with no closing quote
    // between is the specifier slot mid-typing — the prefix is the
    // typed text, the tier the dep/record offer.
    if let Some(prefix) = open_specifier_prefix(src, pos) {
        return Edge::Specifier { prefix };
    }
    Edge::Bare {
        prefix: bare_prefix(w, head, ast, p0, pos, &c, src),
    }
}

/// the open-specifier probe: scanning back from the cursor, a
/// `from "` whose quote never closed before the cursor names the
/// specifier slot mid-typing (the unterminated literal's fence
/// hides the edge from the node walks). `None` = no open specifier
/// behind the cursor.
fn open_specifier_prefix(src: &str, pos: u32) -> Option<String> {
    let end = (pos as usize).min(src.len());
    let before = &src[..end];
    // the opener: the last `from "` behind the cursor
    let opener = before.rfind("from \"")?;
    let after_quote = opener + "from \"".len();
    // the quote must not have closed between the opener and the
    // cursor (a closed literal is a parsed edge — the node walk owns
    // it), and no newline may sit between (the slot is the line's own)
    let tail = &before[after_quote..];
    if tail.contains('"') || tail.contains('\n') {
        return None;
    }
    // the opener itself must sit on the cursor's line (a `from "` on
    // an earlier line is a parsed edge's, not this slot's)
    let line_start = before[..opener].rfind('\n').map(|i| i + 1).unwrap_or(0);
    if before[line_start..opener].contains('\n') {
        return None;
    }
    Some(before[after_quote..].to_string())
}

/// the import tiers' context: ON a clause name or the specifier the
/// ONE classification carries the shape — the clause name's tier
/// lists the target surface (the typed prefix rides the cursor's own
/// span), the specifier's tier the record candidates (the typed part
/// past the opening quote). OFF-name (inside the braces or the
/// string, nothing typed) the statement's own spans carry the answer:
/// the prefix empty (the sync-race guard — a sync that ran past the
/// incomplete clause can leave later tokens in the statement, the
/// recovery, and they are not the prefix).
fn import_edge(
    w: &World,
    file: FileId,
    head: &File,
    ast: &Ast,
    node: AnyHandle,
    pos: u32,
    c: &Cursor,
) -> Edge {
    if let Cursor::Import { node: cnode, at } = c {
        let sp = cursor::cursor_span(w, file, c);
        if matches!(at, ImportAt::Specifier) {
            return Edge::Specifier {
                prefix: spec_prefix(head, node, ast, sp, pos),
            };
        }
        return Edge::Import {
            node: *cnode,
            prefix: partial_text(head, sp, pos),
        };
    }
    // off-name: the statement's own spans decide — a cursor inside the
    // specifier literal offers the record candidates, inside the
    // braces the full surface, prefix empty
    let u = node
        .downcast::<ImportNode>()
        .expect("an import ancestor rides an import node")
        .get(ast);
    if u.spec.span.lo < pos && pos <= u.spec.span.hi {
        return Edge::Specifier {
            prefix: spec_prefix(head, node, ast, u.spec.span, pos),
        };
    }
    Edge::Import {
        node,
        prefix: String::new(),
    }
}

/// the typed part of a specifier literal — past the opening quote,
/// before the closing one (the quotes are the literal's own bytes,
/// never prefix text)
fn spec_prefix(head: &File, node: AnyHandle, ast: &Ast, sp: rut_ast::Span, pos: u32) -> String {
    let d = node
        .downcast::<ImportNode>()
        .map(|u| u.get(ast).spec.span)
        .unwrap_or(sp);
    let from = (d.lo + 1).min(pos);
    let to = pos.min(d.hi.saturating_sub(1)).max(from);
    head.doc.text(rut_ast::Span::new(from, to)).to_string()
}
