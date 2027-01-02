//! The tree golden — the regression net over the whole parse. Every
//! observable read (the printer's frozen JSON, the diag panel, the
//! index's whole geometry answer) is hashed per input and pinned
//! against a committed fixture, so a restructuring task proves its
//! reads byte-identical and a behavior task names the rows its law
//! changed.
//!
//! Inputs: every corpus file (keyed by its repo-relative path), a
//! deterministic fuzz set of 2,000 strings (`fuzz/0000`…`fuzz/1999`)
//! built by the shared generator (`common::fuzz_inputs` — one
//! xorshift64 stream seeded `0x5eed_5eed_5eed_5eed`, 0..=120 fragment
//! picks per string, index = `next() % table.len()`), and the shared
//! hand-written recovery-shape table (`shape/000`…`shape/111`,
//! `common::recovery_shapes` — the key is the index into that
//! function, so the table's order is the contract; task 1A appended
//! the recovery plan's 24 class A–C shapes as `shape/088`…`shape/111`
//! once the envelope law made their trees ride). The hashes are
//! FNV-1a 64, implemented here (`std`'s `DefaultHasher` is not stable
//! across toolchains).
//!
//! Modes via `RUT_AST_TREE_GOLDEN`: unset — compare against the
//! fixture, failing with up to 40 drifted keys; `write` — rewrite the
//! fixture and pass; any other value — a key: print that input's tree
//! JSON, panel and reads, then pass.

mod common;

use common::corpus_files;

use rut_ast::{AstPrinter, Doc, Interner, TreeIndex};

/// the fixture's path on disk — where `write` mode records the
/// baseline (the file itself rides the build via `include_str!`).
const FIXTURE_PATH: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/tree_golden.txt"
);

/// one golden input — the key names it, the source parses once.
struct Input {
    key: String,
    src: String,
}

/// one record — the three hashed reads plus the panel's row count.
struct Record {
    key: String,
    tree: u64,
    panel: u64,
    reads: u64,
    rows: usize,
}

impl Record {
    /// the fixture line: `key\ttree\tpanel\treads\trows`.
    fn line(&self) -> String {
        format!(
            "{}\t{}\t{}\t{}\t{}\n",
            self.key,
            Hex(self.tree),
            Hex(self.panel),
            Hex(self.reads),
            self.rows
        )
    }
}

/// a hash rendered its one way — lowercase 16-digit hex (the fixture
/// line and the drift report spell it identically).
struct Hex(u64);

impl std::fmt::Display for Hex {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:016x}", self.0)
    }
}

#[test]
fn every_read_matches_the_committed_baseline() {
    let inputs = collect_inputs();
    let computed: Vec<Record> = inputs.iter().map(compute_record).collect();
    match std::env::var("RUT_AST_TREE_GOLDEN").as_deref() {
        Ok("write") => write_fixture(&computed),
        Ok(key) => print_input(&inputs, key),
        Err(_) => compare(&computed),
    }
}

/// every golden input — the corpus, then the fuzz set, then the
/// recovery shapes, sorted by key.
fn collect_inputs() -> Vec<Input> {
    let mut inputs = corpus_inputs();
    inputs.extend(fuzz_inputs());
    inputs.extend(recovery_shape_inputs());
    inputs.sort_by(|a, b| a.key.cmp(&b.key));
    inputs
}

/// the corpus files as inputs, keyed by their repo-relative path.
fn corpus_inputs() -> Vec<Input> {
    let repo_root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("the repo root resolves");
    let files = corpus_files();
    assert!(!files.is_empty(), "the corpus roots must exist");
    files
        .into_iter()
        .map(|path| {
            let key = path
                .canonicalize()
                .expect("the corpus file resolves")
                .strip_prefix(&repo_root)
                .expect("a corpus file lives under the repo root")
                .display()
                .to_string();
            let src = std::fs::read_to_string(&path).expect("corpus file is readable");
            Input { key, src }
        })
        .collect()
}

/// the fuzz set — the shared generator's 2,000 strings (one stream,
/// one fragment table: the oracle suite and this one see the same
/// inputs).
fn fuzz_inputs() -> Vec<Input> {
    common::fuzz_inputs(2_000)
        .into_iter()
        .map(|(key, src)| Input { key, src })
        .collect()
}

/// the hand-written recovery shapes — the shared table's rows keyed
/// `shape/NNN` by their index into `common::recovery_shapes` (the
/// table's order is the contract; task 1A appends).
fn recovery_shape_inputs() -> Vec<Input> {
    common::recovery_shapes()
        .into_iter()
        .enumerate()
        .map(|(i, src)| Input {
            key: format!("shape/{i:03}"),
            src,
        })
        .collect()
}

/// parse once, hash the three observable reads.
fn compute_record(input: &Input) -> Record {
    let doc = Doc::parse(input.src.clone(), &mut Interner::new());
    let ast = doc.ast();
    let panel = {
        let mut panel = String::new();
        for d in ast.errors() {
            panel.push_str(&format!("{}..{} {}\n", d.span.lo, d.span.hi, d.message));
        }
        panel
    };
    let rows = ast.errors().len();
    Record {
        key: input.key.clone(),
        tree: fnv1a(AstPrinter::json_of(&doc).as_bytes()),
        panel: fnv1a(panel.as_bytes()),
        reads: fnv1a(geometry_sweep(&doc).as_bytes()),
        rows,
    }
}

/// THE READS VIEW — the index's whole geometry answer: for every
/// position `0..=len`, the deepest node as one `kind#idx lo..hi` line
/// (`-` where no span contains the position). The consumer-side
/// derived pass (`TreeIndex::build`) hashed over its full answer — a
/// parent row or breakpoint drift cannot hide.
fn geometry_sweep(doc: &Doc) -> String {
    let ast = doc.ast();
    let index = TreeIndex::build(ast);
    let mut out = String::new();
    for pos in 0..=doc.len() {
        match index.node_at(pos) {
            Some(h) => {
                let s = ast.span_of(h);
                out.push_str(&format!("{:?}#{} {}..{}\n", h.kind, h.idx, s.lo, s.hi));
            }
            None => out.push_str("-\n"),
        }
    }
    out
}

/// FNV-1a 64 — the one stable hash (std's `DefaultHasher` keys on the
/// running toolchain).
fn fnv1a(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3); // the spec: mod 2^64
    }
    h
}

/// the committed baseline, parsed back into records (sorted by key,
/// as written).
fn pinned_records() -> Vec<Record> {
    include_str!("fixtures/tree_golden.txt")
        .lines()
        .filter(|l| !l.is_empty())
        .map(parse_record)
        .collect()
}

/// one fixture line back into its record.
fn parse_record(line: &str) -> Record {
    let cols: Vec<&str> = line.split('\t').collect();
    assert!(
        cols.len() == 5,
        "a golden record has five tab-separated columns: {line:?}"
    );
    Record {
        key: cols[0].to_string(),
        tree: u64::from_str_radix(cols[1], 16).expect("the tree hash is hex"),
        panel: u64::from_str_radix(cols[2], 16).expect("the panel hash is hex"),
        reads: u64::from_str_radix(cols[3], 16).expect("the reads hash is hex"),
        rows: cols[4].parse().expect("the panel row count"),
    }
}

/// default mode — the computed reads must equal the committed baseline.
fn compare(computed: &[Record]) {
    let (rows, total) = drifted_rows(&pinned_records(), computed);
    assert!(
        rows.is_empty(),
        "{total} of {} golden reads drifted from the baseline:\n{}",
        computed.len(),
        rows.join("\n")
    );
}

/// the drift report — every changed, appeared and disappeared key as
/// `key  tree old→new  panel old→new  rows`, oldest key first, at
/// most 40 rows; answers the rows and the total count.
fn drifted_rows(pinned: &[Record], computed: &[Record]) -> (Vec<String>, usize) {
    let pinned: std::collections::HashMap<&str, &Record> =
        pinned.iter().map(|r| (r.key.as_str(), r)).collect();
    let computed_keys: std::collections::HashSet<&str> =
        computed.iter().map(|r| r.key.as_str()).collect();
    let mut rows: Vec<String> = computed
        .iter()
        .filter_map(|b| match pinned.get(b.key.as_str()) {
            Some(&a) if same_reads(a, b) => None,
            a => Some(drift_row(a.copied(), Some(b))),
        })
        .chain(
            pinned
                .values()
                .filter(|a| !computed_keys.contains(a.key.as_str()))
                .map(|a| drift_row(Some(*a), None)),
        )
        .collect();
    rows.sort();
    let total = rows.len();
    rows.truncate(40);
    (rows, total)
}

/// all four pinned columns agree.
fn same_reads(a: &Record, b: &Record) -> bool {
    a.tree == b.tree && a.panel == b.panel && a.reads == b.reads && a.rows == b.rows
}

/// one report row — `key  tree old→new  panel old→new  rows`.
fn drift_row(pinned: Option<&Record>, computed: Option<&Record>) -> String {
    let key = pinned.or(computed).expect("one side exists").key.as_str();
    format!(
        "{key}  tree {}  panel {}  rows {}",
        old_new(pinned.map(|r| Hex(r.tree)), computed.map(|r| Hex(r.tree))),
        old_new(pinned.map(|r| Hex(r.panel)), computed.map(|r| Hex(r.panel))),
        old_new(pinned.map(|r| r.rows), computed.map(|r| r.rows)),
    )
}

/// `old→new`, naming the side that is absent.
fn old_new<T: std::fmt::Display>(old: Option<T>, new: Option<T>) -> String {
    match (old, new) {
        (Some(o), Some(n)) => format!("{o}→{n}"),
        (Some(o), None) => format!("{o}→<absent>"),
        (None, Some(n)) => format!("<absent>→{n}"),
        (None, None) => unreachable!("one side of the diff exists"),
    }
}

/// `RUT_AST_TREE_GOLDEN=write` — record the baseline over the fixture.
fn write_fixture(records: &[Record]) {
    let text: String = records.iter().map(Record::line).collect();
    std::fs::write(FIXTURE_PATH, &text).expect("write the golden fixture");
    println!("wrote {} records to {FIXTURE_PATH}", records.len());
}

/// `RUT_AST_TREE_GOLDEN=<key>` — print the input's three views.
fn print_input(inputs: &[Input], key: &str) {
    let Some(input) = inputs.iter().find(|i| i.key == key) else {
        panic!("no golden input keyed {key:?}");
    };
    let doc = Doc::parse(input.src.clone(), &mut Interner::new());
    println!("=== tree: {key} ===\n{}", AstPrinter::json_of(&doc));
    println!("=== panel ===");
    for d in doc.ast().errors() {
        println!("{}..{} {}", d.span.lo, d.span.hi, d.message);
    }
    println!("=== reads ===\n{}", geometry_sweep(&doc));
}
