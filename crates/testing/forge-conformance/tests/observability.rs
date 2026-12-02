use forge_conformance::run_observability_conformance;

#[test]
fn langfuse_otlp_conformance() {
    let report = run_observability_conformance("langfuse-otlp");
    report.assert_passed();
}
