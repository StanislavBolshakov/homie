//! The hostnames and the entry points a route rule claims. Pure.
//!
//! HOMIE writes ``Host(`a`) || Host(`b`)`` and nothing else. A foreign rule
//! can say anything, so its `Host` tokens are read by scanning the text: no
//! regular expression, and no evaluation of the rule. A rule is an
//! expression of Go, so the matcher name comes in any case and whitespace is
//! allowed between its tokens; Traefik 3 registers `Host` under every case
//! of its name. A value is a string literal of Go, in backticks or in
//! double quotes.

use serde_json::Value;

/// The name of the matcher that claims a hostname, in lower case.
const HOST_MATCHER: &str = "host";

/// Every hostname of the `Host` matchers of a rule, in lower case, in order,
/// each once. A matcher names one or more hosts, ``Host(`a`, `b`)``. A
/// wildcard, `*.example.com`, is left as it is written. One trailing dot is
/// dropped: the matcher answers for `a.example.com` with the rule
/// ``Host(`a.example.com.`)`` too.
pub fn hostnames(rule: &str) -> Vec<String> {
    let lowered = rule.to_ascii_lowercase();
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(at) = lowered[from..].find(HOST_MATCHER) {
        let at = from + at;
        let name = at + HOST_MATCHER.len();
        let Some(after) = opens(&lowered, name) else {
            // Not a host matcher: `HostRegexp(`, a text in a value. The
            // search goes on after the name.
            from = name;
            continue;
        };
        // The matcher ends at `)`: a hostname has no parenthesis. What the
        // backticks enclose are the names.
        let end = lowered[after..]
            .find(')')
            .map_or(lowered.len(), |at| after + at);
        collect(&rule[after..end], &mut found);
        from = end;
    }
    found
}

/// From `at`, the spaces, the parenthesis, the spaces and the quote that
/// open a matcher: a value is a string literal of Go, in backticks or in
/// double quotes. Says where its first value begins.
fn opens(rule: &str, at: usize) -> Option<usize> {
    let rest = &rule[at..];
    let mut cursor = spaces(rest);
    if !rest[cursor..].starts_with('(') {
        return None;
    }
    cursor += 1 + spaces(&rest[cursor + 1..]);
    if !rest[cursor..].starts_with(['`', '"']) {
        return None;
    }
    Some(at + cursor + 1)
}

/// The bytes of whitespace at the beginning of `text`.
fn spaces(text: &str) -> usize {
    text.len()
        - text
            .trim_start_matches(|c: char| c.is_ascii_whitespace())
            .len()
}

/// The names the quotes of `text` enclose, in lower case, each once. The
/// scan begins inside the first value; a quote of either kind ends it, and
/// the next one opens the value that follows. A hostname carries no quote,
/// so the kind of the quotes is not told apart.
fn collect(text: &str, found: &mut Vec<String>) {
    let mut inside = true;
    for piece in text.split(['`', '"']) {
        if inside {
            for name in piece.split(',') {
                let name = name.trim();
                let name = name.strip_suffix('.').unwrap_or(name);
                let name = name.to_ascii_lowercase();
                if !name.is_empty() && !found.contains(&name) {
                    found.push(name);
                }
            }
        }
        inside = !inside;
    }
}

/// Whether a hostname is a wildcard. It claims names HOMIE cannot enumerate:
/// the catch-all `*`, and any `*.` or `**.` prefix.
pub fn is_wildcard(hostname: &str) -> bool {
    hostname == "*" || hostname.starts_with("*.") || hostname.starts_with("**.")
}

/// The entry points a route binds to.
#[derive(Debug, PartialEq, Eq)]
pub enum Binds<'a> {
    /// Every entry point: the list is absent or empty, which is what an
    /// `IngressRoute` without entry points means.
    All,
    /// These entry points, and no others.
    Only(Vec<&'a str>),
}

/// Reads `spec.entryPoints` of a route.
pub fn binds(spec: &Value) -> Binds<'_> {
    match spec.get("entryPoints").and_then(Value::as_array) {
        None => Binds::All,
        Some(entry_points) if entry_points.is_empty() => Binds::All,
        Some(entry_points) => Binds::Only(entry_points.iter().filter_map(Value::as_str).collect()),
    }
}

/// The `match` of every rule of a route.
pub fn rules(spec: &Value) -> Vec<&str> {
    spec.get("routes")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|route| route.get("match").and_then(Value::as_str))
        .collect()
}
