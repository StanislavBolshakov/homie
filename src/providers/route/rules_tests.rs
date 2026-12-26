//! The hostnames a rule of Traefik claims, and the entry points a route
//! binds, read as the text of the rule spells them.

use serde_json::Value;

use crate::providers::route::rules::{Binds, binds, hostnames, is_wildcard, rules};

#[test]
fn every_hostname_of_the_host_matchers_in_order_and_once() {
    assert_eq!(
        hostnames("Host(`a.example.com`) || Host(`b.example.com`)"),
        ["a.example.com", "b.example.com"]
    );
    assert_eq!(
        hostnames("Host(`a.example.com`) && PathPrefix(`/x`)"),
        ["a.example.com"]
    );
    assert_eq!(
        hostnames("Host(`a.example.com`, `a.example.com`)"),
        ["a.example.com"]
    );
    // One matcher, several hosts.
    assert_eq!(
        hostnames("Host(`a.example.com`, `b.example.com`) && PathPrefix(`/x`)"),
        ["a.example.com", "b.example.com"]
    );
}

#[test]
fn hostnames_are_lower_case_names() {
    assert_eq!(hostnames("Host(`A.Example.COM`)"), ["a.example.com"]);
    assert_eq!(
        hostnames("Host(` a.example.com `,`b.example.com`)"),
        ["a.example.com", "b.example.com"]
    );
}

#[test]
fn a_wildcard_is_left_as_written() {
    assert_eq!(hostnames("Host(`*.example.com`)"), ["*.example.com"]);
    assert!(is_wildcard("*.example.com"));
    assert!(is_wildcard("**.example.com"));
    assert!(is_wildcard("*"));
    assert!(!is_wildcard("a.example.com"));
    assert!(!is_wildcard("a.*.com"));
}

#[test]
fn the_matcher_name_in_any_case_and_with_spaces_is_read() {
    // Traefik 3 registers the host matcher under every case of its name, and
    // a rule is an expression of Go: whitespace is allowed before the
    // parenthesis and before the value.
    assert_eq!(hostnames("host(`git.example.com`)"), ["git.example.com"]);
    assert_eq!(
        hostnames("HOST (`git.example.com`) || host (`ci.example.com`)"),
        ["git.example.com", "ci.example.com"]
    );
    assert_eq!(
        hostnames("hOsT\t(\t`git.example.com`\t)"),
        ["git.example.com"]
    );
    // A matcher of another name still claims nothing, whatever its case.
    assert!(hostnames("HostRegexp(`git.example.com`)").is_empty());
    assert!(hostnames("hostSNI(`git.example.com`)").is_empty());
}

#[test]
fn a_value_in_double_quotes_is_read() {
    // The rule is an expression of Go, and escaped double quotes are the
    // other way to write a value: both are string literals of Go, and the
    // conflict is the same conflict.
    assert_eq!(hostnames("Host(\"git.example.com\")"), ["git.example.com"]);
    assert_eq!(
        hostnames("Host(\"git.example.com\") || host (`b.example.com`)"),
        ["git.example.com", "b.example.com"]
    );
    assert_eq!(
        hostnames("Host(\"a.example.com\", \"b.example.com\")"),
        ["a.example.com", "b.example.com"]
    );
    // The two spellings may be mixed in one matcher.
    assert_eq!(
        hostnames("Host(\"a.example.com\", `b.example.com`)"),
        ["a.example.com", "b.example.com"]
    );
}

#[test]
fn one_trailing_dot_of_a_claimed_name_is_dropped() {
    // The matcher retries the comparison without the last dot of either
    // side: Host(`git.example.com.`) answers for git.example.com.
    assert_eq!(hostnames("Host(`git.example.com.`)"), ["git.example.com"]);
    // A second dot is not dropped: the matcher retries once, not twice.
    assert_eq!(hostnames("Host(`git.example.com..`)"), ["git.example.com."]);
}

#[test]
fn a_catch_all_claims_no_name_that_can_be_enumerated() {
    // Host(`*`) answers for every host. It is a wildcard like
    // `**.example.com`, and no name of ours can equal it.
    assert_eq!(hostnames("Host(`*`)"), ["*"]);
    assert!(hostnames("Host(`*`)").iter().all(|name| is_wildcard(name)));
    assert!(
        hostnames("Host(`**.example.com`)")
            .iter()
            .all(|name| is_wildcard(name))
    );
}

#[test]
fn a_matcher_of_traefik_2_or_a_value_with_a_port_names_a_host_of_its_own() {
    // Traefik 3 registers no `HostHeader`: a router with it is refused and
    // answers for nothing. `HostSNI` is a matcher of the TCP side, which is
    // another resource that is not watched at all.
    assert!(hostnames("HostHeader(`git.example.com`)").is_empty());
    assert!(hostnames("HostSNI(`git.example.com`)").is_empty());
    // The host of the request loses its port before the comparison, so a
    // value with a port answers for nothing. The name stays as it is
    // written, and no name of ours carries a port.
    assert_eq!(
        hostnames("Host(`git.example.com:443`)"),
        ["git.example.com:443"]
    );
    // An empty matcher, or one without a value at all, claims nothing.
    assert!(hostnames("").is_empty());
    assert!(hostnames("Host()").is_empty());
    assert!(hostnames("Host (  )").is_empty());
}

#[test]
fn what_is_no_host_matcher_claims_nothing() {
    assert!(hostnames("PathPrefix(`/x`)").is_empty());
    assert!(hostnames("HostRegexp(`example.com`)").is_empty());
    assert!(hostnames("").is_empty());
    // A value that names `Host(` is a value, not a matcher.
    assert!(hostnames("Header(`Host`, `a.example.com`)").is_empty());
    assert!(hostnames("Header(`X`, `Host(`)").is_empty());
    // Parentheses and operators do not hide a matcher.
    assert_eq!(
        hostnames("(Host(`a.example.com`) && PathPrefix(`/x`)) || Host(`b.example.com`)"),
        ["a.example.com", "b.example.com"]
    );
    // An unterminated matcher still names what it names.
    assert_eq!(
        hostnames("Host(`a.example.com`) || Host(`b.example.com`"),
        ["a.example.com", "b.example.com"]
    );
}

#[test]
fn the_match_of_every_rule() {
    let spec = serde_json::json!({ "routes": [{ "match": "Host(`a`)" }, { "kind": "Rule" }, { "match": 7 }] });
    assert_eq!(rules(&spec), ["Host(`a`)"]);
    assert!(rules(&serde_json::json!({})).is_empty());
    assert!(rules(&Value::Null).is_empty());
}

#[test]
fn a_route_without_entry_points_binds_them_all() {
    assert_eq!(binds(&serde_json::json!({})), Binds::All);
    assert_eq!(binds(&serde_json::json!({ "entryPoints": [] })), Binds::All);
    assert_eq!(
        binds(&serde_json::json!({ "entryPoints": ["private", 7] })),
        Binds::Only(vec!["private"])
    );
}
