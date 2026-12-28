use crate::readiness::verdict::{ProbeOutcome, classify};
use crate::renderer::UnroutedAnswer;
use crate::renderer::traefik::UNROUTED;

/// The answer of another ingress in the tests: its own status and body.
const OTHER_INGRESS: UnroutedAnswer = UnroutedAnswer {
    status: 418,
    body: "no such route",
};

const TRAEFIK_404: &str = "HTTP/1.1 404 Not Found\r\nContent-Type: text/plain; charset=utf-8\r\nX-Content-Type-Options: nosniff\r\nContent-Length: 19\r\n\r\n404 page not found\n";

fn traefik_404_body() -> &'static [u8] {
    TRAEFIK_404.split("\r\n\r\n").nth(1).unwrap().as_bytes()
}

#[test]
fn the_unrouted_answer_of_traefik_is_pinned() {
    // `pkg/server/router/router.go` of Traefik 3.8: `http.NotFoundHandler()`.
    assert_eq!(
        UNROUTED,
        UnroutedAnswer {
            status: 404,
            body: "404 page not found"
        }
    );
}

#[test]
fn the_answer_without_a_route_proves_no_route() {
    assert_eq!(
        classify(404, traefik_404_body(), UNROUTED),
        ProbeOutcome::Unrouted
    );
    assert_eq!(
        classify(404, b" 404 page not found\n\n", UNROUTED),
        ProbeOutcome::Unrouted
    );
    // Only the exact answer counts: another status, or another body, is a Service.
    assert_eq!(
        classify(200, b"404 page not found", UNROUTED),
        ProbeOutcome::Served { status: 200 }
    );
    assert_eq!(
        classify(500, b"404 page not found", UNROUTED),
        ProbeOutcome::UnexpectedStatus(500)
    );
    assert_eq!(
        classify(404, b"404 page not found, really", UNROUTED),
        ProbeOutcome::Served { status: 404 }
    );
    assert_eq!(
        classify(404, b"", UNROUTED),
        ProbeOutcome::Served { status: 404 }
    );
}

#[test]
fn the_answer_without_a_route_is_the_one_the_renderer_names() {
    assert_eq!(
        classify(418, b"no such route", OTHER_INGRESS),
        ProbeOutcome::Unrouted
    );
    // To another ingress, the 404 of Traefik is an answer like any other.
    assert_eq!(
        classify(404, traefik_404_body(), OTHER_INGRESS),
        ProbeOutcome::Served { status: 404 }
    );
    assert_eq!(
        classify(418, b"", OTHER_INGRESS),
        ProbeOutcome::Served { status: 418 }
    );
}

#[test]
fn anything_a_service_answers_at_the_root_counts() {
    for status in [200, 204, 301, 302, 307, 308, 401, 403, 405, 409, 418, 429] {
        assert_eq!(
            classify(status, b"", UNROUTED),
            ProbeOutcome::Served { status },
            "{status}"
        );
    }
    // A 404 of the Service itself, with its own body: the route matched.
    assert_eq!(
        classify(404, b"<html>nothing here</html>", UNROUTED),
        ProbeOutcome::Served { status: 404 }
    );
}

#[test]
fn a_5xx_is_not_ready() {
    for status in [500, 502, 503, 504, 599] {
        assert_eq!(
            classify(status, b"", UNROUTED),
            ProbeOutcome::UnexpectedStatus(status),
            "{status}"
        );
    }
}

#[test]
fn outcomes_have_fixed_reasons() {
    assert_eq!(ProbeOutcome::Served { status: 302 }.reason(), "Served");
    assert_eq!(ProbeOutcome::Unrouted.reason(), "Unrouted");
    assert_eq!(ProbeOutcome::UnexpectedStatus(503).reason(), "HttpStatus");
}

#[test]
fn a_connected_tcp_route_is_served_and_says_what_it_found() {
    let connected = ProbeOutcome::Connected { port: 22, ready: 1 };
    assert_eq!(connected.reason(), "Connected");
    assert_eq!(
        connected.to_string(),
        "the entry point accepts a connection on port 22, and 1 endpoint of the Service is ready"
    );
    assert_eq!(
        ProbeOutcome::Connected {
            port: 2222,
            ready: 2
        }
        .to_string(),
        "the entry point accepts a connection on port 2222, and 2 endpoints of the Service are ready"
    );
}
