//! the invocation designation: which `entry fn` the run calls.

use super::RunError;

/// The entry-fn set of the root module. Exactly one `entry fn` runs
/// the program; several require `--entry <name>`; none is nothing to
/// run. `main` is an ordinary NAME — the compiler has no main
/// convention to fall back to.
pub(crate) fn designate(
    entry: Option<String>,
    prog: &rut_ir::program::Program,
) -> Result<String, RunError> {
    let entries: Vec<String> = prog
        .entry_points
        .iter()
        .map(|(n, _)| prog.name_of(*n).to_string())
        .collect();
    match entry {
        Some(name) => {
            if !entries.contains(&name) {
                return Err(match entries.as_slice() {
                    [] => RunError::NoSuchEntryEmpty { name },
                    _ => RunError::NoSuchEntry {
                        name,
                        entries: entries.join(", "),
                    },
                });
            }
            Ok(name)
        }
        None => match entries.as_slice() {
            [one] => Ok(one.clone()),
            [] => Err(RunError::NoEntry),
            many => Err(RunError::ManyEntries {
                count: many.len(),
                names: many.join(", "),
            }),
        },
    }
}
