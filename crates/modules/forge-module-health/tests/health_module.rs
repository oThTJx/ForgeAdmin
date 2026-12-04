use forge_kernel::module::{Module, ModuleAppBuilder};
use forge_module_health::{HealthModule, MODULE_ID};
use forge_web::RouterContribution;

#[test]
fn descriptor_is_canonical_and_provides_health_seam() {
    let descriptor = HealthModule.descriptor();
    assert_eq!(descriptor.id.0, MODULE_ID);
    assert_eq!(descriptor.provides, vec!["http.health"]);
}

#[tokio::test]
async fn app_contributes_health_router() {
    let mut app = ModuleAppBuilder::new()
        .module(HealthModule)
        .build()
        .unwrap();
    app.start().await.unwrap();
    let router = app
        .contributions_mut()
        .take::<RouterContribution>()
        .expect("health router contribution");
    assert_eq!(router.router.routes().len(), 1);
}
