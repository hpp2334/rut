//! the invocation designation: which `offer function` the run calls.

use super::RunError;

/// The offer-function set of the root module. Exactly one `offer function` runs
/// the program; several require `--offer <name>`; none is nothing to
/// run. `main` is an ordinary NAME — the compiler has no main
/// convention to fall back to.
pub(crate) fn designate(
    offer: Option<String>,
    prog: &rut_ir::program::Program,
) -> Result<String, RunError> {
    let offers: Vec<String> = prog.offers.iter().map(|(n, _)| n.to_string()).collect();
    match offer {
        Some(name) => {
            if !offers.contains(&name) {
                return Err(match offers.as_slice() {
                    [] => RunError::NoSuchOfferEmpty { name },
                    _ => RunError::NoSuchOffer {
                        name,
                        offers: offers.join(", "),
                    },
                });
            }
            Ok(name)
        }
        None => match offers.as_slice() {
            [one] => Ok(one.clone()),
            [] => Err(RunError::NoOffer),
            many => Err(RunError::ManyOffers {
                count: many.len(),
                names: many.join(", "),
            }),
        },
    }
}
