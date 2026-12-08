//! the invocation designation: which `entry fn` the run calls.

use crate::logic::Failure;

/// The entry-fn set of the root module. Exactly one `entry fn` runs
/// the program; several require `--entry <name>`; none is nothing to
/// run. `main` is an ordinary NAME — the compiler has no main
/// convention to fall back to.
pub(crate) fn designate(
    entry: Option<String>,
    prog: &rut_core::binary::Program,
) -> Result<String, Failure> {
    let entries: Vec<String> = prog
        .exports
        .iter()
        .map(|(n, _)| prog.name_of(*n).to_string())
        .collect();
    match entry {
        Some(name) => {
            if !entries.contains(&name) {
                return Err(Failure::runtime(match entries.as_slice() {
                    [] => format!(
                        "run: no `entry fn {name}` — this program declares no entry fns at all"
                    ),
                    _ => format!(
                        "run: no `entry fn {name}` — this program's entry fns: {}",
                        entries.join(", ")
                    ),
                }));
            }
            Ok(name)
        }
        None => match entries.as_slice() {
            [one] => Ok(one.clone()),
            [] => Err(Failure::runtime(
                "no `entry fn` — nothing to run (declare one: `entry fn main() { .. }`)",
            )),
            many => Err(Failure::runtime(format!(
                "{} entry fns ({}) — name one with `--entry <fn>`",
                many.len(),
                many.join(", ")
            ))),
        },
    }
}
