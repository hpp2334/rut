//! the invocation designation: which `offer function` the run calls.

use super::RunError;

/// The offer-function set of the root module. Exactly one offer runs the
/// program; several require `--offer <name>`; none is nothing to run.
pub(crate) fn designate(offer: Option<String>, offers: &[String]) -> Result<String, RunError> {
    match offer {
        Some(name) => {
            if !offers.contains(&name) {
                return Err(match offers {
                    [] => RunError::NoSuchOfferEmpty { name },
                    _ => RunError::NoSuchOffer {
                        name,
                        offers: offers.join(", "),
                    },
                });
            }
            Ok(name)
        }
        None => match offers {
            [one] => Ok(one.clone()),
            [] => Err(RunError::NoOffer),
            many => Err(RunError::ManyOffers {
                count: many.len(),
                names: many.join(", "),
            }),
        },
    }
}
