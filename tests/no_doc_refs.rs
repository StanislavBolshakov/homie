//! A comment of the code names no document, no record of a decision and no
//! section of a document: it says what the code does and why, on its own.
//!
//! Every comment line of the sources, of the tests, of the scripts, of the
//! manifests and of the workflow is read. A line of code is not, and a string
//! is not: the tests that hold the documents to the code open a document by
//! its path, and that path is theirs.

use std::path::Path;

#[path = "common/tree.rs"]
mod tree;

const ROOT: &str = env!("CARGO_MANIFEST_DIR");

/// The directories read.
const READ: [&str; 4] = ["src", "tests", "deploy", ".github"];
/// The files of the root that carry comments.
const ROOT_FILES: [&str; 4] = [
    "Cargo.toml",
    ".gitattributes",
    ".gitignore",
    ".dockerignore",
];

/// What a comment line holds when it points at a document.
const POINTERS: [&str; 9] = [
    "docs/",
    "ADR ",
    ".md)",
    ".md]",
    "the design",
    "the docs",
    "the manual",
    "the brief",
    "the sandbox",
];

#[test]
fn a_comment_names_no_document() {
    let mut files = Vec::new();
    for directory in READ {
        files.extend(tree::files_under(&Path::new(ROOT).join(directory)));
    }
    for name in ROOT_FILES {
        files.push(Path::new(ROOT).join(name));
    }
    let (mut read, mut found) = (0, Vec::new());
    for file in files {
        let Some(marker) = comment_marker(&file) else {
            continue;
        };
        let path = file
            .strip_prefix(ROOT)
            .unwrap_or(&file)
            .display()
            .to_string();
        let text = std::fs::read_to_string(&file).unwrap_or_else(|error| panic!("{path}: {error}"));
        for (number, line) in text.lines().enumerate() {
            let line = line.trim_start();
            if !line.starts_with(marker) {
                continue;
            }
            read += 1;
            let characters = line.chars().collect::<Vec<_>>();
            if let Some(what) = pointer(&characters) {
                found.push(format!("{path}:{}: {what} in: {line}", number + 1));
            }
        }
    }
    assert!(read > 3000, "the comments were not read: {read} lines");
    assert!(
        found.is_empty(),
        "a comment points at a document:\n{}",
        found.join("\n")
    );
}

/// What a comment line holds that points at a document.
fn pointer(line: &[char]) -> Option<String> {
    for pointer in POINTERS {
        if contains(line, pointer) {
            return Some(pointer.to_owned());
        }
    }
    let after_opening = line.windows(3).any(|window| {
        (window[0] == '[' || window[0] == '(')
            && window[1] == '0'
            && ('1'..='6').contains(&window[2])
    });
    if after_opening {
        return Some("a document by its number".to_owned());
    }
    let document_says = line.windows(4).any(|window| {
        window[0] == '0' && ('1'..='6').contains(&window[1]) && window[2] == ' ' && window[3] == 's'
    });
    if document_says {
        return Some("a document by its number, and what it says".to_owned());
    }
    let section = line.windows(8).enumerate().any(|(at, window)| {
        *window == ['s', 'e', 'c', 't', 'i', 'o', 'n', ' '] && line[at + 8].is_ascii_digit()
    });
    section.then(|| "a section by its number".to_owned())
}

/// Whether `text` holds `part`, by characters.
fn contains(text: &[char], part: &str) -> bool {
    let part = part.chars().collect::<Vec<_>>();
    text.windows(part.len())
        .any(|window| window == part.as_slice())
}

/// What a comment begins with in the file, when the kind of the file has
/// comments.
fn comment_marker(file: &Path) -> Option<&'static str> {
    match file.extension().and_then(|extension| extension.to_str()) {
        Some("rs") => Some("//"),
        Some("sh" | "yaml" | "yml" | "toml") => Some("#"),
        _ => match file.file_name().and_then(|name| name.to_str()) {
            Some("Dockerfile" | ".gitattributes" | ".gitignore" | ".dockerignore") => Some("#"),
            _ => None,
        },
    }
}
