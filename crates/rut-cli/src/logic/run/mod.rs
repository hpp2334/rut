//! The run domain: ONE execution lane — a package directory packs into
//! a source zip in memory, a packed source zip is read as-is, and both
//! compile through the host chain, verify, and drive. There is no run
//! cache: every run compiles the sources it was given.
//!
//! The operation answers `Result<(), RunError>`; the program's own
//! stdout is the caller's `log` callback (an owned `'static` closure —
//! the ink pkg owns its sink for the VM's lifetime). Nothing here
//! prints.

mod drive;

pub use drive::run_offer;
mod offer;

use std::path::Path;

use crate::logic::pack::PackError;
use crate::logic::{Failure, FailureKind, Sink};

/// Why a run refused. The message lives on the variant; the `From`
/// impl maps each variant to the face's exit class. Refusals carry the
/// `run:` prefix once; source diagnostic blocks render raw (exit 1).
#[derive(Debug)]
pub enum RunError {
    /// the install-first gate's refusal (unprefixed; Display adds `run:`)
    Gate(String),
    /// the packer refused the directory (class carried by PackError:
    /// source block exit 1 raw, tree/input/manifest refusal exit 2)
    Pack(PackError),
    /// the input could not be read
    Read {
        path: String,
        source: std::io::Error,
    },
    /// the input path is not a runnable unit (missing path/no manifest)
    NotRunnable(String),
    /// the source zip did not parse
    Parse { path: String, why: String },
    /// the compile refused
    Compile(String),
    /// the compile carried diagnostics (the rendered block)
    Diags(String),
    /// `--offer` named a function the program does not declare (no offer functions)
    NoSuchOfferEmpty { name: String },
    /// `--offer` named a function the program does not declare
    NoSuchOffer { name: String, offers: String },
    /// the program declares no offer function
    NoOffer,
    /// several offer functions and no designation
    ManyOffers { count: usize, names: String },
    /// provider policy refusal
    Policy(String),
    /// the engine refused to boot
    Boot(String),
    /// the engine trapped (the full rendered trap block)
    Trap {
        trap: rut_host::Trap,
        report: String,
    },
}

impl std::fmt::Display for RunError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RunError::Gate(text) => write!(f, "run: {text}"),
            RunError::Pack(err) if err.is_source() => write!(f, "{err}"),
            RunError::Pack(err) => write!(f, "run: {err}"),
            RunError::Read { path, source } => write!(f, "run: cannot read {path}: {source}"),
            RunError::NotRunnable(text) => write!(f, "run: {text}"),
            RunError::Parse { path, why } => write!(f, "run: {path}: {why}"),
            RunError::Compile(text) => f.write_str(text),
            RunError::Diags(text) => f.write_str(text),
            RunError::NoSuchOfferEmpty { name } => write!(
                f,
                "run: no `offer function {name}` — this program declares no offer functions at all"
            ),
            RunError::NoSuchOffer { name, offers } => write!(
                f,
                "run: no `offer function {name}` — this program's offer functions: {offers}"
            ),
            RunError::NoOffer => f.write_str(
                "no `offer function` — nothing to run (declare one: `offer function main() {{ .. }}`)",
            ),
            RunError::ManyOffers { count, names } => {
                write!(
                    f,
                    "{count} offer functions ({names}) — name one with `--offer <function>`"
                )
            }
            RunError::Policy(text) => write!(f, "provider policy: {text}"),
            RunError::Boot(text) => write!(f, "boot: {text}"),
            RunError::Trap { report, .. } => f.write_str(report),
        }
    }
}

impl std::error::Error for RunError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            RunError::Read { source, .. } => Some(source),
            RunError::Pack(err) => Some(err),
            _ => None,
        }
    }
}

impl From<RunError> for Failure {
    fn from(e: RunError) -> Failure {
        let kind = match &e {
            RunError::Gate(_)
            | RunError::Read { .. }
            | RunError::NotRunnable(_)
            | RunError::Parse { .. } => FailureKind::Usage,
            // `run` and `pack` agree on the pack refusal's class: a
            // manifest/packer refusal is usage (2); a source diagnostic
            // block is runtime (1).
            RunError::Pack(err) => err.kind(),
            RunError::Compile(_)
            | RunError::Diags(_)
            | RunError::NoSuchOfferEmpty { .. }
            | RunError::NoSuchOffer { .. }
            | RunError::NoOffer
            | RunError::ManyOffers { .. }
            | RunError::Policy(_)
            | RunError::Boot(_)
            | RunError::Trap { .. } => FailureKind::Runtime,
        };
        let text = e.to_string();
        match kind {
            FailureKind::Usage => Failure::usage(text),
            FailureKind::Runtime => Failure::runtime(text),
        }
    }
}

/// One run input's shape: a package directory or a packed source zip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InputKind {
    Directory,
    Zip,
}

/// Probe the input shape, reporting IO failures as IO instead of
/// turning a permission-denied metadata/read into "no manifest". A
/// missing path or a directory without `rut.jsonc` is the runnable-unit
/// refusal; every other metadata/manifest read failure is
/// `cannot read <path>: <io>`.
fn probe(path: &str) -> Result<InputKind, RunError> {
    let p = Path::new(path);
    let meta = match std::fs::metadata(p) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(RunError::NotRunnable(format!(
                "{path} is not a runnable unit — give a package directory (it needs a `rut.jsonc` \
                 manifest with a `name`, and the `src/index.rut` body beside it) or a packed source zip \
                 (`.zip`)"
            )));
        }
        Err(source) => {
            return Err(RunError::Read {
                path: path.to_string(),
                source,
            });
        }
    };
    if meta.is_dir() {
        let manifest = p.join(rut_driver::bundle::MANIFEST_NAME);
        let manifest_shown = manifest.display().to_string();
        return match std::fs::read(&manifest) {
            Ok(_) => Ok(InputKind::Directory),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                // a dangling manifest symlink is present-but-unreadable,
                // not "no manifest"
                match std::fs::symlink_metadata(&manifest) {
                    Ok(_) => Err(RunError::Read {
                        path: manifest_shown,
                        source: e,
                    }),
                    Err(me) if me.kind() == std::io::ErrorKind::NotFound => {
                        Err(RunError::NotRunnable(format!(
                            "{} is not a runnable unit — no `rut.jsonc` manifest (a package directory \
                             needs one with a `name`, and the `src/index.rut` body beside it; or run a packed \
                             source zip)",
                            manifest.display()
                        )))
                    }
                    Err(me) => Err(RunError::Read {
                        path: manifest_shown,
                        source: me,
                    }),
                }
            }
            Err(source) => Err(RunError::Read {
                path: manifest_shown,
                source,
            }),
        };
    }
    if meta.is_file() && p.extension().is_some_and(|e| e == "zip") {
        return Ok(InputKind::Zip);
    }
    // every program is a manifest'd dir or its packed source zip — a
    // loose file has no shape to fall back to
    Err(RunError::NotRunnable(format!(
        "{path} is not a runnable unit — give a package directory (it needs a `rut.jsonc` \
         manifest with a `name`, and the `src/index.rut` body beside it) or a packed source zip \
         (`.zip`)"
    )))
}

/// One run request: the input path, the optional offer designation and
/// overload budget.
pub struct Request<'a> {
    pub path: &'a str,
    pub offer: Option<String>,
    pub fuel: Option<u64>,
    pub allow_native_provider: Vec<String>,
}

/// `rut run <path>` — a directory packs a source zip in memory (the
/// install-first gate first: run never networks), a `.zip` reads as-is,
/// then THE ONE LANE over the decoded program. `log` is the program's
/// stdout (the ink pkg), supplied by the face as an owned `'static`
/// closure.
pub fn execute(
    req: &Request<'_>,
    _events: &mut dyn Sink,
    log: impl FnMut(&str) + 'static,
) -> Result<(), RunError> {
    let path = req.path;
    let p = Path::new(path);
    let bytes = match probe(path)? {
        InputKind::Directory => {
            // the directory lane: the same closure/packer gates as
            // pack — the install-first gate (run never networks — a
            // missing url dep is one aggregated refusal), then the
            // driver's packer over the store-as-depot.
            crate::logic::pack::pack_bytes(p, "run").map_err(RunError::Pack)?
        }
        InputKind::Zip => {
            // the packed lane: the zip's bytes decode straight into the
            // program value (the source-zip grammar is the only one)
            std::fs::read(p).map_err(|e| RunError::Read {
                path: path.to_string(),
                source: e,
            })?
        }
    };
    let archive = rut_driver::Bundle::parse(&bytes).map_err(|e| RunError::Parse {
        path: path.to_string(),
        why: e.to_string(),
    })?;
    run_program(
        archive,
        req.offer.clone(),
        req.fuel,
        &req.allow_native_provider,
        log,
    )
}

/// The one program lane: a decoded source program compiles through the
/// host chain — a compile with diagnostics dies here (the rustc-style
/// render over the session's own mounted files) — then the offer function
/// runs.
fn run_program(
    archive: rut_driver::Bundle,
    offer: Option<String>,
    fuel: Option<u64>,
    allow_native: &[String],
    mut log: impl FnMut(&str) + 'static,
) -> Result<(), RunError> {
    let compiled = rut_driver::Session::builder()
        .bundle(archive)
        .build()
        .compile()
        .map_err(|e| RunError::Compile(e.to_string()))?;
    if !compiled.diags().is_empty() {
        return Err(RunError::Diags(compiled.render_diags()));
    }
    let Some(emitted) = compiled.emitted() else {
        return Err(RunError::Compile("compile emitted no program".into()));
    };
    let offers: Vec<String> = emitted.offers.iter().map(|o| o.name.clone()).collect();
    let offer_name = offer::designate(offer, &offers)?;
    drive::run_offer(compiled, &offer_name, fuel, allow_native, &mut log)
}
