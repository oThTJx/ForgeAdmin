use forge_conformance::run_observability_conformance;

#[tokio::test(flavor = "multi_thread")]
async fn langfuse_otlp_conformance() {
    let report = run_observability_conformance("langfuse-otlp");
    report.assert_passed();
}
