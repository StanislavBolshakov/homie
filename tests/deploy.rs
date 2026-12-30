//! What is committed for the cluster, and what is committed about it: the
//! CRD is what the code prints, the example configuration is one the
//! controller runs with, the rights are exactly the ones listed, and the
//! GitOps example says the same as the manifests.

#[path = "common/tree.rs"]
mod tree;

use std::net::{IpAddr, Ipv4Addr};
use std::path::Path;

use homie::api::{Exposure, crd_json, to_model};
use homie::config::Config;
use kube::{Resource, ResourceExt};
use serde_json::{Value, json};

const ROOT: &str = env!("CARGO_MANIFEST_DIR");
/// What goes to a cluster, or is copied into what goes to a cluster: every
/// file, and nothing else is committed under `deploy/`.
const COMMITTED: [&str; 14] = [
    "deploy/examples/configmap.example.yaml",
    "deploy/examples/exposure-address.yaml",
    "deploy/examples/exposure-addresses.yaml",
    "deploy/examples/exposure-routes.yaml",
    "deploy/examples/exposure.yaml",
    "deploy/examples/flux/gitrepository.yaml",
    "deploy/examples/flux/homie.yaml",
    "deploy/examples/flux/site.yaml",
    "deploy/image/Dockerfile",
    "deploy/manifests/crd.json",
    "deploy/manifests/deployment.yaml",
    "deploy/manifests/kustomization.yaml",
    "deploy/manifests/namespace.yaml",
    "deploy/manifests/rbac.yaml",
];

/// Every file under a directory of the repository.
fn files_under(directory: &str) -> Vec<std::path::PathBuf> {
    tree::files_under(&Path::new(ROOT).join(directory))
}

fn read(relative: &str) -> String {
    let path = Path::new(ROOT).join(relative);
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

/// Every document of a YAML file that holds several.
fn documents(text: &str) -> Vec<Value> {
    let mut documents = Vec::new();
    let mut current = String::new();
    for line in text.lines() {
        if line.trim_end() == "---" {
            documents.push(yaml(&current));
            current.clear();
        } else {
            current.push_str(line);
            current.push('\n');
        }
    }
    documents.push(yaml(&current));
    documents
}

fn yaml(text: &str) -> Value {
    if text.trim().is_empty() {
        return Value::Null;
    }
    serde_saphyr::from_str(text).unwrap_or_else(|error| panic!("{text}: {error}"))
}

#[test]
fn the_committed_crd_is_what_the_code_prints() {
    let committed = read("deploy/manifests/crd.json");
    let printed = crd_json().expect("the CRD serializes");
    assert_eq!(
        committed,
        format!("{printed}\n"),
        "run `homie crd > deploy/manifests/crd.json`"
    );
    let crd: Value = serde_json::from_str(&committed).expect("JSON");
    assert_eq!(crd["metadata"]["name"], "exposures.homie.twistedminds.ru");
    assert_eq!(crd["spec"]["group"], "homie.twistedminds.ru");
    assert_eq!(crd["spec"]["names"]["kind"], "Exposure");
    assert_eq!(crd["spec"]["scope"], "Namespaced");
}

#[test]
fn the_example_configuration_is_one_the_controller_runs_with() {
    let manifest = yaml(&read("deploy/examples/configmap.example.yaml"));
    let text = manifest["data"]["config.yaml"]
        .as_str()
        .expect("the configuration is there");
    let config: Config = serde_saphyr::from_str(text).expect("the example parses");
    config.validate().expect("the example is valid");
    assert!(
        config.readiness.is_some(),
        "the example shows the active check"
    );
}

#[test]
fn the_rights_are_exactly_the_ones_listed() {
    let documents = documents(&read("deploy/manifests/rbac.yaml"));
    assert_eq!(documents[0]["kind"], json!("ServiceAccount"));
    assert_eq!(documents[0]["metadata"]["name"], json!("homie"));
    assert_eq!(documents[0]["metadata"]["namespace"], json!("homie-system"));
    assert_eq!(documents[1]["kind"], json!("ClusterRole"));
    assert_eq!(documents[2]["kind"], json!("ClusterRoleBinding"));
    assert_eq!(
        documents[2]["subjects"][0]["namespace"],
        json!("homie-system")
    );

    let rule = |groups: &[&str], resource: &str, verbs: &[&str]| json!({ "apiGroups": groups, "resources": [resource], "verbs": verbs });
    assert_eq!(
        documents[1]["rules"],
        json!([
            // The controller lists and watches; it patches the finalizer.
            // Nothing reads one Exposure back: the cache of the controller
            // has it, and `patch_status` writes it.
            rule(
                &["homie.twistedminds.ru"],
                "exposures",
                &["list", "watch", "patch"]
            ),
            rule(&["homie.twistedminds.ru"], "exposures/status", &["patch"]),
            // The routes, HTTPS and TCP: server-side apply is a patch, and
            // the API server authorizes the apply that creates the object as
            // a `create`. The live object is read by a `get`.
            rule(
                &["traefik.io"],
                "ingressroutes",
                &["get", "list", "watch", "create", "patch", "delete"]
            ),
            rule(
                &["traefik.io"],
                "ingressroutetcps",
                &["get", "list", "watch", "create", "patch", "delete"]
            ),
            // A Service that a spec names is read by a pass when it looks
            // for it, and nothing more.
            rule(&[""], "services", &["get"]),
            rule(&["discovery.k8s.io"], "endpointslices", &["get", "list"]),
            rule(&["events.k8s.io"], "events", &["create", "patch"]),
        ])
    );
}

#[test]
fn the_deployment_is_a_restricted_pod_with_one_replica() {
    let deployment = yaml(&read("deploy/manifests/deployment.yaml"));
    assert_eq!(deployment["metadata"]["namespace"], json!("homie-system"));
    assert_eq!(deployment["spec"]["replicas"], json!(1));
    let pod = &deployment["spec"]["template"]["spec"];
    assert_eq!(pod["serviceAccountName"], json!("homie"));
    assert_eq!(pod["securityContext"]["runAsNonRoot"], json!(true));
    assert_eq!(
        pod["securityContext"]["seccompProfile"]["type"],
        json!("RuntimeDefault")
    );
    let container = &pod["containers"][0];
    assert_eq!(
        container["securityContext"]["allowPrivilegeEscalation"],
        json!(false)
    );
    assert_eq!(
        container["securityContext"]["capabilities"]["drop"],
        json!(["ALL"])
    );
    assert_eq!(
        container["securityContext"]["readOnlyRootFilesystem"],
        json!(true)
    );
    assert_eq!(container["resources"]["limits"]["memory"], json!("64Mi"));
    assert_eq!(
        container["args"],
        json!(["--config", "/etc/homie/config.yaml"])
    );
    assert_eq!(
        container["volumeMounts"][0]["mountPath"],
        json!("/etc/homie")
    );
    assert_eq!(pod["volumes"][0]["configMap"]["name"], json!("homie"));
    assert_eq!(
        yaml(&read("deploy/examples/configmap.example.yaml"))["metadata"]["name"],
        json!("homie")
    );
}

#[test]
fn the_pod_exposes_its_endpoints_and_is_probed_on_them() {
    let deployment = yaml(&read("deploy/manifests/deployment.yaml"));
    let container = &deployment["spec"]["template"]["spec"]["containers"][0];
    assert_eq!(
        container["ports"],
        json!([{ "name": "http", "containerPort": 8080, "protocol": "TCP" }])
    );
    assert_eq!(
        container["livenessProbe"]["httpGet"],
        json!({ "path": "/livez", "port": "http" })
    );
    assert_eq!(
        container["readinessProbe"]["httpGet"],
        json!({ "path": "/readyz", "port": "http" })
    );
    // The name of the pod, for the events.
    assert_eq!(
        container["env"],
        json!([{
            "name": "CONTROLLER_POD_NAME",
            "valueFrom": { "fieldRef": { "fieldPath": "metadata.name" } }
        }])
    );
}

#[test]
fn the_example_exposure_is_a_well_formed_object() {
    let mut exposure: Exposure = serde_saphyr::from_str(&read("deploy/examples/exposure.yaml"))
        .expect("the example is an Exposure");
    assert_eq!(exposure.namespace().as_deref(), Some("git"));
    // The API server adds the uid; the file cannot have it.
    exposure.meta_mut().uid = Some("uid-of-the-example".to_owned());
    let model = to_model(&exposure, "home-1").expect("the example is a model");
    assert_eq!(
        model.target.service().map(|service| service.name.as_str()),
        Some("forgejo")
    );
    assert_eq!(model.publications.len(), 1);
    assert_eq!(
        model.publications[0].hostnames[0].as_str(),
        "git.home.example.com"
    );
}

#[test]
fn the_example_of_an_address_is_a_well_formed_object() {
    let mut exposure: Exposure =
        serde_saphyr::from_str(&read("deploy/examples/exposure-address.yaml"))
            .expect("the example is an Exposure");
    assert_eq!(exposure.namespace().as_deref(), Some("infra"));
    exposure.meta_mut().uid = Some("uid-of-the-example".to_owned());
    let model = to_model(&exposure, "home-1").expect("the example is a model");
    // Records only: no Service, and nothing published outside.
    assert!(model.target.service().is_none());
    let wanted: IpAddr = "192.0.2.10".parse().expect("an address");
    assert_eq!(model.target.addresses(Ipv4Addr::LOCALHOST), [wanted]);
    assert_eq!(model.publications.len(), 1);
    assert_eq!(
        model.publications[0].hostnames[0].as_str(),
        "host-01.home.example.com"
    );
}

#[test]
fn the_example_of_several_addresses_is_a_well_formed_object() {
    let mut exposure: Exposure =
        serde_saphyr::from_str(&read("deploy/examples/exposure-addresses.yaml"))
            .expect("the example is an Exposure");
    assert_eq!(exposure.namespace().as_deref(), Some("infra"));
    exposure.meta_mut().uid = Some("uid-of-the-example".to_owned());
    let model = to_model(&exposure, "home-1").expect("the example is a model");
    // One address of the spec, none: the list is the target.
    assert!(exposure.spec.address.is_none() && exposure.spec.service_ref.is_none());
    let wanted = ["192.0.2.11", "192.0.2.12", "192.0.2.13"]
        .map(|text| text.parse::<IpAddr>().expect("an address"));
    assert_eq!(model.target.addresses(Ipv4Addr::LOCALHOST), wanted);
    assert_eq!(model.publications.len(), 1);
    assert_eq!(
        model.publications[0].hostnames[0].as_str(),
        "node.home.example.com"
    );
}

#[test]
fn the_example_of_several_routes_is_a_well_formed_object() {
    let mut exposure: Exposure =
        serde_saphyr::from_str(&read("deploy/examples/exposure-routes.yaml"))
            .expect("the example is an Exposure");
    assert_eq!(exposure.namespace().as_deref(), Some("git"));
    exposure.meta_mut().uid = Some("uid-of-the-example".to_owned());
    let model = to_model(&exposure, "home-1").expect("the example is a model");
    // Each route behind its own Service: the shorthand names none.
    assert!(model.target.service().is_none());
    let routes = model.target.routes();
    assert_eq!(routes.len(), 2);
    assert_eq!(routes[1].name, "ssh");
    assert_eq!(model.publications.len(), 1);
    assert_eq!(
        model.publications[0].hostnames[0].as_str(),
        "git.home.example.com"
    );
    // The two examples agree: the example configuration names an entry
    // point for the port of every route of the example Exposure.
    let manifest = yaml(&read("deploy/examples/configmap.example.yaml"));
    let config: Config = serde_saphyr::from_str(
        manifest["data"]["config.yaml"]
            .as_str()
            .expect("the configuration is there"),
    )
    .expect("the example parses");
    for route in routes {
        assert!(
            config
                .routes
                .entry_point(
                    homie::model::Scope::Internal,
                    route.protocol,
                    route.port,
                    config.https_port(),
                )
                .is_some(),
            "the example configuration has no entry point for port {} of the route {}",
            route.port,
            route.name
        );
    }
}

/// The Flux example and the deployment name the release of the version of
/// the crate: a version that moves takes them along, and this says so.
#[test]
fn the_examples_name_the_version_of_the_crate() {
    let manifest = std::fs::read_to_string(Path::new(ROOT).join("Cargo.toml")).expect("Cargo.toml");
    let version = manifest
        .lines()
        .find_map(|line| line.strip_prefix("version = \"")?.strip_suffix('"'))
        .expect("the version of the crate");
    let repository = documents(&read("deploy/examples/flux/gitrepository.yaml"));
    assert_eq!(
        repository[0]["spec"]["ref"]["tag"],
        json!(format!("v{version}"))
    );
    let deployment = yaml(&read("deploy/manifests/deployment.yaml"));
    assert_eq!(
        deployment["spec"]["template"]["spec"]["containers"][0]["image"],
        json!(format!("homie:{version}"))
    );
}

#[test]
fn nothing_but_the_committed_files_is_under_deploy() {
    let mut found = Vec::new();
    for path in files_under("deploy") {
        let text = std::fs::read_to_string(&path).expect("text");
        match path.extension().and_then(|extension| extension.to_str()) {
            Some("yaml") | Some("yml") => {
                for document in documents(&text) {
                    assert!(
                        document.get("kind").is_some(),
                        "{} has no kind",
                        path.display()
                    );
                }
            }
            Some("json") => {
                serde_json::from_str::<Value>(&text).expect("the JSON parses");
            }
            // The file the image is built from: nothing is applied of it.
            None if path.file_name().is_some_and(|name| name == "Dockerfile") => {}
            _ => panic!("an unexpected file: {}", path.display()),
        }
        found.push(relative(&path));
    }
    found.sort();
    assert_eq!(found, COMMITTED, "the list of this test and the directory");
}

/// The path from the root of the repository, with the separator of the
/// repository.
fn relative(path: &Path) -> String {
    path.strip_prefix(ROOT)
        .expect("under the root")
        .to_string_lossy()
        .replace('\\', "/")
}

#[test]
fn kustomize_applies_every_manifest_but_the_example_configuration() {
    let kustomization = yaml(&read("deploy/manifests/kustomization.yaml"));
    assert_eq!(kustomization["kind"], json!("Kustomization"));
    assert_eq!(
        kustomization["resources"],
        json!(["namespace.yaml", "crd.json", "rbac.yaml", "deployment.yaml"])
    );
    for resource in kustomization["resources"].as_array().expect("a list") {
        assert!(
            Path::new(ROOT)
                .join("deploy/manifests")
                .join(resource.as_str().unwrap())
                .is_file(),
            "{resource}"
        );
    }
}

#[test]
fn flux_applies_deploy_with_the_image_replaced_by_the_site() {
    let repository = documents(&read("deploy/examples/flux/gitrepository.yaml"));
    assert_eq!(repository[0]["kind"], json!("GitRepository"));
    assert_eq!(repository[0]["metadata"]["name"], json!("homie"));
    let site = documents(&read("deploy/examples/flux/site.yaml"));
    assert_eq!(site.len(), 2);
    assert_eq!(site[0]["kind"], json!("Kustomization"));
    assert_eq!(site[1]["kind"], json!("Kustomization"));
    assert_eq!(
        site[1]["spec"]["dependsOn"],
        json!([{ "name": "homie-site" }])
    );

    let flux = documents(&read("deploy/examples/flux/homie.yaml"));
    assert_eq!(flux[0]["kind"], json!("Kustomization"));
    let spec = &flux[0]["spec"];
    assert_eq!(spec["path"], json!("./deploy/manifests"));
    assert_eq!(
        spec["sourceRef"],
        json!({ "kind": "GitRepository", "name": "homie" })
    );
    assert_eq!(spec["prune"], json!(true));
    // The image is the one of the deployment.
    let deployment = yaml(&read("deploy/manifests/deployment.yaml"));
    let image = deployment["spec"]["template"]["spec"]["containers"][0]["image"]
        .as_str()
        .expect("the image");
    assert_eq!(
        spec["images"][0]["name"],
        json!(image.split(':').next().unwrap())
    );
    assert!(
        spec["images"][0]["digest"]
            .as_str()
            .is_some_and(|digest| digest.starts_with("sha256:")),
        "the image is pinned by digest"
    );
}

#[test]
fn every_secret_path_of_the_example_is_under_a_mount() {
    // The example configuration names files of Secrets. Each one is under a
    // directory that the deployment mounts, or that the Flux example of the
    // site adds.
    let manifest = yaml(&read("deploy/examples/configmap.example.yaml"));
    let text = manifest["data"]["config.yaml"]
        .as_str()
        .expect("the configuration is there");
    let config: Config = serde_saphyr::from_str(text).expect("the example parses");
    let mut paths = Vec::new();
    paths.push(
        config
            .coredns
            .expect("the example shows CoreDNS")
            .tsig
            .secret_file,
    );
    let router = config
        .mikrotik
        .as_ref()
        .expect("the example shows the router");
    paths.extend(router.ca_file.iter().cloned());
    paths.push(router.username_file.clone());
    paths.push(router.password_file.clone());
    paths.extend(
        config
            .readiness
            .expect("the example shows the check")
            .ca_files,
    );
    assert_eq!(paths.len(), 5, "{paths:?}");

    let deployment = yaml(&read("deploy/manifests/deployment.yaml"));
    let flux = yaml(
        documents(&read("deploy/examples/flux/homie.yaml"))[0]["spec"]["patches"][0]["patch"]
            .as_str()
            .expect("the patch is YAML"),
    );
    let containers =
        |document: &Value| document["spec"]["template"]["spec"]["containers"][0].clone();
    let mut mounts = Vec::new();
    for container in [containers(&deployment), containers(&flux)] {
        for mount in container["volumeMounts"].as_array().unwrap_or(&Vec::new()) {
            mounts.extend(mount["mountPath"].as_str().map(str::to_owned));
        }
    }
    // The configuration, and the three of the Flux example.
    assert_eq!(mounts.len(), 4, "{mounts:?}");
    for path in &paths {
        assert!(
            mounts
                .iter()
                .any(|mount| path.starts_with(Path::new(mount))),
            "{} is under no mount: {mounts:?}",
            path.display()
        );
    }
}
