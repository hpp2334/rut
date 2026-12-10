//! The run domain: ONE execution lane — a package directory packs into
//! a source zip in memory, a packed source zip is read as-is, and both
//! compile through the host chain, verify, and drive. There is no run
//! cache: every run compiles the sources it was given.
//!
//! The operation answers `Result<(), RunError>`; the program's own
//! stdout is the caller's `log` callback (an owned `'static` closure —
//! the logger host owns its sink for the VM's lifetime). Nothing here
//! prints.

mod drive;
mod entry;

use std::path::Path;

use crate::logic::deps;
use crate::logic::{Failure, Sink};

/// Why a run refused. The message lives on the variant; the `From`
/// impl maps each variant to the face's exit class.
#[derive(Debug, thiserror::Error)]
pub(crate) enum RunError {
    /// the install-first gate's preformatted block
    #[error("{0}")]
    Gate(String),
    /// the packer refused the directory
    #[error("run: {0}")]
    Pack(String),
    /// the input could not be read
    #[error("run: cannot read {path}: {source}")]
    Read {
        path: String,
        source: std::io::Error,
    },
    /// the source zip did not parse
    #[error("run: {path}: {why}")]
    Parse { path: String, why: String },
    /// a host package is a declaration surface, not a program
    #[error("run: {path} is a host package — it carries a declaration surface, nothing to run; bind its rows from the embedder (`Session::builder().host(..)` — the binding lane)")]
    Host { path: String },
    /// the compile refused
    #[error("{0}")]
    Compile(String),
    /// the compile carried diagnostics (the rendered block)
    #[error("{0}")]
    Diags(String),
    /// the compile emitted no binary
    #[error("no program emitted")]
    NoProgram,
    /// the verifier refused the linked program
    #[error("verify: {0}")]
    Verify(String),
    /// `--entry` named a fn the program does not declare (no entry fns)
    #[error("run: no `entry fn {name}` — this program declares no entry fns at all")]
    NoSuchEntryEmpty { name: String },
    /// `--entry` named a fn the program does not declare
    #[error("run: no `entry fn {name}` — this program's entry fns: {entries}")]
    NoSuchEntry { name: String, entries: String },
    /// the program declares no entry fn
    #[error("no `entry fn` — nothing to run (declare one: `entry fn main() {{ .. }}`)")]
    NoEntry,
    /// several entry fns and no designation
    #[error("{count} entry fns ({names}) — name one with `--entry <fn>`")]
    ManyEntries { count: usize, names: String },
    /// the VM refused to boot
    #[error("boot: {0}")]
    Boot(String),
    /// the VM trapped
    #[error("trap: {name} — {msg}")]
    Trap { name: String, msg: String },
}

impl From<RunError> for Failure {
    fn from(e: RunError) -> Failure {
        let usage = matches!(
            &e,
            RunError::Gate(_)
                | RunError::Read { .. }
                | RunError::Parse { .. }
                | RunError::Host { .. }
        );
        let text = e.to_string();
        if usage {
            Failure::usage(text)
        } else {
            Failure::runtime(text)
        }
    }
}

/// One run request: the input path, the optional entry designation and
/// overload budget.
pub(crate) struct Request<'a> {
    pub(crate) path: &'a str,
    pub(crate) entry: Option<String>,
    pub(crate) fuel: Option<u64>,
}

/// `rut run <path>` — a directory packs a source zip in memory (the
/// install-first gate first: run never networks), a `.zip` reads as-is,
/// then THE ONE LANE over the decoded program. `log` is the program's
/// stdout (the logger host), supplied by the face as an owned `'static`
/// closure.
pub(crate) fn execute(
    req: &Request<'_>,
    _events: &mut dyn Sink,
    log: impl FnMut(&str) + 'static,
) -> Result<(), RunError> {
    let path = req.path;
    let p = Path::new(path);
    let bytes = if p.is_dir() {
        // the directory lane: the install-first gate (run never
        // networks — a missing url dep is one aggregated refusal),
        // then the driver's packer (the walk, the dev tables, the
        // source-zip emission — the directory's only door) over the
        // store-as-depot. The packed source is what this run executes.
        let closure = deps::walk::UrlDepClosure::of(p);
        if let Err(e) = deps::store::ensure_cached(&closure) {
            return Err(RunError::Gate(deps::store::ensure_refusal("run", &e)));
        }
        let fs = rut_native::Disk::new();
        let mut depot_fs = rut_native::Disk::new();
        let depot = deps::store::depot(&mut depot_fs);
        match rut_driver::Packer::builder(&fs, &depot)
            .build()
            .pack(&p.to_string_lossy())
        {
            Ok(packed) => packed.bytes().to_vec(),
            Err(e) => return Err(RunError::Pack(e.to_string())),
        }
    } else {
        // the packed lane: the zip's bytes decode straight into the
        // program value (the source-zip grammar is the only one)
        std::fs::read(p).map_err(|e| RunError::Read {
            path: path.to_string(),
            source: e,
        })?
    };
    let archive = rut_driver::Bundle::parse(&bytes).map_err(|e| RunError::Parse {
        path: path.to_string(),
        why: e.to_string(),
    })?;
    refuse_host(&archive, path)?;
    run_program(archive, req.entry.clone(), req.fuel, log)
}

/// The host-shape spelling of the refusal, for the lane that holds the
/// decoded program: a host package's root is its `mod.d.rut` surface —
/// nothing to run.
fn refuse_host(archive: &rut_driver::Bundle, path: &str) -> Result<(), RunError> {
    if archive.is_host() {
        return Err(RunError::Host {
            path: path.to_string(),
        });
    }
    Ok(())
}

/// The one program lane: a decoded source program compiles through the
/// host chain — a compile with diagnostics dies here (the rustc-style
/// render over the program's own sources) — then the entry fn runs.
fn run_program(
    archive: rut_driver::Bundle,
    entry: Option<String>,
    fuel: Option<u64>,
    log: impl FnMut(&str) + 'static,
) -> Result<(), RunError> {
    // the program's own source pkgs back the diag renderer's file
    // labels (source bodies carry text) — read before the program moves
    // into the chain
    let sources = program_sources(&archive);
    let mut chain = rut_driver::Session::builder().bundle(archive);
    for pkg in [
        rut_std::async_host::pkg(),
        rut_std::strbuild::pkg(),
        rut_std::http::pkg(),
    ] {
        chain = chain.host(pkg);
    }
    chain = chain.host(rut_std::logger::pkg(log));
    let compiled = chain
        .build()
        .compile()
        .map_err(|e| RunError::Compile(e.to_string()))?;
    if !compiled.graph.diags.is_empty() {
        let borrowed: std::collections::BTreeMap<String, &str> = sources
            .iter()
            .map(|(k, v)| (k.clone(), v.as_str()))
            .collect();
        return Err(RunError::Diags(rut_lexer::diag::render_diags_grouped(
            &compiled.graph.diags,
            &borrowed,
            None,
        )));
    }
    if compiled.graph.program.is_none() {
        return Err(RunError::NoProgram);
    }
    if let Err(e) = rut_vm::verify::verify(compiled.graph.program.as_ref().unwrap()) {
        return Err(RunError::Verify(e.to_string()));
    }
    let prog = compiled
        .graph
        .program
        .clone()
        .expect("a verified run carries its program");
    let entry_name = entry::designate(entry, &prog)?;
    drive::run_entry(compiled, &entry_name, fuel)
}

/// The diag renderer's file → text map over a program's source pkgs —
/// the root body plus every mod-tree file.
fn program_sources(program: &rut_driver::Bundle) -> std::collections::BTreeMap<String, String> {
    let mut out = std::collections::BTreeMap::new();
    for pkg in program.pkgs() {
        let src = pkg.src();
        if !src.is_empty() {
            out.insert(pkg.name().to_string(), src.to_string());
        }
        for (path, m) in pkg.children() {
            out.insert(format!("{}/{}", pkg.name(), path), m.text.clone());
        }
    }
    out
}
