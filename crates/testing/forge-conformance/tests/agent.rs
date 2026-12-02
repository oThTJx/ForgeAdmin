use forge_conformance::run_agent_conformance;

#[tokio::test]
async fn rig_agent_conformance() {
    let report = run_agent_conformance("rig-wrap-ledger").await;
    report.assert_passed();
}
