//! Metrics contract (Plan 4C).

use forge_web::Metrics;
use std::time::Duration;

#[test]
fn http_and_capability_counters_are_registered_once() {
    let metrics = Metrics::new();
    metrics.request_started();
    metrics.request_finished("GET", "/health", 200, Duration::from_millis(1));
    metrics.capability_call("demo.query", "allow");
    metrics.capability_call("demo.query", "allow");
    metrics.capability_call("demo.mutate", "deny");

    let text = metrics.render();
    assert!(
        text.contains(
            "forge_http_requests_total{method=\"GET\",route=\"/health\",status=\"200\"} 1"
        ),
        "{text}"
    );
    assert!(
        text.contains("# TYPE forge_http_requests_total counter"),
        "{text}"
    );
    assert!(
        text.contains("# TYPE forge_capability_calls_total counter"),
        "{text}"
    );
    assert!(
        text.contains(
            "forge_capability_calls_total{capability=\"demo.query\",decision=\"allow\"} 2"
        ),
        "{text}"
    );
    assert!(
        text.contains(
            "forge_capability_calls_total{capability=\"demo.mutate\",decision=\"deny\"} 1"
        ),
        "{text}"
    );
    // HELP/TYPE lines appear once each.
    assert_eq!(
        text.matches("# TYPE forge_capability_calls_total counter")
            .count(),
        1
    );
    assert_eq!(
        text.matches("# TYPE forge_http_requests_total counter")
            .count(),
        1
    );
}
