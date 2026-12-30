//! The command faces: one per `Cli` variant. A face owns the clap arg
//! types, the stdout/stderr streams, and the exit code; the operation it
//! calls lives in `logic/`.

pub(crate) mod dump;
pub(crate) mod fmt;
pub(crate) mod install;
pub(crate) mod new;
pub(crate) mod pack;
pub(crate) mod publish;
pub(crate) mod run;

use std::path::Path;

use rut_cli::logic::{self, FailureKind};

/// The one exit door: print the operation's stderr block, then exit by
/// its class (usage → 2, runtime → 1). Any domain error converts in.
pub(crate) fn fail(f: impl Into<logic::Failure>) -> ! {
    let f = f.into();
    eprint!("{}", f.text);
    exit_by(f.kind)
}

/// The recovery door: print the block, then — when a lock row names the
/// url the text names — the eviction line, then exit. The eviction line
/// stays byte-identical: "evicted the poisoned cache entry for {url} —
/// it re-fetches on the next install".
pub(crate) fn fail_with_recovery(cmd: &str, project: &Path, f: impl Into<logic::Failure>) -> ! {
    let f = f.into();
    match logic::deps::store::evict_poisoned(project, &f.text) {
        Ok(Some(url)) => {
            eprint!("{}", f.text);
            eprintln!(
                "evicted the poisoned cache entry for {url} — it re-fetches on the next install"
            );
            exit_by(f.kind)
        }
        Ok(None) => fail(f),
        Err(lock_err) => {
            // the lock could not be read while checking for a poisoned
            // entry: the lock refusal is loud alongside the failure,
            // through the same one command prefix — and never repeated
            // when the primary refusal already carries the lock text
            eprint!("{}", f.text);
            if !f.text.contains(&lock_err) {
                let prefix = format!("{cmd}: ");
                if lock_err.starts_with(&prefix) {
                    eprintln!("{lock_err}");
                } else {
                    eprintln!("{prefix}{lock_err}");
                }
            }
            exit_by(f.kind)
        }
    }
}

/// Map the operation's refusal class to the process exit code.
fn exit_by(kind: FailureKind) -> ! {
    std::process::exit(match kind {
        FailureKind::Usage => 2,
        FailureKind::Runtime => 1,
    })
}
