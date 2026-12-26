use crate::model::{Hostname, HostnameError};

use HostnameError::{
    Empty, EmptyLabel, HyphenAtLabelEdge, InvalidCharacter, LabelTooLong, TooLong,
};

fn accepted(text: &str) {
    assert_eq!(
        Hostname::parse(text).as_ref().map(Hostname::as_str),
        Ok(text),
        "{text:?}"
    );
}

fn refused(text: &str, expected: HostnameError) {
    assert_eq!(Hostname::parse(text), Err(expected), "{text:?}");
}

#[test]
fn accepts_plain_names() {
    for name in [
        "a",
        "git",
        "git.home.example.com",
        "a-b.c9",
        "x-y.z-z",
        "1.2.3.4.example",
    ] {
        accepted(name);
    }
}

#[test]
fn keeps_what_was_given() {
    let hostname = Hostname::parse("git.home.example.com").unwrap();
    assert_eq!(hostname.as_str(), "git.home.example.com");
    assert_eq!(hostname.to_string(), "git.home.example.com");
    assert_eq!(hostname.as_ref(), "git.home.example.com");
}

#[test]
fn accepts_the_longest_name() {
    let name = format!(
        "{}.{}.{}.{}",
        "a".repeat(63),
        "b".repeat(63),
        "c".repeat(63),
        "d".repeat(61)
    );
    assert_eq!(name.len(), Hostname::MAX_LEN);
    accepted(&name);
    refused(&format!("{name}d"), TooLong);
}

#[test]
fn refuses_empty() {
    refused("", Empty);
}

#[test]
fn refuses_anything_but_lowercase_ascii() {
    refused("Git.example.com", InvalidCharacter('G'));
    refused("münchen.example.com", InvalidCharacter('ü'));
    refused("git_example.com", InvalidCharacter('_'));
    refused("*.example.com", InvalidCharacter('*'));
    refused("git example.com", InvalidCharacter(' '));
    refused("git/example.com", InvalidCharacter('/'));
}

#[test]
fn refuses_a_dotted_rule_in_a_hostname() {
    // A backtick would end the `Host` rule the renderer writes.
    refused("git`).example.com", InvalidCharacter('`'));
}

#[test]
fn refuses_an_empty_label() {
    refused(".git.example.com", EmptyLabel);
    refused("git..example.com", EmptyLabel);
    refused("git.example.com.", EmptyLabel);
}

#[test]
fn refuses_a_hyphen_at_the_edge_of_a_label() {
    refused("-git.example.com", HyphenAtLabelEdge("-git".to_owned()));
    refused("git-.example.com", HyphenAtLabelEdge("git-".to_owned()));
    refused("git.-example.com", HyphenAtLabelEdge("-example".to_owned()));
    refused("git.example-.com", HyphenAtLabelEdge("example-".to_owned()));
}

#[test]
fn refuses_a_long_label() {
    refused(
        &format!("{}.example.com", "a".repeat(64)),
        LabelTooLong("a".repeat(64)),
    );
}
