use forge_assembly::ContributedModule;
use forge_module_storage::StorageModule;
use forge_web::Router;

pub fn storage_router() -> Router {
    StorageModule
        .contribute()
        .expect("storage route contribution")
        .protected_routes
        .router
}
