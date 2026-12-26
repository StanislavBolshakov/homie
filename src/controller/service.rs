//! Step 3: the Service of the spec exists, and so does the port. An Exposure
//! that names an address has no Service to look for: the step is not its.

use crate::api::PartState;
use crate::api::conditions::reason;
use crate::controller::context::{Context, service_ref};
use crate::model::Service;

/// Why the Service could not be had: the state the parts show, and whether
/// the next pass may mend it.
#[derive(Debug)]
pub struct Refused {
    /// What the route and the record parts say.
    pub state: PartState,
    /// The read failed in a way the next pass may mend: the pass is a retry,
    /// and not a state to keep for a drift interval.
    pub retry: bool,
}

/// Checks the Service, of the namespace of the Exposure. `Err` carries the
/// state both the route and the DNS parts show: nothing is published for a
/// Service that is not there.
pub async fn check(ctx: &Context, wanted: &Service, namespace: &str) -> Result<(), Refused> {
    let name = wanted.name.as_str();
    let service = match ctx.services.get(&service_ref(namespace, name)) {
        Some(service) => service.as_ref().clone(),
        // Not in the cache: the cache may lag behind, or still be filling.
        None => match ctx.service_api(namespace).get_opt(name).await {
            Ok(Some(service)) => service,
            Ok(None) => return Err(refused(missing(namespace, name), false)),
            Err(error) => {
                return Err(refused(
                    PartState::failed(
                        reason::FAILED,
                        format!("the Service {namespace}/{name} could not be read: {error}"),
                    ),
                    true,
                ));
            }
        },
    };
    let port = wanted.port;
    let found = service
        .spec
        .as_ref()
        .and_then(|spec| spec.ports.as_ref())
        .is_some_and(|ports| ports.iter().any(|entry| entry.port == port));
    if found {
        Ok(())
    } else {
        Err(refused(
            PartState::failed(
                reason::PORT_NOT_FOUND,
                format!("the Service {namespace}/{name} has no port {port}"),
            ),
            false,
        ))
    }
}

fn refused(state: PartState, retry: bool) -> Refused {
    Refused { state, retry }
}

fn missing(namespace: &str, name: &str) -> PartState {
    PartState::failed(
        reason::SERVICE_NOT_FOUND,
        format!("the Service {namespace}/{name} does not exist"),
    )
}
