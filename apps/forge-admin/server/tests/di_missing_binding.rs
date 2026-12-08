//! Service registry behavior for host bindings.

use forge_admin_runtime::{AdminRuntime, PermissionPolicy};
use forge_data::{Executor, MemoryDatabase};
use forge_kernel::di::{ContainerBuilder, DiError};
use std::sync::Arc;

type AppAdmin = Arc<AdminRuntime<PermissionPolicy>>;

#[test]
fn registered_admin_and_executor_resolve() {
    let mut builder = ContainerBuilder::new();
    let admin: AppAdmin = Arc::new(AdminRuntime::new(PermissionPolicy::new()));
    let executor: Arc<dyn Executor> = Arc::new(MemoryDatabase::new());
    builder
        .singleton::<AppAdmin>(move || Ok(admin.clone()))
        .expect("register admin");
    builder
        .bind::<dyn Executor>(move || Ok(executor.clone()))
        .expect("register executor");
    let container = builder.build().expect("build");

    assert!(Arc::ptr_eq(
        &container.resolve::<AppAdmin>().expect("admin"),
        &container.resolve::<AppAdmin>().expect("admin again"),
    ));
    assert!(container.resolve::<dyn Executor>().is_ok());
}

#[test]
fn missing_service_fails_when_resolved() {
    let container = ContainerBuilder::new().build().unwrap();
    assert!(matches!(
        container.resolve::<dyn Executor>(),
        Err(DiError::NotRegistered(_))
    ));
}
