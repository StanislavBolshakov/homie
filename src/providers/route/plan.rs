//! What has to be done with the route of one publication. Pure.
//!
//! The live object is compared with the rendered one on what HOMIE writes,
//! and on nothing else. What another manager adds to a route of HOMIE stays,
//! and it makes no work.

use serde_json::Value;

use crate::renderer::{ANNOTATION_OWNER, LABEL_MANAGED_BY, LABEL_SCOPE, MANAGED_BY};

/// What the reconciliation of one route comes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// No object of that name: apply.
    Create,
    /// An object of HOMIE, and what HOMIE writes differs: apply.
    Update,
    /// An object of HOMIE with everything HOMIE writes. Nothing is sent.
    InSync,
    /// An object of that name that is not ours. It is not touched.
    Foreign,
}

/// Decides, from the rendered object and the live one.
pub fn plan(desired: &Value, observed: Option<&Value>) -> Change {
    let Some(observed) = observed else {
        return Change::Create;
    };
    if !is_ours(observed) {
        return Change::Foreign;
    }
    if mismatch(desired, observed).is_some() {
        Change::Update
    } else {
        Change::InSync
    }
}

/// Whether an object is one of HOMIE's: it carries the label.
pub fn is_ours(object: &Value) -> bool {
    object
        .pointer("/metadata/labels")
        .and_then(|labels| labels.get(LABEL_MANAGED_BY))
        .and_then(Value::as_str)
        == Some(MANAGED_BY)
}

/// The first thing HOMIE writes whose value differs in the live object.
pub fn mismatch(desired: &Value, observed: &Value) -> Option<&'static str> {
    const SPEC: [&str; 3] = ["/spec/entryPoints", "/spec/routes", "/spec/tls"];
    for path in SPEC {
        if without_nulls(desired.pointer(path)) != without_nulls(observed.pointer(path)) {
            return Some(path);
        }
    }
    for label in [LABEL_MANAGED_BY, LABEL_SCOPE] {
        if entry(desired, "/metadata/labels", label) != entry(observed, "/metadata/labels", label) {
            return Some("the labels");
        }
    }
    if entry(desired, "/metadata/annotations", ANNOTATION_OWNER)
        != entry(observed, "/metadata/annotations", ANNOTATION_OWNER)
    {
        return Some("the owner annotation");
    }
    if owner(desired) != owner(observed) {
        return Some("the owner reference");
    }
    None
}

/// The `Exposure` owner reference of an object: its name and its uid.
fn owner(object: &Value) -> Option<(Option<&str>, Option<&str>)> {
    object
        .pointer("/metadata/ownerReferences")
        .and_then(Value::as_array)
        .and_then(|references| {
            references
                .iter()
                .find(|reference| reference["kind"] == "Exposure")
        })
        .map(|reference| (reference["name"].as_str(), reference["uid"].as_str()))
}

/// A value of an object, with its key: absent and `null` are the same thing
/// to the API server, and must be the same here.
fn entry<'a>(object: &'a Value, collection: &str, key: &str) -> Option<&'a Value> {
    object
        .pointer(collection)
        .and_then(|map| map.get(key))
        .filter(|value| !value.is_null())
}

/// The value without what the API server drops: absent and `null` are the
/// same thing, at every depth.
fn without_nulls(value: Option<&Value>) -> Value {
    match value {
        None | Some(Value::Null) => Value::Null,
        Some(Value::Object(map)) => Value::Object(
            map.iter()
                .filter(|(_, value)| !value.is_null())
                .map(|(key, value)| (key.clone(), without_nulls(Some(value))))
                .collect(),
        ),
        Some(Value::Array(items)) => {
            Value::Array(items.iter().map(|item| without_nulls(Some(item))).collect())
        }
        Some(other) => other.clone(),
    }
}
