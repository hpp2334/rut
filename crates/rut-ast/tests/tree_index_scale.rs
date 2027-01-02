//! TreeIndex query scaling: `node_at` answers from the endpoint sweep
//! by binary search, so growing the tree must not make queries
//! quadratic. The generated trees are compared to the linear reference
//! on the small tree everywhere and on deterministic samples of the
//! large tree, then timed at a fixed query count.

mod common;

use std::time::{Duration, Instant};

use common::parse;
use rut_ast::{AnyHandle, Ast, ExprRef, ItemRef, Span, TreeIndex};

fn const_source(items: usize) -> String {
    let mut src = String::new();
    for i in 0..items {
        src.push_str(&format!("const v{i} = {i};\n"));
    }
    src
}

/// The generated source is a flat list of `const v = literal;` items:
/// the independent reference row list is root + (item, literal) pairs.
fn simple_rows(ast: &Ast) -> Vec<(Span, AnyHandle)> {
    let mut rows = vec![(ast.root().span(ast), ast.root().any())];
    for item in ast.root().items(ast) {
        let ItemRef::ModuleConst(h) = *item else {
            panic!("unexpected item in generated tree: {item:?}");
        };
        let d = h.get(ast);
        rows.push((d.span, h.any()));
        let ExprRef::Lit(lh) = d.init else {
            panic!("unexpected initializer in generated tree: {:?}", d.init);
        };
        rows.push((lh.get(ast).span, lh.any()));
    }
    rows.sort_by_key(|(s, _)| (s.lo, s.hi));
    rows
}

/// The old linear cursor scan, kept as the test oracle.
fn reference_node_at(rows: &[(Span, AnyHandle)], pos: u32) -> Option<AnyHandle> {
    let mut best: Option<(Span, AnyHandle)> = None;
    for &(s, h) in rows {
        if s.lo > pos {
            break;
        }
        if pos < s.hi && best.is_none_or(|(bs, _)| s.hi - s.lo <= bs.hi - bs.lo) {
            best = Some((s, h));
        }
    }
    best.map(|(_, h)| h)
}

fn query_positions(len: u32, count: usize) -> Vec<u32> {
    let mut out = Vec::with_capacity(count);
    let mut x = 0x9e37_79b9u32;
    for _ in 0..count {
        x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        out.push(x % (len + 1));
    }
    out
}

fn time_queries(index: &rut_ast::TreeIndex, positions: &[u32]) -> Duration {
    let mut warm = 0u64;
    for &pos in positions {
        warm = warm.wrapping_add(index.node_at(pos).map_or(0, |h| u64::from(h.idx)));
    }
    std::hint::black_box(warm);
    let mut best = Duration::MAX;
    for _ in 0..5 {
        let start = Instant::now();
        let mut sum = 0u64;
        for &pos in positions {
            sum = sum.wrapping_add(index.node_at(pos).map_or(0, |h| u64::from(h.idx)));
        }
        let elapsed = start.elapsed();
        std::hint::black_box(sum);
        best = best.min(elapsed);
    }
    best
}

#[test]
fn node_at_query_cost_is_sublinear_in_tree_size() {
    let small_src = const_source(400);
    let large_src = const_source(6400);
    let (small_doc, small_diags) = parse(&small_src);
    let (large_doc, large_diags) = parse(&large_src);
    assert!(small_diags.is_empty(), "small tree parses clean");
    assert!(large_diags.is_empty(), "large tree parses clean");
    let small = small_doc.ast();
    let large = large_doc.ast();
    let small_index = TreeIndex::build(small);
    let large_index = TreeIndex::build(large);

    let small_rows = simple_rows(small);
    let large_rows = simple_rows(large);
    assert!(
        large_rows.len() >= 12 * small_rows.len(),
        "the large tree is much larger: {} vs {} rows",
        large_rows.len(),
        small_rows.len()
    );

    // reference equivalence: every position of the small tree, and a
    // deterministic sample plus total-query edges of the large tree
    for pos in 0..=small_src.len() as u32 {
        assert_eq!(
            small_index.node_at(pos),
            reference_node_at(&small_rows, pos),
            "small tree node_at({pos})"
        );
    }
    let len = large_src.len() as u32;
    let mut probes = query_positions(len, 512);
    probes.extend([
        0,
        len.saturating_sub(1),
        len,
        len.wrapping_add(1),
        u32::MAX - 1,
        u32::MAX,
    ]);
    for pos in probes {
        assert_eq!(
            large_index.node_at(pos),
            reference_node_at(&large_rows, pos),
            "large tree node_at({pos})"
        );
    }

    // fixed query count over both trees; the linear scan would scale
    // with the row ratio (~16x), while the sweep answer is O(log n)
    let count = 50_000;
    let small_positions = query_positions(small_src.len() as u32, count);
    let large_positions = query_positions(len, count);
    let small_time = time_queries(&small_index, &small_positions);
    let large_time = time_queries(&large_index, &large_positions);
    assert!(
        small_time > Duration::ZERO,
        "small tree timing must be nonzero"
    );
    let ratio = large_time.as_secs_f64() / small_time.as_secs_f64();
    eprintln!(
        "node_at scale: small rows={} time={small_time:?}; large rows={} time={large_time:?}; ratio={ratio:.2}",
        small_rows.len(),
        large_rows.len()
    );
    assert!(
        ratio < 4.0,
        "node_at timing grew superlinearly: small={small_time:?}, large={large_time:?}, ratio={ratio:.2} for a {:.1}x row increase",
        large_rows.len() as f64 / small_rows.len() as f64
    );
}
