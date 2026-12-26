//! The block of the code layout of the architecture document, against the
//! tree: every file of the code and every test binary is named in it, and
//! nothing is named that is not there. The unit tests next to the code are
//! not named: the block says of them once.

use std::path::{Path, PathBuf};

#[path = "common/tree.rs"]
mod tree;

const ROOT: &str = env!("CARGO_MANIFEST_DIR");

/// The block of the layout: the first block of code under the heading of
/// the code layout.
fn layout() -> String {
    let path = Path::new(ROOT).join("docs/design/01-architecture.md");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let heading = "\n## 8. Code layout\n";
    let from = text
        .find(heading)
        .expect("the heading of the code layout is there");
    let rest = &text[from + heading.len()..];
    let fence = "\n```\n";
    let start = rest.find(fence).expect("the section has a block") + fence.len();
    let end = start + rest[start..].find("\n```").expect("the block ends");
    rest[start..end].to_owned()
}

/// What a line of the layout names: its first word, when that is the name of
/// a file or of a directory. The lines a description continues on name
/// nothing.
fn named(line: &str) -> Option<&str> {
    let word = line.split_whitespace().next()?;
    (word.ends_with(".rs") || word.ends_with('/')).then_some(word)
}

/// Every file under `src` and `tests`.
fn every_file() -> Vec<PathBuf> {
    let mut files = tree::files_under(&Path::new(ROOT).join("src"));
    files.extend(tree::files_under(&Path::new(ROOT).join("tests")));
    files
}

/// Whether `path` is a file of the code or a test binary: the unit tests next
/// to the code and what the test binaries share are not named one by one.
fn is_named_one_by_one(path: &Path) -> bool {
    let name = path.to_string_lossy();
    if name.ends_with("_tests.rs") {
        return false;
    }
    let tests = Path::new(ROOT).join("tests");
    path.parent() == Some(&tests) || path.starts_with(Path::new(ROOT).join("src"))
}

/// Whether `name` is a file or a directory of the code or of the tests.
fn is_there(name: &str, files: &[PathBuf]) -> bool {
    let name = name.trim_end_matches('/');
    files.iter().any(|path| {
        path.file_name().is_some_and(|file| file == name)
            || path
                .ancestors()
                .skip(1)
                .any(|directory| directory.file_name().is_some_and(|part| part == name))
    })
}

#[test]
fn every_file_of_code_and_every_test_binary_is_named() {
    let layout = layout();
    let names = layout.lines().filter_map(named).collect::<Vec<_>>();
    let missing = every_file()
        .into_iter()
        .filter(|path| is_named_one_by_one(path))
        .filter(|path| {
            path.file_name()
                .is_some_and(|name| !names.contains(&name.to_string_lossy().as_ref()))
        })
        .map(|path| path.strip_prefix(ROOT).unwrap().display().to_string())
        .collect::<Vec<_>>();
    assert!(
        missing.is_empty(),
        "the code layout of the architecture document does not name {missing:?}"
    );
}

#[test]
fn nothing_is_named_that_is_not_there() {
    let (files, layout) = (every_file(), layout());
    let stale = layout
        .lines()
        .filter_map(named)
        .filter(|name| !is_there(name, &files))
        .collect::<Vec<_>>();
    assert!(
        stale.is_empty(),
        "the code layout of the architecture document names what is not there: {stale:?}"
    );
}
