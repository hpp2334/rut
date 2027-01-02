//! The tree oracle — the printer's own JSON against the public
//! children doors. An oracle, not production: the printer's frozen
//! bytes are the independent derivation of the tree (`common::json_rows`),
//! and this suite cross-checks the one edge declaration against it —
//! per position (the minimal-width winners `node_at` must land on),
//! per ancestor chain (root-terminated, spans nesting), per node count
//! (the doors reach exactly the printed nodes), and per subtree (the
//! doors' descent equals the rows under the node's span). The fuzz
//! inputs ride the tree-golden's generator and fragment table
//! (`common::fuzz_inputs`), so both suites see the same strings.

mod common;

use common::{corpus_files, fuzz_inputs, json_rows, parse};
use rut_ast::{AnyHandle, Ast, Doc, EnumMemberNode, Span, TreeIndex};
use std::collections::{HashMap, HashSet};

/// corpus + fuzz above this (positions × rows) stop probing every
/// position and ride the endpoint/sample sweep instead
const ALL_POSITIONS_WORK: usize = 2_000_000;
/// trees up to this many nodes get the per-node subtree cross-check on
/// every node; larger ones sample every 16th DFS row (the root included)
const FULL_SUBTREE_NODES: usize = 2_000;
/// the deterministic fuzz set — the same stream as the tree-golden's
/// first inputs (one generator, one fragment table)
const FUZZ_COUNT: usize = 500;

#[test]
fn corpus_matches_the_json_oracle() {
    let files = corpus_files();
    assert!(!files.is_empty(), "the corpus roots must exist");
    for path in &files {
        let src = std::fs::read_to_string(path).expect("corpus file is readable");
        check_document(&path.display().to_string(), &src);
    }
}

#[test]
fn fuzz_matches_the_json_oracle() {
    for (key, src) in fuzz_inputs(FUZZ_COUNT) {
        check_document(&key, &src);
    }
}

fn check_document(name: &str, src: &str) {
    let (doc, _) = parse(src);
    check_tree(name, &doc);
}

fn check_tree(name: &str, doc: &Doc) {
    let ast = doc.ast();
    let index = TreeIndex::build(ast);
    let rows = json_rows(doc);
    for pos in probe_positions(doc.len(), &rows) {
        check_position(name, &index, ast, &rows, pos);
    }
    check_doors(name, doc, ast, &index, &rows);
}

/// every position to probe: all of them under the work budget, else a
/// deterministic sweep plus every span endpoint (the corpus lane's
/// shape)
fn probe_positions(len: u32, rows: &[(Span, String)]) -> Vec<u32> {
    let work = (len as usize + 1).saturating_mul(rows.len().max(1));
    if work <= ALL_POSITIONS_WORK {
        return (0..=len).collect();
    }
    let step = (len / 1024).max(1);
    let mut probes: Vec<u32> = (0..=len).step_by(step as usize).collect();
    for &(s, _) in rows {
        probes.extend([s.lo.saturating_sub(1), s.lo, s.hi.saturating_sub(1), s.hi]);
    }
    probes.sort_unstable();
    probes.dedup();
    probes.retain(|&p| p <= len);
    probes
}

/// every position: `node_at` must answer a minimal-width node over the
/// printer's rows (ties may resolve to any minimal node — equal spans),
/// the answer's span must contain the position, and the ancestor chain
/// must reach the root with each span nesting inside the next.
fn check_position(name: &str, index: &TreeIndex, ast: &Ast, rows: &[(Span, String)], pos: u32) {
    let mut min_width: Option<u32> = None;
    let mut winners: Vec<Span> = Vec::new();
    for &(s, _) in rows {
        if s.lo <= pos && pos < s.hi {
            let w = s.hi - s.lo;
            match min_width {
                Some(m) if w > m => {}
                Some(m) if w == m => winners.push(s),
                _ => {
                    min_width = Some(w);
                    winners.clear();
                    winners.push(s);
                }
            }
        }
    }
    let Some(h) = index.node_at(pos) else {
        assert!(
            winners.is_empty(),
            "{name}: node_at({pos}) missed the minimal node(s) {winners:?}"
        );
        return;
    };
    let span = ast.span_of(h);
    if h.is::<EnumMemberNode>() {
        // the printer folds enum members into the enum's `members`
        // idents — no member rows exist; the member answer only has to
        // sit inside a winner
        assert!(
            winners.iter().any(|&w| w.lo <= span.lo && span.hi <= w.hi),
            "{name}: the member answer {span:?} at {pos} has no containing winner over {winners:?}"
        );
    } else {
        assert!(
            winners.contains(&span),
            "{name}: node_at({pos}) answered {span:?}, not a minimal node over {winners:?}"
        );
    }
    assert!(
        span.lo <= pos && pos < span.hi,
        "{name}: the answer {span:?} does not contain {pos}"
    );
    let chain: Vec<AnyHandle> = index.ancestors(h).collect();
    assert_eq!(
        chain.last().copied(),
        Some(ast.root().any()),
        "{name}: the ancestor chain at {pos} must end at the root"
    );
    for pair in chain.windows(2) {
        let cs = ast.span_of(pair[0]);
        let ps = ast.span_of(pair[1]);
        assert!(
            ps.lo <= cs.lo && cs.hi <= ps.hi,
            "{name}: {cs:?} escapes its parent {ps:?} on the chain at {pos}"
        );
    }
}

/// the doors against the printer: the DFS over `children` reaches
/// exactly the printed nodes (enum members ride the doors but fold into
/// the enum's `members` idents — no member rows exist); the index's
/// parent rows agree with the doors; every position's parent chain stays
/// inside the reachable set; the span multisets agree; every child nests
/// in its parent; and each node's door-subtree, joined by the nodes
/// outside it whose spans fit the window, covers the JSON rows under
/// that span.
fn check_doors(name: &str, doc: &Doc, ast: &Ast, index: &TreeIndex, rows: &[(Span, String)]) {
    // the doors' own enumeration — DFS from the root over `children`
    let mut order: Vec<AnyHandle> = Vec::new();
    let mut parents: HashMap<AnyHandle, AnyHandle> = HashMap::new();
    let mut stack = vec![ast.root().any()];
    while let Some(h) = stack.pop() {
        order.push(h);
        h.children(ast, &mut |c| {
            parents.insert(c, h);
            stack.push(c);
        });
    }
    // a node with a printer row — the members fold into idents instead
    let printed = |h: AnyHandle| !h.is::<EnumMemberNode>();
    let printed_count = order.iter().filter(|&&h| printed(h)).count();
    assert_eq!(
        printed_count,
        rows.len(),
        "{name}: the doors reach {printed_count} printed nodes, the printer prints {}",
        rows.len()
    );

    // the index's parent rows answer exactly the doors' parents
    for &h in &order {
        assert_eq!(
            index.parent(h),
            parents.get(&h).copied(),
            "{name}: the parent row of {h:?} disagrees with the doors"
        );
    }

    // the reachability count — every position's answer walks a parent
    // chain that stays inside the doors' set
    let reachable: HashSet<AnyHandle> = order.iter().copied().collect();
    for pos in probe_positions(doc.len(), rows) {
        if let Some(h) = index.node_at(pos) {
            for a in index.ancestors(h) {
                assert!(
                    reachable.contains(&a),
                    "{name}: {a:?} on the chain of {pos} is unreachable through the doors"
                );
            }
        }
    }

    // the span multisets agree — same nodes, same spans, once each
    let mut door_spans: Vec<(u32, u32)> = order
        .iter()
        .filter(|&&h| printed(h))
        .map(|&h| {
            let s = ast.span_of(h);
            (s.lo, s.hi)
        })
        .collect();
    door_spans.sort_unstable();
    let mut json_spans: Vec<(u32, u32)> = rows.iter().map(|&(s, _)| (s.lo, s.hi)).collect();
    json_spans.sort_unstable();
    assert_eq!(
        door_spans, json_spans,
        "{name}: the doors and the printer disagree on the node spans"
    );

    // per node: children nest inside the parent; sampled subtrees agree
    let total = order.len();
    for (i, &h) in order.iter().enumerate() {
        let s = ast.span_of(h);
        h.children(ast, &mut |c| {
            let cs = ast.span_of(c);
            assert!(
                s.lo <= cs.lo && cs.hi <= s.hi,
                "{name}: child {cs:?} escapes its parent {s:?}"
            );
        });
        if subtree_check_due(total, i) {
            check_subtree(name, ast, rows, &order, h);
        }
    }
}

/// every node on small trees; every 16th DFS row (the root's row among
/// them) on larger ones
fn subtree_check_due(total: usize, i: usize) -> bool {
    if total <= FULL_SUBTREE_NODES {
        return true;
    }
    i.is_multiple_of(16)
}

/// the doors' subtree under `h` plus every reachable node outside it
/// whose span fits `h`'s window (overlapping recovery fences nest as
/// siblings; their spans land in the JSON window without being
/// descendants) must cover exactly the JSON rows under `h`'s span —
/// the same cross-check from the door's side.
fn check_subtree(
    name: &str,
    ast: &Ast,
    rows: &[(Span, String)],
    order: &[AnyHandle],
    h: AnyHandle,
) {
    let hs = ast.span_of(h);
    let printed = |x: AnyHandle| !x.is::<EnumMemberNode>();
    let mut subtree: Vec<(u32, u32)> = Vec::new();
    let mut inside: HashSet<AnyHandle> = HashSet::new();
    let mut stack = vec![h];
    while let Some(x) = stack.pop() {
        if !printed(x) {
            continue;
        }
        inside.insert(x);
        let s = ast.span_of(x);
        subtree.push((s.lo, s.hi));
        x.children(ast, &mut |c| stack.push(c));
    }
    subtree.sort_unstable();
    // the JSON rows under the span, and the reachable nodes under the
    // span that the subtree does not hold
    let mut json_side: Vec<(u32, u32)> = rows
        .iter()
        .filter(|&&(s, _)| hs.lo <= s.lo && s.hi <= hs.hi)
        .map(|&(s, _)| (s.lo, s.hi))
        .collect();
    json_side.sort_unstable();
    let outsiders = order
        .iter()
        .filter(|&&x| {
            printed(x) && !inside.contains(&x) && {
                let s = ast.span_of(x);
                hs.lo <= s.lo && s.hi <= hs.hi
            }
        })
        .count();
    assert_eq!(
        json_side.len(),
        subtree.len() + outsiders,
        "{name}: the rows under {hs:?} ({}) exceed the doors' subtree ({}) plus {outsiders} outsiders",
        json_side.len(),
        subtree.len()
    );
    // and the subtree's spans are all present under the window (multiset
    // inclusion; with the cardinality line above this is equality)
    let mut at = 0usize;
    for &s in &subtree {
        while at < json_side.len() && json_side[at] < s {
            at += 1;
        }
        assert!(
            at < json_side.len() && json_side[at] == s,
            "{name}: the doors' subtree span {s:?} under {hs:?} has no JSON row"
        );
        at += 1;
    }
}
