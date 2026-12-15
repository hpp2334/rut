//! The per-project install lock — `rut install`'s kernel-enforced
//! mutual exclusion, acquired ONCE at CLI entry before any download
//! or rut.lock write. One lockfile per project under
//! `$RUT_HOME/locks/` (the CANONICAL dir's sha256 names it — the
//! driver's one hashing door, the home resolved through
//! rut-native's [`rut_native::rut_home`]; symlinked spellings share
//! one lock); different projects never wait on each other, readers
//! (`run`/`pack`, the editor) never lock at all, and the global
//! store stays lock-free — content addressing + idempotent publishes
//! make cross-project races safe by construction.
//!
//! The primitive is fd-lock (flock on Unix, LockFileEx on Windows):
//! a kernel-owned ADVISORY lock on a STABLE file — created if
//! missing, never renamed or deleted (locking rut.lock itself would
//! be broken by its own tmp+rename write). A second install WAITS
//! (announced through the caller's sink, bounded by a deadline — never
//! an open-ended block), then proceeds; a crashed or Ctrl-C'd holder
//! releases automatically because the lock rides the fd, so there is no
//! stale-lock cleanup code anywhere. The lockfile's CONTENT is
//! advisory-only — the holder's pid, start time, and command, what a
//! waiter announces and a deadline failure names.

use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use fd_lock::{RwLock, RwLockWriteGuard};

use crate::logic::{Event, Sink};

/// The production wait: how long a second install keeps trying before
/// failing loudly — ten minutes, never an open-ended block.
const WAIT: Duration = Duration::from_secs(10 * 60);

/// The try-again cadence while waiting.
const POLL: Duration = Duration::from_millis(250);

/// The locks root under the rut home — install's mutexes, NOT deps:
/// the path law lives here (rut-native's [`rut_native::rut_home`] is
/// the `$RUT_HOME` resolution).
pub const LOCKS_DIR: &str = "locks";

/// The command line the face handed down for the holder line — the
/// `logic/` tier never reads argv; the face records it once.
static COMMAND: OnceLock<String> = OnceLock::new();

/// Record the invoked command for the holder line (advisory content).
pub(crate) fn record_command(command: String) {
    let _ = COMMAND.set(command);
}

/// `<rut_home>/locks/<sha256(canonical project path)[:16]>.lock` —
/// the per-project INSTALL lock: `rut install`'s kernel-enforced
/// mutual exclusion (readers never lock; the global store stays
/// lock-free). The input must be the project dir's CANONICAL spelling
/// (the caller canonicalizes) so symlinked paths share one lockfile.
/// The file is a STABLE flock target — created if missing, never
/// renamed or deleted (locking rut.lock itself is broken by its own
/// tmp+rename write), and accumulation is accepted (a future `--gc`
/// prunes). The hash is the driver's ONE hashing door
/// ([`rut_driver::EntryMeta::sha256_of`]) — this crate spells no
/// second hash law.
pub fn lock_path(canonical_project: &str) -> PathBuf {
    let hex = rut_driver::EntryMeta::sha256_of(canonical_project.as_bytes());
    PathBuf::from(format!(
        "{}/{LOCKS_DIR}/{}.lock",
        rut_native::rut_home(),
        &hex[..16]
    ))
}

/// The lockfile's open recipe: create if missing (a STABLE file — it
/// is never renamed or deleted), read+write (the holder truncates its
/// info in, waiters read it out). Deliberately NOT truncate-on-open:
/// a waiter must still read the holder's info the current holder
/// wrote — truncation is the holder's move, post-acquisition
/// ([`write_holder`]).
#[allow(clippy::suspicious_open_options)] // no truncate by design — see above
fn open_lock_file(path: &Path) -> Result<std::fs::File, String> {
    std::fs::OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .open(path)
        .map_err(|e| format!("{}: cannot open the install lock: {e}", path.display()))
}

/// WouldBlock (held elsewhere — flock conflicts are per
/// open-file-description, so a second open in THIS process conflicts
/// too) and Interrupted (a Unix signal landed mid-syscall) both mean
/// try again; anything else is a real failure.
fn would_retry(e: &std::io::Error) -> bool {
    matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted)
}

/// The held install lock — releasing is Drop's whole job; the kernel
/// owns the rest (process death releases too). fd-lock's guard
/// borrows the lock it guards, and a guard riding the entry scope
/// needs its lock pinned for the process's lifetime — one lock per
/// run, so `Box::leak` (the tiny allocation rides to process exit).
#[derive(Debug)]
pub struct Guard {
    #[allow(dead_code)] // the FIELD is never read — holding it is the point
    guard: RwLockWriteGuard<'static, std::fs::File>,
}

/// Acquire the project's install lock with the production wait
/// (10 minutes, the contention announced on first try).
pub(crate) fn acquire(project_dir: &Path, events: &mut dyn Sink) -> Result<Guard, String> {
    acquire_with_deadline(project_dir, WAIT, events)
}

/// The acquisition itself, deadline-parameterized so tests wait ~100 ms
/// instead of 10 minutes — the ONLY reason the seam exists; there are
/// no env knobs. Canonicalize → derive the lockfile → mkdir -p the
/// locks root → open (create) → TRY-AND-WAIT: `try_write` every 250 ms
/// until the deadline, announcing the holder (pid, start time) on
/// first contention. On success the holder info is truncated into the
/// lockfile (advisory content — the fd is the lock); on deadline the
/// error names the holder the first acquirer wrote.
pub fn acquire_with_deadline(
    project_dir: &Path,
    timeout: Duration,
    events: &mut dyn Sink,
) -> Result<Guard, String> {
    let canonical = project_dir
        .canonicalize()
        .map_err(|e| format!("{}: {e}", project_dir.display()))?;
    let path = lock_path(&canonical.to_string_lossy());
    let root = path.parent().unwrap_or_else(|| Path::new("/"));
    std::fs::create_dir_all(root).map_err(|e| {
        format!(
            "{}: cannot create the install locks dir: {e}",
            root.display()
        )
    })?;
    let start = Instant::now();
    let mut announced = false;
    let guard = loop {
        // TRY-AND-WAIT: each probe opens fresh and tries; the probe's
        // guard drops at the try, so nothing escapes the iteration and
        // the fd closes with the probe (see `would_retry` for the two
        // retryable errors). Never an open-ended block: the deadline
        // below bounds the whole wait.
        loop {
            let mut probe = RwLock::new(open_lock_file(&path)?);
            match probe.try_write() {
                Ok(_) => break, // acquirable — held by no one right now
                Err(e) if would_retry(&e) => {}
                Err(e) => return Err(format!("{}: cannot lock: {e}", path.display())),
            }
            if start.elapsed() >= timeout {
                return Err(format!(
                    "{}: another install still holds this project after {timeout:?} — {}",
                    path.display(),
                    holder_line(&path),
                ));
            }
            if !announced {
                announced = true;
                events.event(Event::LockWaiting {
                    holder: holder_summary(&path),
                });
            }
            std::thread::sleep(POLL.min(timeout - start.elapsed()));
        }
        // THE TAKE: one fresh fd, its lock leaked for the process
        // lifetime (the escaping guard needs its lock pinned — fd-lock's
        // guard borrows the lock it guards; one box per run). A
        // nanosecond race that loses it — another holder slipped
        // between the probe and the take — simply waits again.
        let held = Box::leak(Box::new(RwLock::new(open_lock_file(&path)?)));
        match held.try_write() {
            Ok(guard) => break guard,
            Err(e) if would_retry(&e) => continue,
            Err(e) => return Err(format!("{}: cannot lock: {e}", path.display())),
        }
    };
    let info = holder_info();
    if let Err(e) = write_holder(&guard, &info) {
        return Err(format!("{}: cannot record the holder: {e}", path.display()));
    }
    Ok(Guard { guard })
}

/// The one line a holder truncates into the lockfile — advisory
/// content, read by waiters: the pid, the start time (`HH:MM`, UTC —
/// std has no local-time story), and the command as invoked (the face
/// records it; empty when a test drives the lock directly).
fn holder_info() -> String {
    let command = COMMAND.get().map(String::as_str).unwrap_or("");
    format!(
        "pid={} started={} command={command}\n",
        std::process::id(),
        wall_clock()
    )
}

/// `HH:MM` of now, UTC.
fn wall_clock() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let day = secs % 86_400;
    format!("{:02}:{:02}", day / 3_600, day % 3_600 / 60)
}

/// Truncate + write the holder info through the guard (its Deref is
/// the locked file).
fn write_holder(mut file: &std::fs::File, info: &str) -> std::io::Result<()> {
    file.set_len(0)?;
    file.write_all(info.as_bytes())
}

/// The holder line as written (trimmed), or an honest unknown when the
/// file is empty or unreadable — the deadline failure's naming.
fn holder_line(path: &Path) -> String {
    std::fs::read_to_string(path)
        .ok()
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| "holder unknown (the lockfile is empty or unreadable)".into())
}

/// The wait message's short form: `pid 4321, started 12:34` parsed out
/// of the holder line, else the line itself.
fn holder_summary(path: &Path) -> String {
    let line = holder_line(path);
    let pid = line.split_whitespace().find(|f| f.starts_with("pid="));
    let started = line.split_whitespace().find(|f| f.starts_with("started="));
    match (pid, started) {
        (Some(p), Some(s)) => format!("{}, {}", p.replace('=', " "), s.replace('=', " ")),
        _ => line,
    }
}
