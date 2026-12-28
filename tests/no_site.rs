//! No address or domain of a site is written down in what is published:
//! only the ranges of documentation (RFC 5737), loopback, and names under
//! `example.com` or of the platform itself.
//!
//! Every text file of what is published is read for addresses: the
//! documents, what goes to a cluster and what is built into it (the
//! Dockerfile, the examples), the scripts, the workflows, the sources and
//! their tests, and README.md, Cargo.toml, Cargo.lock on top. Names are
//! read in the data files, YAML, JSON and Markdown, of what goes to a
//! cluster and of its examples: in code a dotted identifier (`self.reply`)
//! cannot be told from a name, and in a script an address is what leaks. An
//! address that is not of the ranges has no place in a test either.

use std::path::Path;

#[path = "common/tree.rs"]
mod tree;

const ROOT: &str = env!("CARGO_MANIFEST_DIR");
/// Where a name reaches a cluster, or is copied into what does.
const NAMED: [&str; 1] = ["deploy"];
/// The files a name is read in.
const DATA: [&str; 4] = ["yaml", "yml", "json", "md"];

#[test]
fn no_address_of_a_site_is_written_down() {
    let mut files = Vec::new();
    for directory in ["docs", "deploy", ".github", "src", "tests"] {
        files.extend(tree::files_under(&Path::new(ROOT).join(directory)));
    }
    for file in ["README.md", "Cargo.toml", "Cargo.lock"] {
        files.push(Path::new(ROOT).join(file));
    }
    let mut checked = 0;
    // Everything that looks like a site, to be said in one message.
    let mut found = Vec::new();
    for file in files {
        if matches!(
            file.extension().and_then(|extension| extension.to_str()),
            Some("png") | Some("jpg")
        ) {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&file) else {
            continue;
        };
        let path = file.display().to_string().replace(ROOT, "");
        for address in addresses(&text) {
            if !is_nobodys(address) {
                found.push(format!("{path} names {address:?}"));
            }
        }
        let data = matches!(
            file.extension().and_then(|extension| extension.to_str()),
            Some(extension) if DATA.contains(&extension)
        );
        let named = NAMED.iter().any(|directory| {
            path.replace('\\', "/")
                .starts_with(&format!("/{directory}"))
        });
        if data && named {
            for name in names(&text) {
                if !is_no_site(name) {
                    found.push(format!("{path} names `{name}`"));
                }
            }
        }
        checked += 1;
    }
    assert!(checked >= 30, "{checked} files were read");
    assert!(found.is_empty(), "{found:#?}");
}

/// An address that is of nobody: the ranges of documentation, RFC 5737,
/// loopback, or the unspecified address a server binds.
fn is_nobodys(address: [u8; 4]) -> bool {
    matches!(
        address,
        [192, 0, 2, ..] | [198, 51, 100, ..] | [203, 0, 113, ..] | [127, ..] | [0, 0, 0, 0]
    )
}

/// Every run of digits and dots with four parts is read as an address.
fn addresses(text: &str) -> Vec<[u8; 4]> {
    let mut found = Vec::new();
    let mut run = String::new();
    for character in format!("{text}\n").chars() {
        if character.is_ascii_digit() || character == '.' {
            run.push(character);
            continue;
        }
        let parts = run
            .split('.')
            .map(str::parse::<u8>)
            .collect::<Result<Vec<_>, _>>();
        if let Ok(parts) = parts
            && let [a, b, c, d] = parts[..]
        {
            found.push([a, b, c, d]);
        }
        run.clear();
    }
    found
}

/// Every run that reads like a name: letters, digits, dots and dashes, with
/// a dot in it. A run that begins with a dot is a path inside an object
/// (`.status.internal`), not a name.
fn names(text: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut start = None;
    for (position, character) in text.char_indices() {
        let in_name = character.is_ascii_alphanumeric() || character == '.' || character == '-';
        if in_name && start.is_none() {
            start = Some(position);
        }
        if !in_name && let Some(from) = start.take() {
            let name = &text[from..position];
            let dotted = name.contains('.') && name.contains(|c: char| c.is_ascii_alphabetic());
            if dotted && name.starts_with(|c: char| c.is_ascii_alphanumeric()) {
                found.push(name);
            }
        }
    }
    found
}

/// A name is of no site when it is under `example.com`, or one of the names
/// the platform itself has; a file; a version; or something read aloud that
/// is dotted all the same: a field of an object (`spec.ports`), a CEL
/// expression (`self.spec.internal`), a variable of one and a field of the
/// object after it (`a.port`), a key of the configuration
/// (`coredns.tsig.secretFile`).
fn is_no_site(name: &str) -> bool {
    const PLATFORM: [&str; 7] = [
        "kubernetes.io",
        "k8s.io",
        "traefik.io",
        "fluxcd.io",
        "cluster.local",
        "homie.twistedminds.ru",
        "example.com",
    ];
    const FILES: [&str; 12] = [
        "yaml", "yml", "json", "crt", "key", "pem", "lock", "md", "git", "py", "sh", "db",
    ];
    const READ_ALOUD: [&str; 12] = [
        "spec",
        "status",
        "metadata",
        "self",
        "clusterId",
        "internalVip",
        "routes",
        "readiness",
        "log",
        "dns",
        "coredns",
        "mikrotik",
    ];
    let first = name.split('.').next().unwrap_or_default();
    if READ_ALOUD.contains(&first) {
        return true;
    }
    // A variable of a rule of CEL is a letter, and a letter alone is the
    // label of no name of a site.
    if first.len() == 1 && first.chars().all(|c| c.is_ascii_lowercase()) {
        return true;
    }
    // `0.1.0`, `v1.37.4-k3s1`, `3.12-alpine`, and `vX.Y.Z`, the tag of a
    // release before it has a number.
    if first
        .strip_prefix('v')
        .unwrap_or(first)
        .starts_with(|c: char| c.is_ascii_digit() || c == 'X')
    {
        return true;
    }
    let last = name.rsplit('.').next().unwrap_or_default();
    last.chars().all(|c: char| c.is_ascii_digit())
        || FILES.contains(&last)
        || PLATFORM
            .iter()
            .any(|suffix| name == *suffix || name.ends_with(&format!(".{suffix}")))
}

#[test]
fn the_scanner_knows_what_a_site_looks_like() {
    assert!(is_nobodys([192, 0, 2, 10]));
    assert!(is_nobodys([127, 0, 0, 1]));
    // The service address of a cluster of Kubernetes, and an address of the
    // benchmarking range of RFC 2544: no range of documentation.
    assert!(!is_nobodys([10, 96, 0, 10]));
    assert!(!is_nobodys([198, 18, 0, 10]));
    assert_eq!(
        addresses("a 192.0.2.10 b 198.51.100.53:53 c 0.1.0 d 203.0.113.4"),
        [[192, 0, 2, 10], [198, 51, 100, 53], [203, 0, 113, 4]]
    );
    assert_eq!(
        names("resolver: 192.0.2.53 ca.crt git.example.com\n"),
        ["ca.crt", "git.example.com"]
    );
    assert!(names("jsonPath: .status.internal").is_empty());
    assert!(is_no_site("git.home.example.com"));
    assert!(is_no_site(
        "app.kubernetes.io/name".split('/').next().unwrap()
    ));
    assert!(is_no_site("homie.twistedminds.ru"));
    assert!(is_no_site("config.yaml"));
    assert!(is_no_site("kustomize.toolkit.fluxcd.io"));
    assert!(is_no_site("docs/design/05-security.md"));
    assert!(is_no_site("router.dns.svc.cluster.local"));
    assert!(is_no_site("tests/scripts/check.sh"));
    assert!(is_no_site("v1.37.4-k3s1"));
    assert!(is_no_site("3.12-alpine"));
    assert!(is_no_site("self.spec.internal.enabled"));
    assert!(is_no_site("a.port"));
    assert!(is_no_site("coredns.tsig.secretFile"));
    assert!(is_no_site("home.example.com.db"));
    assert!(!is_no_site("git.lab.someone.test"));
    assert!(!is_no_site("forgejo.example.org"));
    assert!(!is_no_site("host-01.lan"));
}
