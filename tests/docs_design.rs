//! What is written of what is deployed, against what is committed and what
//! the code exposes: the pod and the rights of the security document
//! against the manifests, and the refusals of the installation document
//! against `src/config`. The links and the indexes of the documentation are
//! held to the tree as well. The schema of the API document is
//! `tests/docs_schema.rs`.

use std::path::Path;

use serde_json::{Value, json};

#[path = "common/tree.rs"]
mod tree;

const ROOT: &str = env!("CARGO_MANIFEST_DIR");

fn read(relative: &str) -> String {
    let path = Path::new(ROOT).join(relative);
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

/// The whole text of a section: from the heading to the next one of the same
/// or higher level.
fn section(text: &str, heading: &str) -> String {
    let level = heading.chars().take_while(|c| *c == '#').count();
    let from = text
        .find(heading)
        .unwrap_or_else(|| panic!("{heading}: no such heading"));
    let rest = &text[from + heading.len()..];
    let until = ["\n#"]
        .iter()
        .filter_map(|marker| rest.find(marker))
        .filter(|at| {
            // A heading of the same level or higher: `###` ends a `##`.
            rest[at + 1..]
                .lines()
                .next()
                .is_some_and(|line| line.chars().take_while(|c| *c == '#').count() <= level)
        })
        .min();
    let mut taken = text[from..].to_owned();
    if let Some(at) = until {
        taken.truncate(heading.len() + at);
    }
    taken
}

/// The rows of the first table of `text`, split into trimmed cells without
/// their backticks. Prose before the table is skipped.
fn table(text: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut in_table = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with('|') {
            in_table = true;
            if line.contains("---") {
                continue;
            }
            rows.push(
                line.trim_matches('|')
                    .split('|')
                    .map(|cell| cell.trim().replace('`', ""))
                    .collect::<Vec<_>>(),
            );
        } else if in_table {
            break;
        }
    }
    assert!(
        !rows.is_empty(),
        "no table in: {}",
        &text[..200.min(text.len())]
    );
    rows
}

fn yaml(relative: &str) -> Value {
    serde_saphyr::from_str(&read(relative)).expect("the manifest is YAML")
}

/// The pod the security document describes is the one that is deployed.
#[test]
fn the_pod_of_the_security_document_is_the_one_deployed() {
    let deployment = yaml("deploy/manifests/deployment.yaml");
    let pod = &deployment["spec"]["template"]["spec"];
    let container = &pod["containers"][0];

    let rows = table(&section(&read("docs/design/05-security.md"), "## 7. Pod"));
    let row = |setting: &str| -> String {
        rows.iter()
            .find(|cells| cells[0] == setting)
            .unwrap_or_else(|| panic!("{setting}: no such row of the pod"))
            .iter()
            .skip(1)
            .cloned()
            .collect::<Vec<_>>()
            .join(" | ")
    };

    assert!(row("Image").contains("distroless"));
    assert_eq!(row("User"), "runAsNonRoot, runAsUser: 65532");
    assert_eq!(
        pod["securityContext"]["runAsNonRoot"],
        json!(true),
        "runAsNonRoot"
    );
    assert_eq!(
        pod["securityContext"]["runAsUser"],
        json!(65532),
        "the user"
    );
    assert_eq!(
        row("File system"),
        "readOnlyRootFilesystem: true; the only volumes are the ConfigMap and the Secrets"
    );
    assert_eq!(
        container["securityContext"]["readOnlyRootFilesystem"],
        json!(true)
    );
    assert_eq!(row("Seccomp"), "RuntimeDefault");
    assert_eq!(
        pod["securityContext"]["seccompProfile"]["type"],
        json!("RuntimeDefault")
    );
    assert_eq!(row("Replicas"), "1, strategy: Recreate");
    assert_eq!(deployment["spec"]["replicas"], json!(1));
    assert_eq!(deployment["spec"]["strategy"]["type"], json!("Recreate"));

    // The resources: what the deployment asks, the table says.
    let resources = row("Resources");
    assert_eq!(
        container["resources"]["requests"]["cpu"],
        json!("10m"),
        "the request of CPU"
    );
    assert!(resources.contains("cpu: 10m"), "{resources}");
    let request = container["resources"]["requests"]["memory"]
        .as_str()
        .expect("a memory request");
    assert!(
        resources.contains(&format!("memory: {request}")),
        "{resources}: it says nothing of the request {request}"
    );
    let limit = container["resources"]["limits"]["memory"]
        .as_str()
        .expect("a memory limit");
    assert!(
        resources.contains(&format!("limit memory: {limit}")),
        "{resources}: it says nothing of the limit {limit}"
    );
}

/// The rights in the table of the security document are the ones of the
/// manifest.
#[test]
fn the_rbac_table_of_the_security_document_is_the_manifest() {
    // Resource of the table -> (api group, resource) of the manifest. The
    // resource is written with its group in the table.
    const GROUPS: [(&str, (&str, &str)); 7] = [
        (
            "exposures.homie.twistedminds.ru",
            ("homie.twistedminds.ru", "exposures"),
        ),
        (
            "exposures.homie.twistedminds.ru/status",
            ("homie.twistedminds.ru", "exposures/status"),
        ),
        ("ingressroutes.traefik.io", ("traefik.io", "ingressroutes")),
        (
            "ingressroutetcps.traefik.io",
            ("traefik.io", "ingressroutetcps"),
        ),
        ("services", ("", "services")),
        (
            "endpointslices.discovery.k8s.io",
            ("discovery.k8s.io", "endpointslices"),
        ),
        ("events.events.k8s.io", ("events.k8s.io", "events")),
    ];

    let rows = table(&section(&read("docs/design/05-security.md"), "## 2. RBAC"));
    let said = |resource: &str| -> Vec<String> {
        let row = rows
            .iter()
            .find(|cells| cells[0] == resource)
            .unwrap_or_else(|| panic!("{resource}: no row in the table of the rights"));
        // The verbs are in the second cell. A remark in parentheses says
        // what a verb is for, and a sentence after the verbs says where they
        // are used: neither is a verb.
        let mut cell = String::new();
        let mut depth = 0;
        for character in row[1].chars() {
            match character {
                '(' => depth += 1,
                ')' => depth -= 1,
                '.' if depth == 0 => break,
                _ if depth == 0 => cell.push(character),
                _ => {}
            }
        }
        cell.split(',')
            .map(|verb| verb.trim().to_owned())
            .filter(|verb| !verb.is_empty())
            .collect()
    };

    let documents: Vec<Value> = {
        let text = read("deploy/manifests/rbac.yaml");
        let mut documents = Vec::new();
        let mut current = String::new();
        for line in text.lines() {
            if line.trim_end() == "---" {
                documents.push(serde_saphyr::from_str(&current).expect("YAML"));
                current.clear();
            } else {
                current.push_str(line);
                current.push('\n');
            }
        }
        documents.push(serde_saphyr::from_str(&current).expect("YAML"));
        documents
    };
    let rules = documents[1]["rules"]
        .as_array()
        .expect("the rules of the ClusterRole")
        .iter()
        .map(|rule| {
            (
                rule["apiGroups"][0].as_str().expect("a group").to_owned(),
                rule["resources"][0]
                    .as_str()
                    .expect("a resource")
                    .to_owned(),
                rule["verbs"]
                    .as_array()
                    .expect("verbs")
                    .iter()
                    .map(|verb| verb.as_str().expect("a verb").to_owned())
                    .collect::<Vec<_>>(),
            )
        })
        .collect::<Vec<_>>();

    assert_eq!(
        rules.len(),
        GROUPS.len(),
        "the manifest has one rule per row"
    );
    for (resource, (group, name)) in GROUPS {
        let mut expected = said(resource);
        expected.sort();
        let rule = rules
            .iter()
            .find(|(rule_group, rule_resource, _)| rule_group == group && rule_resource == name)
            .unwrap_or_else(|| panic!("{resource}: no rule in the manifest"));
        let mut granted = rule.2.clone();
        granted.sort();
        assert_eq!(granted, expected, "the verbs of {resource}");
    }
}

/// Every refusal of the configuration, as `src/config` validates it, is named
/// by the list of the refusals in the installation document; and nothing
/// is named there that the controller does not check.
#[test]
fn the_refusals_of_the_installation_document_are_the_ones_the_configuration_has() {
    let section = section(&read("docs/installation.md"), "### The rules of the start");
    // The list is prose: one line of the file is several words of the list.
    let section = section.split_whitespace().collect::<Vec<_>>().join(" ");
    let refused = |phrase: &str| {
        assert!(
            section.contains(phrase),
            "the list of the refusals of the installation document does not name: {phrase}"
        )
    };
    // The rules of the whole file (src/config/app.rs).
    refused("a `clusterId` that is empty, holds `/` or is longer than 63 characters");
    refused("a zero drift interval");
    refused("a `concurrency` of 0");
    // The routes (src/config/routes.rs).
    refused("equal entry points");
    refused("a TLS part with none or several keys");
    refused("a TCP port of `routes.tcp` that is 0");
    refused("a TCP port or a TCP entry point listed twice");
    refused("a TCP entry point that is an HTTPS entry point");
    refused("a TCP port that is the port of the HTTPS entry points");
    // The check (src/config/readiness.rs).
    refused("a port of the check, of its resolver or of the CoreDNS server that is 0");
    refused("a timeout of 0");
    refused("`caFiles` together with `insecureTLS`");
    refused("a schedule of the check that spins or stalls");
    // The DNS providers (src/config/dns.rs, coredns.rs, mikrotik.rs).
    refused("a `dns.ttlSeconds` of 0");
    refused("A zone that is a suffix of another zone is refused at the start");
    refused("a `mikrotik.url` that carries a user");
    // The router is spoken to over the origin alone; there is no option
    // beside `https://`.
    refused("not the origin of an `https://` address");
    // The web interface (src/config/ui.rs).
    refused("a `ui.port` that is 0 or the port of the endpoints");
    refused("a `ui.path` that is not `/` or a folder that ends with a slash");

    // A check the code does not have is not described as one it has.
    assert!(
        !section.contains("an external TLS resolver without an external entry point"),
        "no provider checks a resolver against the entry points"
    );
}

/// The web interface as its document writes it is the one the binary
/// serves: the policy of the table is the one every answer carries
/// (`src/ui/answer.rs`), and every path of the table of the API is served.
#[test]
fn the_web_interface_document_is_what_the_interface_answers() {
    let page = read("docs/design/08-web-interface.md");

    let headers = table(&section(&page, "## 4. What every answer carries"));
    let policy = headers
        .iter()
        .find(|cells| cells[0] == "Content-Security-Policy")
        .expect("the row of the policy");
    assert_eq!(policy[1], homie::ui::answer::POLICY);
    for (name, value) in [
        ("Referrer-Policy", "no-referrer"),
        ("X-Content-Type-Options", "nosniff"),
        ("X-Frame-Options", "DENY"),
        ("Cache-Control", "no-cache"),
    ] {
        let row = headers
            .iter()
            .find(|cells| cells[0] == name)
            .unwrap_or_else(|| panic!("{name}: a row of the table"));
        assert_eq!(row[1], value);
    }

    let paths = table(&section(&page, "## 3. The API"));
    assert_eq!(paths.len(), 4, "three paths under the header");
    for path in &paths[1..] {
        let asked = homie::ui::answer::ask("/", &format!("/{}", path[0]));
        assert_ne!(
            asked,
            homie::ui::answer::Ask::Nothing,
            "{} is served",
            path[0]
        );
        assert_ne!(
            asked,
            homie::ui::answer::Ask::Moved,
            "{} is served",
            path[0]
        );
    }
}

/// Every relative link of the README and of the documents points at a file
/// of the repository, and the indexes name every document and every record
/// of a decision there is, and nothing else.
#[test]
fn every_link_of_the_documents_resolves() {
    let mut documents = tree::files_under(&Path::new(ROOT).join("docs"));
    documents.push(Path::new(ROOT).join("README.md"));
    let mut links = Vec::new();
    for document in &documents {
        let text = read(&relative(document));
        let mut rest = text.as_str();
        while let Some(at) = rest.find("](") {
            let after = &rest[at + 2..];
            let target = after.split(')').next().expect("a link ends");
            if !target.starts_with("http://")
                && !target.starts_with("https://")
                && !target.starts_with('#')
                && !target.is_empty()
            {
                links.push((relative(document), target.to_owned()));
            }
            rest = after;
        }
    }
    assert!(links.len() >= 40, "{} links were found", links.len());
    for (from, target) in links {
        let path = Path::new(ROOT)
            .join(&from)
            .parent()
            .expect("a directory")
            .join(target.split('#').next().expect("a target"));
        assert!(
            path.is_file() || path.is_dir(),
            "{from} links to {target}, and it is not there"
        );
    }
}

/// The path from the root of the repository, with the separator of it.
fn relative(path: &Path) -> String {
    path.strip_prefix(ROOT)
        .expect("under the root")
        .to_string_lossy()
        .replace('\\', "/")
}

#[test]
fn the_indexes_name_every_document_and_adr() {
    // The index of the documentation names what lies next to it; the index
    // under `design/` names what lies there and under `adr/`.
    const INDEXES: [&str; 2] = ["docs/README.md", "docs/design/README.md"];
    let named = INDEXES
        .iter()
        .flat_map(|index| {
            let directory = Path::new(index).parent().expect("a directory");
            read(index)
                .lines()
                .filter(|line| {
                    let line = line.trim_start();
                    line.starts_with("- [") || line.starts_with("| [")
                })
                .filter_map(|line| line.split("](").nth(1))
                .map(|target| {
                    let target = target.split(')').next().expect("a link");
                    clean_up(&directory.join(target).to_string_lossy().replace('\\', "/"))
                })
                .collect::<Vec<_>>()
        })
        .filter(|path| !INDEXES.contains(&path.as_str()))
        .collect::<Vec<_>>();

    let mut on_disk = Vec::new();
    for path in tree::files_under(&Path::new(ROOT).join("docs")) {
        let path = relative(&path);
        if !INDEXES.contains(&path.as_str()) {
            on_disk.push(path);
        }
    }
    let mut resolved = named;
    resolved.sort();
    let mut expected = on_disk;
    expected.sort();
    assert_eq!(resolved, expected, "the tables of the indexes");
}

/// `a/b/../c` is `a/c`: a link of the index goes through `..`.
fn clean_up(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            ".." => {
                parts.pop();
            }
            "." => {}
            other => parts.push(other),
        }
    }
    parts.join("/")
}
