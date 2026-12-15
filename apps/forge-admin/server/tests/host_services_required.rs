//! Missing required HostServices slots must fail before Module start/migrate.

use forge_admin_server::host_services::HostServices;
use forge_admin_server::module_builds;
use forge_kernel::module::ModuleError;

#[test]
fn messaging_build_fails_without_slots() {
    let host = HostServices::default();
    match module_builds::forge_module_messaging(&host) {
        Err(ModuleError::MissingService(name)) => {
            assert!(
                name.contains("Messaging"),
                "expected Messaging* missing service, got {name}"
            );
        }
        Err(other) => panic!("expected MissingService, got {other}"),
        Ok(_) => panic!("messaging needs slots"),
    }
}

#[cfg(feature = "crm")]
#[test]
fn crm_build_fails_without_executor() {
    let host = HostServices::default();
    match module_builds::forge_module_crm(&host) {
        Err(ModuleError::MissingService(name)) => {
            assert!(
                name.contains("Executor"),
                "expected SharedExecutor missing, got {name}"
            );
        }
        Err(other) => panic!("expected MissingService, got {other}"),
        Ok(_) => panic!("crm needs executor"),
    }
}
