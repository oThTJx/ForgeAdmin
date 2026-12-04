//! Host DI graph: missing required deps fail at `ContainerBuilder::build`.

use forge_admin_runtime::{AdminRuntime, PermissionPolicy};
use forge_data::{Executor, MemoryDatabase};
use forge_kernel::di::{ContainerBuilder, DiError};
use std::sync::Arc;

type AppAdmin = Arc<AdminRuntime<PermissionPolicy>>;

#[test]
fn admin_runtime_without_executor_fails_at_build() {
    let mut b = ContainerBuilder::new();
    let admin: AppAdmin = Arc::new(AdminRuntime::new(PermissionPolicy::new()));
    b.singleton::<AppAdmin>(move || Ok(admin.clone()))
        .expect("register admin");
    b.depend::<AppAdmin, dyn Executor>()
        .expect("declare AdminRuntime → Executor");

    let err = match b.build() {
        Err(e) => e,
        Ok(_) => panic!("missing Executor must fail closed"),
    };
    match err {
        DiError::MissingDependency {
            consumer,
            dependency,
        } => {
            let c = consumer.to_string();
            let d = dependency.to_string();
            assert!(
                c.contains("AdminRuntime") || c.contains("Arc"),
                "consumer={c}"
            );
            assert!(d.contains("Executor"), "dependency={d}");
        }
        other => panic!("expected MissingDependency, got {other}"),
    }
}

#[test]
fn admin_runtime_with_executor_builds() {
    let mut b = ContainerBuilder::new();
    let admin: AppAdmin = Arc::new(AdminRuntime::new(PermissionPolicy::new()));
    let exec: Arc<dyn Executor> = Arc::new(MemoryDatabase::new());
    b.singleton::<AppAdmin>(move || Ok(admin.clone()))
        .expect("register admin");
    b.bind::<dyn Executor>(move || Ok(exec.clone()))
        .expect("register executor");
    b.depend::<AppAdmin, dyn Executor>()
        .expect("declare edge");
    b.build().expect("graph with Executor should build");
}
