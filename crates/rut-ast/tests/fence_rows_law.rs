//! THE FAULT-ROW LAW (c) — THE DEDUP CLAUSE. The panel dedups
//! `(file, span, message)`, so a fault at a token already reported has
//! its row BEFORE the frame's mark; a recovery fence's rows begin at
//! the earliest retained row inside its `offender` span when that row
//! precedes its mark. One home: `Parser::rows_since_fault` in the
//! recovery transaction (`src/parser/recover.rs`); the fence itself is
//! built through the one build door (`fence_value`). The panel is
//! untouched on every input.
//!
//! The five class E shapes ride the tree golden (`shape/007`, `008`,
//! `009`, `016`, `017` — the shared table's indices are the keys).
//! Their panel line is pinned here against the committed fixture: the
//! panel hash and row count are this suite's independent oracle of the
//! golden's `panel`/`rows` columns (a second spelling is a test, law
//! 4). The golden's `tree` column is deliberately NOT asserted here —
//! the JSON wire carries a node's rows, so this law's row content is
//! tree-visible by design; its re-baseline is named in the task
//! report, never silently rewritten.

mod common;

use common::recovery_shapes;
use rut_ast::{AnyHandle, Ast, Doc, ErrorNode, Interner};

/// one diag row as data — the span pair plus the message
type Row = (u32, u32, String);

/// one fence as data — its span pair and the rows it carries
struct Fence {
    lo: u32,
    hi: u32,
    rows: Vec<Row>,
}

/// THE CLASS E SHAPES — a statement recovered at a token a neighbour
/// already reported: the stray token's fence must carry the rows at
/// its span. `(shape index, source)` — the table's order is the
/// contract.
const CLASS_E: &[(usize, &str)] = &[
    (7, "function f() { let x = f(,); }"),
    (8, "function f() { let x = f(,,); }"),
    (9, "function f() { let x = f(a,,b); }"),
    (16, "function f() { g(,); }"),
    (17, "function f() { g(a,,); }"),
];

/// THE NEVER-REPORTED OFFENDERS — a statement recovered at a token
/// nobody reported before: the fence carries its own rows as before
/// (the clause only ever pulls the start EARLIER, never past a row
/// that postdates the mark).
const AS_BEFORE: &[(usize, &str)] = &[(45, "function f() { let x = ; }"), (27, ")"), (28, "}")];

/// every `ErrorNode` in the tree — the walk rides the public
/// `children` doors
fn collect_fences(ast: &Ast, h: AnyHandle, out: &mut Vec<Fence>) {
    if let Some(e) = h.downcast::<ErrorNode>() {
        let node = e.get(ast);
        out.push(Fence {
            lo: node.span.lo,
            hi: node.span.hi,
            rows: node
                .diags
                .iter()
                .map(|d| (d.span.lo, d.span.hi, d.message.clone()))
                .collect(),
        });
    }
    h.children(ast, &mut |c| collect_fences(ast, c, out));
}

/// the panel of one parse, as rows
fn panel_of(doc: &Doc) -> Vec<Row> {
    doc.ast()
        .errors()
        .iter()
        .map(|d| (d.span.lo, d.span.hi, d.message.clone()))
        .collect()
}

/// the panel rows inside `[lo, hi]` — what the dedup clause owes the
/// fence at that span
fn rows_inside(panel: &[Row], lo: u32, hi: u32) -> Vec<Row> {
    panel
        .iter()
        .filter(|(rlo, rhi, _)| lo <= *rlo && *rhi <= hi)
        .cloned()
        .collect()
}

/// the panel columns the committed golden pins for one key — the
/// fixture's `panel` hash and `rows` count
fn pinned_panel(key: &str) -> (u64, usize) {
    for line in include_str!("fixtures/tree_golden.txt")
        .lines()
        .filter(|l| !l.is_empty())
    {
        let cols: Vec<&str> = line.split('\t').collect();
        if cols[0] == key {
            return (
                u64::from_str_radix(cols[2], 16).expect("the golden panel hash is hex"),
                cols[4].parse().expect("the golden panel row count"),
            );
        }
    }
    panic!("no golden line keyed {key:?}");
}

/// FNV-1a 64 over the panel's rendered rows — the golden's own panel
/// recipe (`{lo}..{hi} {message}` per line), spelled here as the
/// suite's oracle
fn panel_hash(panel: &[Row]) -> u64 {
    let mut text = String::new();
    for (lo, hi, message) in panel {
        text.push_str(&format!("{lo}..{hi} {message}\n"));
    }
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in text.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// one shape parsed, its fences and panel collected, the panel pinned
/// against the golden line for `shape/<index>`
fn parse_shape(index: usize, src: &str) -> (Vec<Fence>, Vec<Row>) {
    assert_eq!(
        recovery_shapes()[index],
        src,
        "shape/{index:03} moved in the shared recovery table"
    );
    let doc = Doc::parse(src.to_string(), &mut Interner::new());
    let mut fences = Vec::new();
    collect_fences(doc.ast(), AnyHandle::from(doc.ast().root()), &mut fences);
    let panel = panel_of(&doc);
    let key = format!("shape/{index:03}");
    let (pinned_hash, pinned_rows) = pinned_panel(&key);
    assert_eq!(
        panel_hash(&panel),
        pinned_hash,
        "{key}: the panel drifted from the golden line"
    );
    assert_eq!(
        panel.len(),
        pinned_rows,
        "{key}: the panel row count drifted from the golden line"
    );
    (fences, panel)
}

#[test]
fn the_stray_tokens_fence_carries_the_rows_at_its_span() {
    for &(index, src) in CLASS_E {
        let (fences, panel) = parse_shape(index, src);
        // the recovery fence at the stray token: the offender is the
        // `,`, so the fence's span starts at a comma byte
        let commas: Vec<u32> = src
            .bytes()
            .enumerate()
            .filter(|&(_, b)| b == b',')
            .map(|(i, _)| i as u32)
            .collect();
        let at_comma: Vec<&Fence> = fences.iter().filter(|f| commas.contains(&f.lo)).collect();
        assert!(
            !at_comma.is_empty(),
            "shape/{index:03}: no recovery fence sits at the stray token"
        );
        for f in at_comma {
            let inside = rows_inside(&panel, f.lo, f.hi);
            assert!(
                !inside.is_empty(),
                "shape/{index:03}: the panel holds no row inside the stray token's fence \
                 {}..{}",
                f.lo,
                f.hi
            );
            assert_eq!(
                f.rows.as_slice(),
                inside.as_slice(),
                "shape/{index:03}: the fence at {}..{} must carry exactly the panel rows \
                 inside its span",
                f.lo,
                f.hi
            );
        }
    }
}

#[test]
fn the_unreported_offender_carries_its_own_rows_as_before() {
    for &(index, src) in AS_BEFORE {
        let (fences, panel) = parse_shape(index, src);
        assert!(
            !fences.is_empty(),
            "shape/{index:03}: the recovered region has no fence"
        );
        for f in &fences {
            assert_eq!(
                f.rows.as_slice(),
                rows_inside(&panel, f.lo, f.hi).as_slice(),
                "shape/{index:03}: the fence at {}..{} carries exactly its own rows",
                f.lo,
                f.hi
            );
        }
    }
}
