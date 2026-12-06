//! Contribution harvest: Missing ≠ Empty; Admin host fails closed; jobs reject dupes.

use forge_admin_runtime::AdminResourceContribution;
use forge_jobs::{JobDefinition, JobError, JobHandler, JobInvokeContext, JobRegistry};
use forge_kernel::module::{ContributionRegistry, ModuleError};
use forge_web::RouterContribution;
use serde_json::Value;
use std::sync::Arc;

struct NoopJob;

impl JobHandler for NoopJob {
    fn invoke<'a>(&'a self, _ctx: JobInvokeContext<'a>) -> forge_jobs::JobFuture<'a> {
        Box::pin(async { Ok(Value::Null) })
    }
}

#[test]
fn take_required_missing_vs_empty() {
    let mut bag = ContributionRegistry::new();
    match bag.take_required::<RouterContribution>("router") {
        Err(ModuleError::MissingContribution { slot: "router", .. }) => {}
        Err(e) => panic!("expected MissingContribution, got {e}"),
        Ok(_) => panic!("expected MissingContribution, got Ok"),
    }

    bag.insert(RouterContribution::from_router(forge_web::Router::new()))
        .expect("insert empty router");
    let got = bag
        .take_required::<RouterContribution>("router")
        .expect("empty router is present");
    assert!(got.router.routes().is_empty());
}

#[test]
fn duplicate_job_register_fails_closed() {
    let mut registry = JobRegistry::new();
    registry
        .register(JobDefinition::new("demo.echo"), Arc::new(NoopJob))
        .expect("first");
    let err = registry
        .register(JobDefinition::new("demo.echo"), Arc::new(NoopJob))
        .expect_err("duplicate");
    assert!(matches!(err, JobError::DuplicateJob(name) if name == "demo.echo"));
}

#[test]
fn host_admin_resources_match_orders_contribution() {
    #[cfg(feature = "orders")]
    {
        let collected = forge_admin_server::collect_host_admin_resources();
        let orders = collected
            .iter()
            .find(|s| s.id == "orders")
            .expect("orders from AdminResourceContribution");
        let direct = forge_module_orders::resource_definition();
        assert_eq!(orders.id, direct.id);
        assert_eq!(orders.owner_id, direct.owner_id);
        assert_eq!(orders.permissions.access, direct.permissions.access);
        assert_eq!(
            orders.fields.len(),
            direct.fields.len(),
            "contribution path must equal resource_definition field set"
        );
    }
}

#[test]
fn host_admin_resources_include_messaging_via_contribution() {
    let collected = forge_admin_server::collect_host_admin_resources();
    for id in [
        "messaging.inbox",
        "messaging.campaigns",
        "messaging.deliveries",
    ] {
        assert!(
            collected.iter().any(|s| s.id == id),
            "expected {id} from MessagingModule AdminResourceContribution (no free-fn harvest)"
        );
    }
}

#[test]
fn admin_resource_contribution_type_is_required_slot() {
    let mut bag = ContributionRegistry::new();
    assert!(matches!(
        bag.take_required::<AdminResourceContribution>("admin.resource"),
        Err(ModuleError::MissingContribution { .. })
    ));
}
