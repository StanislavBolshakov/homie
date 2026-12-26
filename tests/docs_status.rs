//! What the documents say of the status, against what the code says of it:
//! the reasons of the conditions of the API document against
//! `src/api/conditions.rs` and the reasons of the check against
//! `src/readiness`, the events of the API document and of the operations
//! document against `src/controller/events.rs`, and the metrics of the
//! operations document against `src/observability/metrics.rs`. Both ways:
//! what the code has is said, and what is said is in the code.

use std::path::Path;

const ROOT: &str = env!("CARGO_MANIFEST_DIR");

fn read(relative: &str) -> String {
    let path = Path::new(ROOT).join(relative);
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

/// Every `"Word"` of a source file that reads like a name of the status:
/// alphabetic, and it begins with a capital letter.
fn quoted_names(source: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut rest = source;
    while let Some(at) = rest.find('"') {
        let Some(end) = rest[at + 1..].find('"') else {
            break;
        };
        let text = &rest[at + 1..at + 1 + end];
        if !text.is_empty()
            && text.chars().all(|c| c.is_ascii_alphabetic())
            && text.starts_with(|c: char| c.is_ascii_uppercase())
        {
            names.push(text.to_owned());
        }
        rest = &rest[at + 1 + end + 1..];
    }
    names.sort();
    names.dedup();
    names
}

/// Every `pub const X: &str = "…";` of a source file, as (constant, value).
fn constants(source: &str) -> Vec<(String, String)> {
    let mut constants = Vec::new();
    for line in source.lines() {
        let line = line.trim();
        let Some(rest) = line.strip_prefix("pub const ") else {
            continue;
        };
        let Some((name, value)) = rest.split_once(": &str = ") else {
            continue;
        };
        let value = value
            .trim()
            .trim_end_matches(';')
            .trim_matches('"')
            .to_owned();
        constants.push((name.trim().to_owned(), value));
    }
    constants
}

/// The words the text puts between backticks, those that read like names of
/// the status.
fn named_tokens(text: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut parts = text.split('`');
    parts.next();
    while let Some(token) = parts.next() {
        let token = token.split('\n').next().unwrap_or(token);
        // A reason or a kind of a condition is CamelCase; a name in every
        // capital, `A` or `AAAA`, is a record type.
        if !token.is_empty()
            && token.chars().all(|c| c.is_ascii_alphabetic())
            && token.starts_with(|c: char| c.is_ascii_uppercase())
            && token.contains(|c: char| c.is_ascii_lowercase())
        {
            tokens.push(token.to_owned());
        }
        parts.next();
    }
    tokens.sort();
    tokens.dedup();
    tokens
}

/// Every `"label" =>` of the macros of the metrics.
fn label_keys(source: &str) -> Vec<String> {
    let mut labels = Vec::new();
    let mut rest = source;
    while let Some(at) = rest.find("\" =>") {
        // The quoted word whose closing quote the arrow follows. The arrows
        // of the match arms of the source open a quoted word, they do not
        // follow one.
        let before = &rest[..at];
        if let Some(open) = before.rfind('"') {
            let label = &before[open + 1..];
            if !label.is_empty() && label.chars().all(|c| c.is_ascii_lowercase() || c == '_') {
                labels.push(label.to_owned());
            }
        }
        rest = &rest[at + 4..];
    }
    labels.sort();
    labels.dedup();
    labels
}

/// The words of the conditions module: the reasons, the kinds of the
/// conditions, and the words of the status itself.
fn words_of_the_status() -> Vec<String> {
    let mut words = quoted_names(&read("src/api/conditions.rs"));
    // The reasons of the check, named in the modules of the check, and the
    // kind of the contract, which the API document says by its name.
    for source in ["src/readiness/mod.rs", "src/readiness/verdict.rs"] {
        words.extend(quoted_names(&read(source)));
    }
    words.push("Exposure".to_owned());
    // The events are said in the API document next to the conditions, and
    // their reasons are words of the status as well.
    words.extend(words_of_the_events());
    words.sort();
    words.dedup();
    words
}

#[test]
fn every_reason_the_code_has_is_said_in_the_api_document_and_vice_versa() {
    let words = words_of_the_status();
    assert!(words.len() >= 20, "{} words of the status", words.len());

    let design = read("docs/design/02-api.md");
    for word in &words {
        assert!(
            named_tokens(&design).contains(word),
            "the API document says nothing of {word}"
        );
    }
    for token in named_tokens(&design) {
        assert!(
            words.contains(&token),
            "the API document names {token}, and the code has no such word of the status"
        );
    }
}

/// The reasons the events are written with: the constants of
/// `src/controller/events.rs`, the warnings through the reasons of the
/// conditions.
fn words_of_the_events() -> Vec<String> {
    let source = read("src/controller/events.rs");
    let mut words: Vec<String> = constants(&source)
        .into_iter()
        .map(|(_, value)| value)
        .collect();
    let reasons = constants(&read("src/api/conditions.rs"))
        .into_iter()
        .collect::<Vec<_>>();
    for line in source.lines() {
        let line = line.trim();
        let Some(reference) = line.strip_prefix("reason::") else {
            continue;
        };
        let name = reference.trim_end_matches(',').trim();
        if let Some((_, value)) = reasons.iter().find(|(constant, _)| constant == name) {
            words.push(value.clone());
        }
    }
    words.sort();
    words.dedup();
    words
}

#[test]
fn the_events_of_the_documents_are_the_ones_the_code_writes() {
    let words = words_of_the_events();
    assert_eq!(words.len(), 6, "three constants and three warnings");

    let design = read("docs/design/02-api.md");
    let section = &design[design.find("## 4. Events").expect("the events")..];
    let section = &section[..section.find("## 5.").expect("the columns")];
    for word in &words {
        assert!(
            section.contains(word),
            "the events of the API document do not say {word}"
        );
    }

    let operations = read("docs/operations.md");
    // The sentence of the events runs over several lines: the paragraph is
    // looked at.
    let paragraph = operations
        .split("\n\n")
        .find(|paragraph| paragraph.contains("Events mark a change of state"))
        .expect("the operations document says which events there are");
    for word in &words {
        assert!(
            paragraph.contains(word),
            "the operations document does not say {word} of the events"
        );
    }
}

#[test]
fn the_metrics_of_operations_are_the_ones_the_code_counts() {
    let source = read("src/observability/metrics.rs");
    let mut counted = Vec::new();
    let mut rest = source.as_str();
    while let Some(at) = rest.find("homie_") {
        let name: String = rest[at..]
            .chars()
            .take_while(|c| c.is_ascii_lowercase() || *c == '_' || c.is_ascii_digit())
            .collect();
        counted.push(name.trim_end_matches('"').to_owned());
        rest = &rest[at + 6..];
    }
    counted.retain(|name| name.starts_with("homie_"));
    counted.sort();
    counted.dedup();
    assert_eq!(
        counted.len(),
        7,
        "the metrics of the code: {}",
        counted.join(", ")
    );

    let operations = read("docs/operations.md");
    let table = &operations[operations
        .find("| Metric | Kind | Labels |")
        .expect("the metrics")..];
    let table = &table[..table.find("Labels come from fixed sets").expect("the note")];
    let mut said = Vec::new();
    for line in table
        .lines()
        .filter(|line| line.trim().starts_with("| `homie"))
    {
        let name: String = line
            .chars()
            .skip_while(|c| *c != '`')
            .skip(1)
            .take_while(|c| *c != '`')
            .collect();
        said.push(name);
    }
    said.sort();
    said.dedup();
    assert_eq!(said, counted, "the metrics of the operations document");
}

#[test]
fn the_labels_of_operations_are_the_ones_the_metrics_carry() {
    let source = read("src/observability/metrics.rs");
    let labels = label_keys(&source);
    assert_eq!(
        labels,
        ["kind", "operation", "provider", "reason", "result"],
        "the labels of the metrics"
    );

    let operations = read("docs/operations.md");
    let table = &operations[operations
        .find("| Metric | Kind | Labels |")
        .expect("the metrics")..];
    let table = &table[..table.find("Labels come from fixed sets").expect("the note")];
    for line in table
        .lines()
        .filter(|line| line.trim().starts_with("| `homie"))
    {
        // A label is the word in backticks that a colon follows: the values
        // after it are not labels.
        for piece in line.split("`:") {
            let Some(token) = piece.rsplit('`').next() else {
                continue;
            };
            let token = token.trim();
            let label =
                token.chars().all(|c| c.is_ascii_lowercase() || c == '_') && !token.is_empty();
            if !label {
                continue;
            }
            assert!(
                labels.contains(&token.to_owned()),
                "the operations document names {token}, and no metric carries a label of that name"
            );
        }
    }
}
