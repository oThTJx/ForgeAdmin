use forge_assembly::ContributedModule;
use forge_kernel::module::Module;
use forge_module_health::{HealthModule, MODULE_ID};

#[test]
fn descriptor_is_canonical_and_provides_health_seam() {
    let descriptor = HealthModule.descriptor();
    assert_eq!(descriptor.id.0, MODULE_ID);
    assert_eq!(descriptor.provides, vec!["http.health"]);
}

#[tokio::test]
async fn app_contributes_health_router() {
    let contributions = HealthModule.contribute().expect("health contribution");
    let router = contributions.protected_routes.router;
    assert_eq!(router.routes().len(), 1);
}
