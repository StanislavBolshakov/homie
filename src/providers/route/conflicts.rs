//! The hostnames of a publication that a route of someone else answers. Pure.
//!
//! A foreign route is an `IngressRoute` without the label of HOMIE, in any
//! namespace. It conflicts when it binds an entry point of our publication
//! and names one of our hostnames in a `Host` matcher. A rule with a
//! regular expression or a wildcard claims names HOMIE cannot enumerate:
//! it is not evaluated.

use serde_json::Value;

use super::{plan, rules};
use crate::model::Hostname;

/// The hostnames of `mine` that a foreign route answers on `entry_point`.
pub fn claimed_by_foreign(mine: &[Hostname], entry_point: &str, routes: &[Value]) -> Vec<Hostname> {
    let claimed = routes
        .iter()
        .filter(|route| !plan::is_ours(route))
        .filter(|route| binds_entry_point(route, entry_point))
        .flat_map(|route| {
            rules::rules(route.pointer("/spec").unwrap_or(&Value::Null))
                .into_iter()
                .flat_map(rules::hostnames)
        })
        .filter(|hostname| !rules::is_wildcard(hostname))
        .collect::<Vec<_>>();
    mine.iter()
        .filter(|hostname| claimed.iter().any(|claimed| claimed == hostname.as_str()))
        .cloned()
        .collect()
}

/// Whether a route binds `entry_point`. A route without entry points binds
/// all of them.
fn binds_entry_point(route: &Value, entry_point: &str) -> bool {
    match rules::binds(route.pointer("/spec").unwrap_or(&Value::Null)) {
        rules::Binds::All => true,
        rules::Binds::Only(entry_points) => entry_points.contains(&entry_point),
    }
}
