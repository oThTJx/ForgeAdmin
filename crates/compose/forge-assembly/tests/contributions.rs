use forge_assembly::ModuleContributions;
use forge_contracts::capability::{
    AuditClass, CapabilityBinding, CapabilityContribution, CapabilityDescriptor,
    CapabilityInvokeContext, CapabilityInvoker, CapabilityKind, CapabilityPolicy, EffectClass,
    IdempotencyClass,
};
use forge_jobs::{JobDefinition, JobHandler, JobHandlerContribution, JobInvokeContext, JobResult};
use forge_kernel::core::ModuleId;
use serde_json::Value;
use std::sync::Arc;

struct EchoJob;

impl JobHandler for EchoJob {
    fn invoke<'a>(
        &'a self,
        _ctx: JobInvokeContext<'a>,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = JobResult<Value>> + Send + 'a>> {
        Box::pin(async { Ok(Value::Null) })
    }
}

struct TestInvoker;

impl CapabilityInvoker for TestInvoker {
    fn invoke<'a>(
        &'a self,
        _ctx: CapabilityInvokeContext,
        _input: Value,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<
                    Output = Result<Value, forge_contracts::capability::CapabilityError>,
                > + Send
                + 'a,
        >,
    > {
        Box::pin(async { Ok(Value::Null) })
    }
}

fn capability(id: &str) -> CapabilityContribution {
    let descriptor = CapabilityDescriptor::builder(id)
        .version("1.0.0")
        .description(format!("Capability {id}"))
        .kind(CapabilityKind::Query)
        .policy(CapabilityPolicy {
            policy: "demo.read".into(),
            permissions: vec![],
            scopes: vec![],
            obligations: vec![],
        })
        .effect(EffectClass::ReadOnly)
        .idempotency(IdempotencyClass::NotApplicable)
        .audit(AuditClass::NotApplicable)
        .build()
        .expect("descriptor");
    CapabilityContribution::try_new(
        ModuleId::new("forge.module.test"),
        vec![CapabilityBinding::new(descriptor, Arc::new(TestInvoker))],
    )
    .expect("capability")
}

#[test]
fn merges_fixed_fields_and_keeps_empty_families_distinct() {
    let mut left = ModuleContributions::default();
    left.permissions.codes.push("demo.read".into());
    let mut right = ModuleContributions::default();
    right.permissions.codes.push("demo.write".into());

    left.merge(right).expect("merge");

    assert_eq!(left.permissions.codes, ["demo.read", "demo.write"]);
    assert!(left.resources.resources.is_empty());
}

#[test]
fn duplicate_job_names_fail_closed() {
    let mut left = ModuleContributions {
        jobs: JobHandlerContribution::single(JobDefinition::new("demo.echo"), Arc::new(EchoJob)),
        ..ModuleContributions::default()
    };
    let right = ModuleContributions {
        jobs: JobHandlerContribution::single(JobDefinition::new("demo.echo"), Arc::new(EchoJob)),
        ..ModuleContributions::default()
    };

    let error = left.merge(right).expect_err("duplicate job");
    assert!(error.to_string().contains("demo.echo"));
}

#[test]
fn duplicate_capability_ids_fail_closed() {
    let mut left = ModuleContributions::default();
    left.capabilities.push(capability("demo.query"));
    let mut right = ModuleContributions::default();
    right.capabilities.push(capability("demo.query"));

    let error = left.merge(right).expect_err("duplicate capability");
    assert!(error.to_string().contains("demo.query"));
}

#[test]
fn duplicate_shell_pack_id_fails_merge() {
    let pack = |id: &str| forge_admin_runtime::ShellPack {
        id: id.into(),
        title: "T".into(),
        title_i18n: Default::default(),
        provider_id: "forge.module.system".into(),
        menu_ids: vec!["system.users".into()],
        route_prefixes: vec!["/admin/users".into()],
        sort: 0,
    };
    let mut left = ModuleContributions::default();
    left.shell_packs.packs.push(pack("identity.staff"));
    let mut right = ModuleContributions::default();
    right.shell_packs.packs.push(pack("identity.staff"));
    assert!(left.merge(right).is_err());
}

#[test]
fn duplicate_route_prefix_fails_merge() {
    let scope = |owner: &str, prefix: &str| forge_admin_runtime::AdminRouteScope {
        owner_id: owner.into(),
        prefixes: vec![prefix.into()],
    };
    let mut left = ModuleContributions::default();
    left.admin_route_scopes
        .scopes
        .push(scope("forge.module.mall", "/admin/mall"));
    let mut right = ModuleContributions::default();
    right
        .admin_route_scopes
        .scopes
        .push(scope("forge.module.cms", "/admin/mall"));
    assert!(left.merge(right).is_err());
}

#[test]
fn duplicate_surface_owner_fails_merge() {
    use forge_admin_runtime::{ApplicationSurface, ShellIncludes};
    let surface = || {
        (
            String::from("forge.module.mall"),
            ApplicationSurface {
                title: "Mall".into(),
                title_i18n: Default::default(),
                icon: None,
                sort: 1,
                home_path: "/biz/mall".into(),
                includes: ShellIncludes::default(),
            },
        )
    };
    let mut left = ModuleContributions::default();
    left.application_surfaces.surfaces.push(surface());
    let mut right = ModuleContributions::default();
    right.application_surfaces.surfaces.push(surface());
    assert!(left.merge(right).is_err());
}
