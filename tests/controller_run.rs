//! The process as a pod runs it: `run` listens where the deployment of the
//! pod probes and publishes. The endpoints of the pod on every address of
//! their port, and the web interface, when the configuration has it, on every
//! address of the port of its section.

mod common;

use std::path::Path;

use common::pass::config;
use homie::config::UiConfig;

const ROOT: &str = env!("CARGO_MANIFEST_DIR");

#[test]
fn the_process_listens_where_the_pod_probes_it() {
    // Without the interface: the endpoints of the pod alone.
    let (endpoints, ui) = homie::controller::listens(&config(None));
    assert_eq!(endpoints, homie::observability::ADDRESS);
    assert_eq!(ui, None);

    // With it: the same endpoints, and the interface on the port of its
    // section.
    let mut with_ui = config(None);
    with_ui.ui = Some(UiConfig {
        port: 9090,
        ..UiConfig::default()
    });
    let (endpoints, ui) = homie::controller::listens(&with_ui);
    assert_eq!(endpoints, homie::observability::ADDRESS);
    assert_eq!(ui, Some(9090));

    // Every address, on the port the deployment exposes and probes: the
    // kubelet reaches the pod on its address, not on the loopback.
    assert!(endpoints.ip().is_unspecified());
    let deployment: serde_json::Value = serde_saphyr::from_str(
        &std::fs::read_to_string(Path::new(ROOT).join("deploy/manifests/deployment.yaml"))
            .expect("the deployment"),
    )
    .expect("the deployment is YAML");
    let container = &deployment["spec"]["template"]["spec"]["containers"][0];
    assert_eq!(container["ports"][0]["name"], "http");
    assert_eq!(
        container["ports"][0]["containerPort"].as_u64(),
        Some(u64::from(endpoints.port()))
    );
    for probe in ["livenessProbe", "readinessProbe"] {
        assert_eq!(container[probe]["httpGet"]["port"], "http");
    }
}
