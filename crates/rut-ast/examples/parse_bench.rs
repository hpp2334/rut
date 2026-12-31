//! Parser hot-path benchmark — a dependency-free timing lane over explicit
//! source files passed on the command line.
//!
//! Usage:
//!   cargo run --release -p rut-ast --example parse_bench -- \
//!     [--iters N] <file> [<file>...]
//!
//! For each file: one warm-up parse, then N timed cold parses (fresh
//! `Interner`, `Doc::parse` through `parse_with_recover`). Prints a stable
//! table (path, bytes, iterations, median ms, MB/s, parses/sec, total ms,
//! error rows) and exits non-zero on malformed arguments, an unreadable
//! file, any diagnostic row, or a tree that differs between the warm-up /
//! first / last parse.

use std::env;
use std::fs;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use rut_ast::parser::parse_with_recover;
use rut_ast::{AstPrinter, Interner};

const DEFAULT_ITERS: usize = 5;

const USAGE: &str = "usage: parse_bench [--iters N] <file> [<file>...]";

fn parse_args(args: impl Iterator<Item = String>) -> Result<(usize, Vec<String>), String> {
    let mut iters = DEFAULT_ITERS;
    let mut files = Vec::new();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        if arg == "--iters" {
            let Some(raw) = args.next() else {
                return Err("--iters requires a value".to_string());
            };
            let parsed = raw
                .parse::<usize>()
                .map_err(|_| format!("invalid iteration count: {raw}"))?;
            if parsed == 0 {
                return Err("--iters must be at least 1".to_string());
            }
            iters = parsed;
        } else if arg.starts_with("--") {
            return Err(format!("unknown option: {arg}"));
        } else {
            files.push(arg);
        }
    }
    if files.is_empty() {
        return Err("at least one file path is required".to_string());
    }
    Ok((iters, files))
}

fn median_ms(durations: &[Duration]) -> f64 {
    let mut sorted = durations.to_vec();
    sorted.sort();
    let mid = sorted.len() / 2;
    let median = if sorted.len().is_multiple_of(2) {
        (sorted[mid - 1] + sorted[mid]) / 2
    } else {
        sorted[mid]
    };
    median.as_secs_f64() * 1000.0
}

struct Row {
    path: String,
    bytes: usize,
    iters: usize,
    median_ms: f64,
    mb_per_s: f64,
    parses_per_s: f64,
    total_ms: f64,
    errors: usize,
}

fn bench_file(path: &str, iters: usize) -> Result<Row, String> {
    let src = fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    let bytes = src.len();

    // One warm-up parse: also gives the reference tree and diagnostics.
    let warm = parse_with_recover(src.clone(), &mut Interner::new());
    let mut errors = warm.ast().errors().len();
    let warm_json = AstPrinter::json_of(&warm);
    drop(warm);

    let mut durations = Vec::with_capacity(iters);
    let mut first_json = String::new();
    let mut last_json = String::new();
    for iter in 0..iters {
        let mut names = Interner::new();
        let input = src.clone();
        let start = Instant::now();
        let doc = parse_with_recover(input, &mut names);
        durations.push(start.elapsed());
        errors = errors.max(doc.ast().errors().len());
        if iter == 0 {
            first_json = AstPrinter::json_of(&doc);
        }
        if iter + 1 == iters {
            last_json = AstPrinter::json_of(&doc);
        }
    }

    if warm_json != first_json || first_json != last_json {
        return Err(format!(
            "{path}: parsed tree differs between warm-up, first and last parse"
        ));
    }

    let median = median_ms(&durations);
    let median_secs = median / 1000.0;
    let mb_per_s = if median_secs > 0.0 {
        bytes as f64 / 1_048_576.0 / median_secs
    } else {
        0.0
    };
    let parses_per_s = if median_secs > 0.0 {
        1.0 / median_secs
    } else {
        0.0
    };
    let total_ms: f64 = durations.iter().map(|d| d.as_secs_f64() * 1000.0).sum();

    Ok(Row {
        path: path.to_string(),
        bytes,
        iters,
        median_ms: median,
        mb_per_s,
        parses_per_s,
        total_ms,
        errors,
    })
}

fn main() -> ExitCode {
    let (iters, files) = match parse_args(env::args().skip(1)) {
        Ok(parsed) => parsed,
        Err(msg) => {
            eprintln!("parse_bench: {msg}\n{USAGE}");
            return ExitCode::from(2);
        }
    };

    let mut rows = Vec::with_capacity(files.len());
    let mut failed = false;
    for path in &files {
        match bench_file(path, iters) {
            Ok(row) => {
                if row.errors > 0 {
                    eprintln!(
                        "parse_bench: {}: {} diagnostic row(s)",
                        row.path, row.errors
                    );
                    failed = true;
                }
                rows.push(row);
            }
            Err(msg) => {
                eprintln!("parse_bench: {msg}");
                failed = true;
            }
        }
    }

    let width = rows
        .iter()
        .map(|r| r.path.len())
        .max()
        .unwrap_or(0)
        .max("file".len());
    println!(
        "{:<width$}  {:>10}  {:>5}  {:>10}  {:>9}  {:>11}  {:>9}  {:>6}",
        "file",
        "bytes",
        "iters",
        "median_ms",
        "MB/s",
        "parses/s",
        "total_ms",
        "errors",
        width = width,
    );
    for row in &rows {
        println!(
            "{:<width$}  {:>10}  {:>5}  {:>10.3}  {:>9.2}  {:>11.1}  {:>9.3}  {:>6}",
            row.path,
            row.bytes,
            row.iters,
            row.median_ms,
            row.mb_per_s,
            row.parses_per_s,
            row.total_ms,
            row.errors,
            width = width,
        );
    }

    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
