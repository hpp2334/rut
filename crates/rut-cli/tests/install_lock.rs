//! The install lock's direct acquisition law — deadline waits, holder
//! lines, per-project independence, and symlink canonicalization.

mod common;

use std::path::{Path, PathBuf};
use std::time::Duration;

use common::{scratch, Home};
use fd_lock::RwLock;
use rut_cli::logic::install::lock::{acquire_with_deadline, lock_path, LOCKS_DIR};
use rut_cli::logic::{Event, Sink};

/// The lock tests drive acquisition directly; no output escapes.
struct Noop;

impl Sink for Noop {
    fn event(&mut self, _event: Event) {}
}

/// The lockfile a project's install lock rides — this lane's own
/// derivation, spelled against the test's env (the children carry
/// `RUT_HOME`; this side reads it per call, the same door prod
/// spells).
fn lockfile(dir: &Path) -> PathBuf {
    let canonical = dir.canonicalize().unwrap();
    lock_path(&canonical.to_string_lossy())
}

// a test's wait: short enough to fail fast, long enough for a
// couple of POLL ticks
const SOON: Duration = Duration::from_millis(400);

#[test]
fn the_lock_lands_with_holder_info() {
    let home = Home::new("holder-info");
    let dir = scratch("lock-proj-holder-info");

    let _held = acquire_with_deadline(&dir, SOON, &mut Noop).expect("an uncontended lock acquires");
    let path = lockfile(&dir);
    assert!(path.is_file(), "{}: the lockfile lands", path.display());
    assert!(
        path.starts_with(home.dir().join(LOCKS_DIR)),
        "the lockfile lives under $RUT_HOME/locks"
    );
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(
        text.contains(&format!("pid={}", std::process::id())),
        "{text}"
    );
    assert!(text.contains("started="), "{text}");
    assert!(text.contains("command="), "{text}");
}

#[test]
fn a_second_open_conflicts_until_the_guard_drops() {
    let _home = Home::new("double-fd");
    let dir = scratch("lock-proj-double-fd");

    let held = acquire_with_deadline(&dir, SOON, &mut Noop).expect("acquire");
    let path = lockfile(&dir);
    // the SAME process, a SECOND open of the same lockfile: flock
    // conflicts are per open-file-description, so this open sees
    // the held lock — the kernel owns the exclusion, not us
    #[allow(clippy::suspicious_open_options)] // no truncate: this open reads the holder's info
    let file = std::fs::OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .open(&path)
        .unwrap();
    let mut second = RwLock::new(file);
    assert!(
        second.try_write().is_err(),
        "a second open of a held lockfile conflicts"
    );
    // and the guard's Drop releases it — no stale-lock residue
    drop(held);
    assert!(
        second.try_write().is_ok(),
        "the kernel lock releases with the guard"
    );
}

#[test]
fn the_deadline_error_names_the_holder() {
    let _home = Home::new("deadline");
    let dir = scratch("lock-proj-deadline");

    let _held = acquire_with_deadline(&dir, SOON, &mut Noop).expect("the first acquire");
    let err = acquire_with_deadline(&dir, Duration::from_millis(100), &mut Noop)
        .expect_err("the second acquire must hit its deadline");
    // the error names the holder the first acquirer wrote — pid,
    // start time, command — so the failure is actionable
    assert!(
        err.contains(&format!("pid={}", std::process::id())),
        "{err}"
    );
    assert!(err.contains("started="), "{err}");
    assert!(err.contains("command="), "{err}");
    assert!(
        err.contains("another install still holds this project"),
        "{err}"
    );
}

#[test]
fn different_projects_never_contend() {
    let _home = Home::new("parallel");
    let a = scratch("lock-proj-parallel-a");
    let b = scratch("lock-proj-parallel-b");

    // both held at once — different projects run in parallel (the
    // derivation gives them different lockfiles)
    let _a = acquire_with_deadline(&a, SOON, &mut Noop).expect("project A acquires");
    let _b = acquire_with_deadline(&b, SOON, &mut Noop).expect("project B acquires beside A");
    assert_ne!(lockfile(&a), lockfile(&b));
}

#[cfg(unix)]
#[test]
fn symlinked_spellings_share_one_lock() {
    let _home = Home::new("symlink");
    let dir = scratch("lock-proj-symlink");
    let alias = dir.join("alias-of-symlink");
    let _ = std::fs::remove_file(&alias);
    std::os::unix::fs::symlink(&*dir, &alias).unwrap();

    // the canonicalization law: the alias resolves to the same
    // project, so it CONTENDS on the same lockfile
    let _held = acquire_with_deadline(&dir, SOON, &mut Noop).expect("the dir spelling acquires");
    let err = acquire_with_deadline(&alias, Duration::from_millis(100), &mut Noop)
        .expect_err("the alias spelling contends");
    assert!(
        err.contains(&format!("pid={}", std::process::id())),
        "the alias waits on the SAME lock: {err}"
    );
}
