//! The command faces: one per `Cli` variant. A face owns the clap arg
//! types, the stdout/stderr streams, and the exit code; the operation it
//! calls lives in `logic/`.

pub(crate) mod dump;
pub(crate) mod fmt;
pub(crate) mod install;
pub(crate) mod new;
pub(crate) mod pack;
pub(crate) mod provider;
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
pub(crate) fn fail_with_recovery(project: &Path, f: impl Into<logic::Failure>) -> ! {
    let f = f.into();
    match logic::deps::store::evict_poisoned(project, &f.text) {
        Some(url) => {
            eprint!("{}", f.text);
            eprintln!(
                "evicted the poisoned cache entry for {url} — it re-fetches on the next install"
            );
            exit_by(f.kind)
        }
        None => fail(f),
    }
}

/// Map the operation's refusal class to the process exit code.
fn exit_by(kind: FailureKind) -> ! {
    std::process::exit(match kind {
        FailureKind::Usage => 2,
        FailureKind::Runtime => 1,
    })
}
