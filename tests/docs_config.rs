//! What the installation document says of the configuration, against what
//! the controller reads (`src/config`): every key of the tables, its
//! default, and what is required. How many tests need the CoreDNS container
//! is read in the architecture document, the row of `Degraded` in the
//! operations document.

use std::path::Path;

use homie::config::Config;

#[path = "common/tree.rs"]
mod tree;

const ROOT: &str = env!("CARGO_MANIFEST_DIR");

fn read(relative: &str) -> String {
    let path = Path::new(ROOT).join(relative);
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

/// The rows of the first table under `heading`: one row per `|` line, split
/// into trimmed cells without their backticks. The prose between the heading
/// and the table is skipped, the header separator is left out.
fn table(text: &str, heading: &str) -> Vec<Vec<String>> {
    let mut lines = text.lines().skip_while(|line| line.trim() != heading);
    let heading = lines
        .next()
        .unwrap_or_else(|| panic!("{heading}: no such heading"));
    assert!(heading.trim().starts_with('#'), "{heading}: not a heading");
    let mut rows = Vec::new();
    let mut in_table = false;
    for line in lines.map(str::trim) {
        if line.starts_with('|') {
            in_table = true;
            if line.contains("---") {
                continue;
            }
            let cells: Vec<String> = line
                .trim_matches('|')
                .split('|')
                .map(|cell| cell.trim().replace('`', ""))
                .collect();
            rows.push(cells);
        } else if in_table {
            break;
        }
    }
    assert!(!rows.is_empty(), "{heading}: no table under it");
    rows
}

/// The rows of a table of a document, keyed by the first cell.
fn keyed(text: &str, heading: &str) -> Vec<(String, Vec<String>)> {
    table(text, heading)
        .into_iter()
        .map(|cells| (cells[0].to_owned(), cells))
        .collect()
}

fn cell(rows: &[(String, Vec<String>)], key: &str, column: usize) -> String {
    rows.iter()
        .find(|(name, _)| name == key)
        .unwrap_or_else(|| panic!("{key}: no such row"))
        .1
        .get(column)
        .unwrap_or_else(|| panic!("{key}: no cell {column}"))
        .clone()
}

fn installation() -> String {
    read("docs/installation.md")
}

/// The whole numbers of a cell, in the order they are written.
fn numbers(cell: &str) -> Vec<u64> {
    let mut numbers = Vec::new();
    let mut run = String::new();
    for character in format!("{cell} ").chars() {
        if character.is_ascii_digit() {
            run.push(character);
        } else if !run.is_empty() {
            numbers.push(run.parse().expect("a whole number"));
            run.clear();
        }
    }
    numbers
}

#[test]
fn the_readiness_table_says_what_the_code_defaults() {
    let rows = keyed(&installation(), "### `readiness`");
    let default_of = |key: &str| cell(&rows, key, 1);
    // The code: the resolver alone is a section the controller runs with.
    // The default of every other key is what the table says it is.
    let section: homie::config::ReadinessConfig =
        serde_saphyr::from_str("resolver: 192.0.2.53:53").expect("the resolver alone is read");
    assert_eq!(
        default_of("resolver"),
        "required",
        "the resolver is refused without a value"
    );
    assert_eq!(default_of("port"), "443");
    assert_eq!(section.port, 443);
    assert_eq!(
        numbers(&default_of("timeouts")),
        [
            section.timeouts.dns,
            section.timeouts.tcp,
            section.timeouts.tls,
            section.timeouts.http,
            section.timeouts.endpoints
        ],
        "the timeouts of the table, dns, tcp, tls, http, endpoints"
    );
    assert_eq!(
        numbers(&default_of("timeouts")),
        [5, 5, 10, 10, 5],
        "the timeouts of the code"
    );
    assert_eq!(
        numbers(&default_of("schedule")),
        [
            section.schedule.interval,
            section.schedule.min_interval,
            section.schedule.backoff,
            section.schedule.max_backoff
        ],
        "the schedule of the table, interval, minInterval, backoff, maxBackoff"
    );
    assert_eq!(
        numbers(&default_of("schedule")),
        [300, 30, 5, 120],
        "the schedule of the code"
    );
    assert_eq!(default_of("caFiles"), "[]");
    assert!(section.ca_files.is_empty());
    assert_eq!(default_of("insecureTLS"), "false");
    assert!(!section.insecure_tls);
}

#[test]
fn the_required_keys_of_the_readiness_table_are_refused_without_a_value() {
    // What the table says is required, the code refuses to read without:
    // the resolver is the one.
    let rows = keyed(&installation(), "### `readiness`");
    assert_eq!(cell(&rows, "resolver", 1), "required");
    let error = serde_saphyr::from_str::<homie::config::ReadinessConfig>("port: 443").unwrap_err();
    assert!(
        error.to_string().to_lowercase().contains("resolver"),
        "the error names what is missing: {error}"
    );
}

/// A configuration of the required keys alone: the controller runs with it.
fn minimal() -> String {
    [
        "clusterId: home-1",
        "internalVip: 192.0.2.10",
        "routes:",
        "  entryPoints: { internal: private, external: public }",
    ]
    .join("\n")
}

#[test]
fn the_defaults_of_the_general_tables_are_the_ones_of_the_code() {
    let installation = installation();
    let general = keyed(&installation, "### General");
    let config: Config =
        serde_saphyr::from_str(&minimal()).expect("the required keys alone are read");
    config.validate().expect("and it is valid");
    assert_eq!(cell(&general, "clusterId", 1), "required");
    assert_eq!(cell(&general, "internalVip", 1), "required");
    assert_eq!(cell(&general, "driftIntervalSeconds", 1), "600");
    assert_eq!(config.drift_interval_seconds, 600);
    assert_eq!(cell(&general, "concurrency", 1), "4");
    assert_eq!(config.concurrency, 4);

    let routes = keyed(&installation, "### `routes`");
    assert_eq!(cell(&routes, "renderer", 1), "traefik");
    assert!(matches!(
        config.routes.renderer,
        homie::config::Renderer::Traefik
    ));
    assert_eq!(
        cell(&routes, "entryPoints.internal, entryPoints.external", 1),
        "required"
    );
    assert_eq!(
        cell(&routes, "tls.internal, tls.external", 1),
        "absent: plain HTTP"
    );
    assert!(config.routes.tls.internal.is_none());
    assert!(config.routes.tls.external.is_none());

    let dns = keyed(&installation, "### `dns`");
    assert_eq!(cell(&dns, "ttlSeconds", 1), "300");
    assert_eq!(config.dns.ttl_seconds, 300);

    let log = keyed(&installation, "### `log`");
    assert_eq!(cell(&log, "level", 1), "info");
    assert!(matches!(config.log.level, homie::config::Level::Info));
    assert_eq!(cell(&log, "format", 1), "text");
    assert!(matches!(config.log.format, homie::config::Format::Text));
}

#[test]
fn the_defaults_of_the_providers_are_the_ones_of_the_code() {
    let installation = installation();
    let config: Config =
        serde_saphyr::from_str(&minimal()).expect("the required keys alone are read");

    // Absent sections: the providers are off, and their timeouts are the
    // defaults the tables give.
    assert!(config.coredns.is_none());
    assert!(config.mikrotik.is_none());
    assert_eq!(config.coredns_timeout().as_secs(), 10);
    assert_eq!(config.mikrotik_timeout().as_secs(), 15);
    let coredns = keyed(&installation, "### `coredns`");
    assert_eq!(cell(&coredns, "server", 1), "required");
    assert_eq!(cell(&coredns, "zones", 1), "required");
    assert_eq!(cell(&coredns, "tsig.keyName", 1), "required");
    assert_eq!(cell(&coredns, "tsig.secretFile", 1), "required");
    assert_eq!(cell(&coredns, "timeoutSeconds", 1), "10");
    let mikrotik = keyed(&installation, "### `mikrotik`");
    assert_eq!(cell(&mikrotik, "url", 1), "required");
    assert_eq!(cell(&mikrotik, "usernameFile, passwordFile", 1), "required");
    assert_eq!(cell(&mikrotik, "caFile", 1), "the system roots");
    assert_eq!(cell(&mikrotik, "timeoutSeconds", 1), "15");
}

/// The keys of a section the table calls required, one left out at a time:
/// the code must refuse the section.
#[test]
fn the_required_keys_of_the_provider_tables_are_refused_without_a_value() {
    let coredns_without_server = "coredns:
  zones: [home.example.com]
  tsig: { keyName: homie-key.example.com, secretFile: /secrets/tsig/tsig.key }";
    let error = serde_saphyr::from_str::<Config>(
        format!("{}\n{coredns_without_server}", minimal()).as_str(),
    )
    .unwrap_err();
    assert!(error.to_string().contains("server"), "{error}");
    let error = serde_saphyr::from_str::<Config>(
        format!(
            "{}\ncoredns:\n  server: 192.0.2.53:1053\n  tsig: {{ keyName: homie-key.example.com, secretFile: /secrets/tsig/tsig.key }}",
            minimal()
        )
        .as_str(),
    )
    .unwrap_err();
    assert!(error.to_string().contains("zones"), "{error}");

    let mikrotik_without_url = "mikrotik:
  usernameFile: /secrets/mikrotik/username
  passwordFile: /secrets/mikrotik/password";
    let error =
        serde_saphyr::from_str::<Config>(format!("{}\n{mikrotik_without_url}", minimal()).as_str())
            .unwrap_err();
    assert!(error.to_string().contains("url"), "{error}");
}

/// The server-side sample of the installation document shows the `allow`
/// rule of the key. HOMIE writes `A` records and `AAAA` records and its
/// marker as `TXT` (`src/providers/coredns/message.rs`).
#[test]
fn the_server_side_sample_allows_every_record_type_homie_writes() {
    let installation = installation();
    let allow = installation
        .lines()
        .map(str::trim)
        .find(|line| line.starts_with("allow "))
        .expect("the sample names the allow rule of the key");
    for kind in ["A", "AAAA", "TXT"] {
        assert!(
            allow.split_whitespace().any(|word| word == kind),
            "{allow}: no {kind} in the rule of the key"
        );
    }
}

/// What the kustomization applies: the quick start of the installation
/// document says of the `apply -k` that the CRD is one of the resources,
/// and the comment names it.
#[test]
fn the_quick_start_says_what_the_kustomization_applies() {
    let kustomization: serde_json::Value =
        serde_saphyr::from_str(&read("deploy/manifests/kustomization.yaml"))
            .expect("the kustomization");
    let resources = kustomization["resources"]
        .as_array()
        .expect("a list of resources")
        .iter()
        .map(|resource| resource.as_str().expect("a name").to_owned())
        .collect::<Vec<_>>();
    assert_eq!(
        resources,
        ["namespace.yaml", "crd.json", "rbac.yaml", "deployment.yaml"]
    );
    let installation = installation();
    let line = installation
        .lines()
        .find(|line| line.contains("apply -k deploy/manifests"))
        .expect("the quick start applies the kustomization");
    assert!(
        line.to_lowercase().contains("crd"),
        "the comment of the quick start omits a resource: {line}"
    );
}

/// How many tests are ignored for the CoreDNS container: the
/// architecture document says it, and says which binaries hold them.
#[test]
fn the_architecture_document_says_how_many_tests_need_the_coredns_container() {
    // In two pieces, so that this file is not counted itself.
    const IMAGE: &str = "coredns/coredns:1.15.0";
    const MARKER: &str = "needs Docker and the image ";
    let marker = format!("{MARKER}{IMAGE}");
    let mut ignored: u64 = 0;
    let mut binaries = Vec::new();
    for path in tree::files_under(&Path::new(ROOT).join("tests")) {
        if path.extension().and_then(|extension| extension.to_str()) != Some("rs") {
            continue;
        }
        let text = std::fs::read_to_string(&path).expect("text");
        let count = text.matches(&marker).count();
        if count > 0 {
            ignored += count as u64;
            binaries.push(
                path.file_stem()
                    .expect("a name")
                    .to_string_lossy()
                    .to_string(),
            );
        }
    }
    assert!(ignored > 0, "the marker names no test any more");

    let design = read("docs/design/01-architecture.md");
    let paragraph = design
        .split("\n\n")
        .find(|paragraph| paragraph.contains("are ignored by default"))
        .expect("the architecture document says which tests are ignored");
    let said: u64 = paragraph
        .split_whitespace()
        .find_map(|word| word_number(word.trim_matches(|c: char| !c.is_ascii_alphanumeric())))
        .expect("the number of tests is written as a word");
    assert_eq!(said, ignored, "{binaries:?} hold the ignored tests");
    for binary in binaries {
        assert!(
            design.contains(&binary),
            "the architecture document does not name {binary}"
        );
    }
}

/// The numbers a document spells as words.
fn word_number(word: &str) -> Option<u64> {
    let words = [
        ("One", 1),
        ("Two", 2),
        ("Three", 3),
        ("Four", 4),
        ("Five", 5),
        ("Six", 6),
        ("Seven", 7),
        ("Eight", 8),
        ("Nine", 9),
        ("Ten", 10),
    ];
    words
        .iter()
        .find(|(name, _)| *name == word)
        .map(|(_, number)| *number)
}

/// What `Degraded` says: the code degrades a part that is asked for and not
/// delivered, whether it failed or no provider that is on can deliver it
/// (`homie::api::conditions`). The table of the operations document says
/// as much.
#[test]
fn the_degraded_row_of_the_status_is_what_the_code_degrades() {
    use homie::api::PartState;
    use homie::api::conditions::{self, Parts};

    let mut parts = Parts::nothing_requested();
    parts.internal_route = PartState::ready(conditions::reason::APPLIED, "as desired");
    parts.coredns = PartState::NotConfigured("no DNS provider is configured".to_owned());
    assert!(
        conditions::degraded(&parts),
        "NotConfigured is degraded, a provider is missing"
    );
    parts.coredns = PartState::off("no CoreDNS provider is configured");
    assert!(
        !conditions::degraded(&parts),
        "a provider that is off is not degraded"
    );

    let rows = keyed(&read("docs/operations.md"), "## Status and events");
    let degraded = cell(&rows, "Degraded", 1);
    for what in [
        "failure",
        "conflict",
        "provider that is asked for and missing",
    ] {
        assert!(
            degraded.contains(what),
            "the row of Degraded says nothing of a {what}: {degraded}"
        );
    }
}
