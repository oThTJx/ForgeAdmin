//! Host contract for unified AI Module Admin HTTP (feature `module-ai`).

#![cfg(feature = "module-ai")]

use std::sync::Arc;

use forge_admin_runtime::{MemoryAuditLog, SharedAudit};
use forge_admin_server::host_services::HostServices;
use forge_admin_server::module_builds;
use forge_admin_server::wiring::modules::AiAssembleSlots;
use forge_kernel::module::ModuleError;
use forge_model::{CredentialPool, SnapshotStore};
use forge_module_ai::{
    legacy_admin_paths, owned_admin_paths, AdminPlane, AdminPlaneOptions, AiBootstrapSeed,
    NoopAiGateway, SharedAiGateway, MODULE_ID,
};
use forge_secret::MemorySecretStore;

fn ai_slots() -> AiAssembleSlots {
    let secrets: Arc<dyn forge_secret::SecretStore> = Arc::new(MemorySecretStore::default());
    let snapshot = SnapshotStore::empty();
    let credential_pool = Arc::new(CredentialPool::new(Arc::clone(&secrets)));
    let plane = AdminPlane::shared_with_options(AdminPlaneOptions {
        live: snapshot.clone(),
        secrets: Arc::clone(&secrets),
        store: None,
        credential_pool: Some(Arc::clone(&credential_pool)),
    prompts: None,
    });
    AiAssembleSlots {
        secret_store: secrets,
        gateway: Arc::new(NoopAiGateway) as SharedAiGateway,
        audit: Arc::new(MemoryAuditLog::new()) as SharedAudit,
        snapshot,
        bootstrap: Some(AiBootstrapSeed::default_seed()),
        plane,
        store: None,
        credential_pool,
    }
}

#[test]
fn ai_build_fails_without_slots() {
    let host = HostServices::default();
    match module_builds::forge_module_ai(&host) {
        Err(ModuleError::MissingService(name)) => {
            assert!(
                name.contains("AiAssemble") || name.contains("ai"),
                "expected AiAssembleSlots missing, got {name}"
            );
        }
        Err(other) => panic!("expected MissingService, got {other}"),
        Ok(_) => panic!("ai module needs assemble slots"),
    }
}

#[test]
fn ai_build_exposes_shared_gateway_slot() {
    let gateway = Arc::new(NoopAiGateway) as SharedAiGateway;
    let host = HostServices {
        ai: Some(AiAssembleSlots {
            gateway: Arc::clone(&gateway),
            ..ai_slots()
        }),
        ..HostServices::default()
    };
    let got = host.require_ai_gateway().expect("gateway slot");
    assert!(Arc::ptr_eq(&got, &gateway));
    let module = module_builds::forge_module_ai(&host).expect("build");
    assert_eq!(module.descriptor().id.as_str(), MODULE_ID);
}

#[test]
fn contributed_routes_own_module_paths_not_legacy() {
    let host = HostServices {
        ai: Some(ai_slots()),
        ..HostServices::default()
    };
    let module = module_builds::forge_module_ai(&host).expect("build");
    let contrib = module.contribute().expect("contribute");
    let joined = contrib
        .protected_routes
        .catalog
        .routes()
        .keys()
        .cloned()
        .collect::<Vec<_>>()
        .join("\n");
    for path in owned_admin_paths() {
        assert!(
            joined.contains(path),
            "missing owned path {path} in:\n{joined}"
        );
    }
    for path in legacy_admin_paths() {
        assert!(
            !joined.contains(path),
            "legacy path {path} must not remain on module tree"
        );
    }
}
